package com.zhihao2022.passgennext

import android.app.Activity
import android.app.Instrumentation
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.CompoundButton
import android.widget.SeekBar
import android.widget.TextView
import java.io.File
import java.security.MessageDigest
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.log2
import kotlin.math.pow

/**
 * Framework-only instrumentation test (no AndroidX).
 *
 * Final class name (integration contract, agent F owns this decision):
 *   com.zhihao2022.passgennext.PassGenInstrumentation
 * D's build.gradle must use exactly this as testInstrumentationRunner, or
 * the main agent must unify it at integration time.
 *
 * Run it manually (primary supported path):
 *   adb shell am instrument -w -r -e mode full \
 *       com.zhihao2022.passgennext.test/com.zhihao2022.passgennext.PassGenInstrumentation
 * mode values: "full" (default when absent/unknown) or "quick".
 * "quick" reduces loop counts in item 3 and skips item 8; the clipboard
 * timing items still take their real seconds.
 *
 * Threading model (load-bearing, do not "simplify"):
 *  - [onStart] runs on the instrumentation thread. All blocking waits
 *    (SystemClock.sleep, waitForIdleSync, latch awaits, monitor waits,
 *    file IO) happen there. waitForIdleSync must never be called from
 *    the main thread (it would deadlock against the main looper).
 *  - Every UI / clipboard action body runs on the main thread via a
 *    Handler(Looper.getMainLooper()) + CountDownLatch bridge
 *    ([runOnMain]). Timed waits are orchestrated by sleeping on the
 *    instrumentation thread, never by sleeping the main thread, so the
 *    app's own delayed clipboard-clear task can fire meanwhile.
 *
 * Reporting: per-item PASS/FAIL is sent with sendStatus and summarized in
 * a final bundle (keys result_<n> / detail_<n> / name_<n>, plus "stream").
 * Details contain only booleans, counts and fixed codes - never a
 * generated password, never a clipboard sentinel, never view text.
 * RESULT codes mirror Activity.RESULT_OK (-1); failure uses -2.
 *
 * PRODUCTION SIGNATURES (verified against the shipped B/C sources at
 * integration time; they match this file's calls positionally):
 *  - object PassGenNative {
 *        external fun generate(length: Int, includeUpper: Boolean,
 *            includeLower: Boolean, includeDigits: Boolean,
 *            includeSymbols: Boolean, excludeAmbiguous: Boolean,
 *            requireEach: Boolean): ByteArray?
 *        external fun entropyBits(same parameters): Double
 *    }
 *    (No Kotlin default values exist; the wrappers below always pass the
 *    full default configuration explicitly. The last parameter is named
 *    requireEach in production - positional calls are unaffected.)
 *    All PassGenNative calls in this file go through the two private
 *    wrappers below, so a future signature change is a two-function edit.
 *  - class ClipboardGuard(context: Context) {
 *        fun copySensitive(text: CharArray, timeoutSecs: Long, onStatus: (String) -> Unit)
 *        fun setTimeoutSecs(secs: Long)     // not called: copySensitive takes the timeout
 *        fun onPause(); fun onResume(); fun onDestroy(); fun hasPending(): Boolean
 *    }
 *    copySensitive's timeout is SECONDS (verified in C's implementation:
 *    timeoutMsSaturated multiplies by 1000), and every ClipboardGuard
 *    call must be made on the main thread - construction, probes and
 *    onDestroy in items 5/8 therefore also go through runOnMain.
 *  - object ClipboardGuardMath { sha256Hex(ByteArray): String;
 *        shouldClear(storedHash: String, currentText: String?): Boolean }
 *    (exercised on the host JVM only, see src/test.)
 *  - MainActivity is com.zhihao2022.passgennext.MainActivity, designed as:
 *    a "生成密码" button, a SeekBar defaulting to 32, a password display
 *    TextView that shows only bullet chars (●/•) while hidden, a
 *    "显示密码" checkbox and an "大写字母" checkbox, and a copy button
 *    whose text contains "复制". View lookup below is text/id based with
 *    documented fallbacks; it does not depend on AndroidX.
 *  - The manifest must NOT declare android:configChanges for
 *    orientation/screenSize, otherwise item 6's "password not preserved
 *    across rotation" expectation does not apply (same-instance path is
 *    then reported as FAIL by design - see TESTING-v0.2.0.md).
 */
class PassGenInstrumentation : Instrumentation() {

    private companion object {
        const val TAG = "PassGenTest"

        const val TARGET_PACKAGE = "com.zhihao2022.passgennext"
        const val MAIN_ACTIVITY_CLASS = "com.zhihao2022.passgennext.MainActivity"
        const val RESULT_CODE_OK = -1
        const val RESULT_CODE_FAILURE = -2
        const val MAIN_TASK_TIMEOUT_MS = 10_000L
        const val MONITOR_TIMEOUT_MS = 5_000L

        // Fake, test-only sentinels. Never logged, never put in a Bundle.
        const val SENTINEL_A = "TEST-ONLY-123"
        const val SENTINEL_B = "TEST-ONLY-456"
        const val SENTINEL_OTHER = "TEST-OTHER-789"

        const val AMBIGUOUS = "0O1lIo"

        val DISPLAY_ID_CANDIDATES = listOf(
            "passwordDisplay", "passwordTextView", "tvPassword", "password",
            "generatedPassword", "passwordOutput", "outputPassword",
            "etPassword", "tvGeneratedPassword"
        )
        val SHOW_ID_CANDIDATES = listOf("showPasswordCheckBox", "showPassword", "chkShow", "cbShow")
        val UPPER_ID_CANDIDATES = listOf("upperCheckBox", "chkUpper", "cbUpper", "upper")
        val COPY_ID_CANDIDATES = listOf("copyButton", "btnCopy", "copyPasswordButton", "copy")
        val GENERATE_ID_CANDIDATES = listOf("generateButton", "btnGenerate", "generatePasswordButton", "generate")
    }

    private var savedArguments: Bundle? = null
    private var mainHandler: Handler? = null
    private var mode: String = "full"
    private var isQuick: Boolean = false
    private var currentActivity: Activity? = null
    private var finishedOnce: Boolean = false

    private class ItemResult(val id: Int, val name: String) {
        var status: String = "FAIL"
        var detail: String = "not-run"
    }

    private val results = mutableListOf<ItemResult>()

    // ------------------------------------------------------------------
    // Lifecycle
    // ------------------------------------------------------------------

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        savedArguments = arguments
    }

    override fun onStart() {
        super.onStart()
        Log.i(TAG, "onStart entered")
        mainHandler = Handler(Looper.getMainLooper())
        // 入口心跳：先发一条状态，证明 onStart 已进入（便于 CI 定位挂起阶段）。
        try {
            val hello = Bundle()
            hello.putString("stream", "PassGenInstrumentation onStart entered\n")
            sendStatus(1, hello)
        } catch (_: Throwable) {
            // 忽略上报失败，后续编排继续。
        }
        val requested = savedArguments?.getString("mode")?.trim()?.lowercase()
        mode = if (requested == "quick") "quick" else "full"
        isQuick = mode == "quick"
        try {
            try {
                Log.i(TAG, "launching MainActivity")
                launchActivity()
                Log.i(TAG, "MainActivity launched")
            } catch (t: Throwable) {
                // Cold-start item will report the missing activity; do not
                // abort the whole instrumentation here.
                recordLaunchFailure(t)
            }
            val items: List<Pair<Int, Pair<String, () -> Unit>>> = listOf(
                1 to ("cold-start" to { itemColdStart() }),
                2 to ("jni-smoke-and-illegal" to { itemJniSmoke() }),
                3 to ("algorithm-consistency" to { itemAlgorithmConsistency() }),
                4 to ("ui-flow" to { itemUiFlow() }),
                5 to ("clipboard-copy-and-clear" to { itemClipboardCopyAndClear() }),
                6 to ("rotation-not-preserving-password" to { itemRotation() }),
                7 to ("no-sentinel-persisted-on-disk" to { itemNoPersistence() })
            ) + if (isQuick) {
                emptyList<Pair<Int, Pair<String, () -> Unit>>>()
            } else {
                listOf(8 to ("consecutive-copy" to { itemConsecutiveCopy() }))
            }
            for ((id, named) in items) {
                val (name, block) = named
                Log.i(TAG, "item $id $name starting")
                val result = ItemResult(id, name)
                results.add(result)
                runItem(result, block)
                Log.i(TAG, "item $id $name finished status=${result.status}")
            }
        } catch (t: Throwable) {
            // Last-resort guard: still report and finish, never hang am instrument.
            try {
                val fatal = ItemResult(0, "fatal-orchestration")
                fatal.status = "FAIL"
                fatal.detail = sanitize("${t.javaClass.simpleName}: ${t.message ?: "no-message"}")
                results.add(fatal)
            } catch (_: Throwable) {
                // Nothing sensible left to do; finish() in finally still runs.
            }
        } finally {
            sendFinalAndFinish()
        }
    }

    private var launchFailureDetail: String? = null

    private fun recordLaunchFailure(t: Throwable) {
        launchFailureDetail = sanitize("${t.javaClass.simpleName}: ${t.message ?: "no-message"}")
    }

    private fun launchActivity() {
        val intent = Intent(Intent.ACTION_MAIN)
            .setClassName(TARGET_PACKAGE, MAIN_ACTIVITY_CLASS)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val monitor = ActivityMonitor(MAIN_ACTIVITY_CLASS, null, false)
        addMonitor(monitor)
        try {
            // 不用无超时的 startActivitySync（run 49458844879 实测其可无限挂起且
            // 零输出）：异步 startActivity + 监视器限时等待，超时按启动失败记录，
            // 后续逐项 FAIL 而非整场挂死。
            targetContext.startActivity(intent)
            val started = monitor.waitForActivityWithTimeout(MONITOR_TIMEOUT_MS) as? Activity
                ?: throw AssertionError("MainActivity not started within ${MONITOR_TIMEOUT_MS}ms")
            currentActivity = started
        } finally {
            removeMonitor(monitor)
        }
        idleWait()
    }

    // ------------------------------------------------------------------
    // Reporting
    // ------------------------------------------------------------------

    private fun runItem(result: ItemResult, block: () -> Unit) {
        val startedAt = SystemClock.uptimeMillis()
        try {
            block()
            result.status = "PASS"
            if (result.detail == "not-run") result.detail = "ok"
        } catch (t: Throwable) {
            if (t is OutOfMemoryError || t is ThreadDeath) throw t
            result.status = "FAIL"
            result.detail = sanitize("${t.javaClass.simpleName}: ${t.message ?: "no-message"}")
        }
        val elapsed = SystemClock.uptimeMillis() - startedAt
        result.detail = (result.detail + ";elapsedMs=" + elapsed).take(400)
        sendProgress(result)
    }

    private fun setDetail(text: String) {
        results.lastOrNull()?.detail = sanitize(text)
    }

    private fun sendProgress(result: ItemResult) {
        try {
            val bundle = Bundle()
            bundle.putString("stream", "item-${result.id} ${result.name}: ${result.status}\n")
            bundle.putString("result_${result.id}", result.status)
            bundle.putString("name_${result.id}", result.name)
            bundle.putString("detail_${result.id}", result.detail)
            sendStatus(1, bundle)
        } catch (_: Throwable) {
            // Reporting must never break the test run itself.
        }
    }

    private fun sendFinalAndFinish() {
        if (finishedOnce) return
        finishedOnce = true
        val passed = results.count { it.status == "PASS" }
        val total = results.size
        val allPass = total > 0 && results.all { it.status == "PASS" }
        val code = if (allPass) RESULT_CODE_OK else RESULT_CODE_FAILURE
        val bundle = Bundle()
        try {
            val stream = StringBuilder()
            stream.append("PassGenInstrumentation mode=").append(mode)
                .append(" passed=").append(passed).append('/').append(total).append('\n')
            for (r in results) {
                bundle.putString("result_${r.id}", r.status)
                bundle.putString("name_${r.id}", r.name)
                bundle.putString("detail_${r.id}", r.detail)
                stream.append("item-").append(r.id).append(' ').append(r.name)
                    .append(": ").append(r.status).append('\n')
            }
            bundle.putString("numtests", total.toString())
            // "stream" is the conventional REPORT_KEY_STREAMRESULT key.
            bundle.putString("stream", stream.toString())
            bundle.putString("mode", mode)
            sendStatus(code, bundle)
        } catch (_: Throwable) {
            // finish() below is still required.
        }
        try {
            finish(code, bundle)
        } catch (_: Throwable) {
            // Nothing else can be done if the framework refuses finish.
        }
    }

    /** Strip test sentinels and truncate any text that reaches a Bundle/Log. */
    private fun sanitize(text: String): String {
        var out = text
        for (secret in listOf(SENTINEL_A, SENTINEL_B, SENTINEL_OTHER)) {
            out = out.replace(secret, "<test-sentinel>")
        }
        return out.replace('\n', ' ').take(300)
    }

    // ------------------------------------------------------------------
    // Threading helpers
    // ------------------------------------------------------------------

    /**
     * Run [block] on the main thread and return its result. Safe to call
     * from the instrumentation thread (posts and waits with a timeout) or
     * from the main thread itself (runs inline). Never calls
     * waitForIdleSync or sleeps long: [block] must be a short UI action.
     */
    private fun <T> runOnMain(timeoutMs: Long = MAIN_TASK_TIMEOUT_MS, block: () -> T): T {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return block()
        }
        val handler = mainHandler ?: throw AssertionError("main handler not initialised")
        val latch = CountDownLatch(1)
        var value: T? = null
        var error: Throwable? = null
        // Plain locals are safe here: writes happen-before countDown(),
        // which happens-before latch.await() returning, by CountDownLatch's
        // documented memory-consistency effects.
        var completed: Boolean = false
        val posted = handler.post {
            try {
                value = block()
            } catch (t: Throwable) {
                error = t
            } finally {
                completed = true
                latch.countDown()
            }
        }
        if (!posted) throw AssertionError("failed to post task to main thread")
        if (!latch.await(timeoutMs, TimeUnit.MILLISECONDS)) {
            throw AssertionError("main-thread task timed out after ${timeoutMs}ms")
        }
        val failure = error
        if (failure != null) throw failure
        check(completed) { "main-thread task finished without a result" }
        @Suppress("UNCHECKED_CAST")
        return value as T
    }

    /**
     * Bounded idle wait: post an empty task to the main handler and await it
     * with a timeout. Deliberately avoids Instrumentation.waitForIdleSync(),
     * which was observed to block indefinitely in CI (run 49458844879: zero
     * instrumentation output for ~90 minutes). Posting to the main queue
     * drains everything queued ahead of the empty task, which is the idle
     * semantics the items actually need; a timeout is logged and ignored.
     */
    private fun idleWait() {
        if (Looper.myLooper() == Looper.getMainLooper()) return
        val handler = mainHandler ?: return
        val latch = CountDownLatch(1)
        try {
            if (!handler.post { latch.countDown() }) return
            if (!latch.await(3, TimeUnit.SECONDS)) {
                Log.w(TAG, "idleWait timed out after 3s (main queue not drained)")
            }
        } catch (_: Throwable) {
            // Idle failures must not abort orchestration; asserts will judge.
        }
    }

    /** Sleep on the instrumentation thread, then let the UI go idle. */
    private fun sleepAndIdle(ms: Long) {
        SystemClock.sleep(ms)
        idleWait()
    }

    private fun requireActivity(): Activity {
        val activity = currentActivity
        if (activity == null) {
            val extra = launchFailureDetail?.let { " (launch: $it)" } ?: ""
            throw AssertionError("MainActivity not launched$extra")
        }
        return activity
    }

    // ------------------------------------------------------------------
    // Production-native wrappers: THE single place to fix if B's
    // PassGenNative signature differs from the contract assumption.
    // ------------------------------------------------------------------

    private fun nativeGenerate(
        length: Int, includeUpper: Boolean, includeLower: Boolean,
        includeDigits: Boolean, includeSymbols: Boolean,
        excludeAmbiguous: Boolean, requireEachType: Boolean
    ): ByteArray? = PassGenNative.generate(
        length, includeUpper, includeLower, includeDigits, includeSymbols,
        excludeAmbiguous, requireEachType
    )

    private fun nativeEntropyBits(
        length: Int, includeUpper: Boolean, includeLower: Boolean,
        includeDigits: Boolean, includeSymbols: Boolean,
        excludeAmbiguous: Boolean, requireEachType: Boolean
    ): Double = PassGenNative.entropyBits(
        length, includeUpper, includeLower, includeDigits, includeSymbols,
        excludeAmbiguous, requireEachType
    )

    private fun wipe(bytes: ByteArray?) {
        if (bytes != null) bytes.fill(0)
    }

    // ------------------------------------------------------------------
    // View helpers (traversal must run on the main thread: call these
    // from inside runOnMain blocks, or via the thread-safe finders).
    // ------------------------------------------------------------------

    private fun collectViews(root: View, out: MutableList<View> = mutableListOf()): MutableList<View> {
        out.add(root)
        if (root is ViewGroup) {
            for (i in 0 until root.childCount) {
                val child = root.getChildAt(i)
                if (child != null) collectViews(child, out)
            }
        }
        return out
    }

    private fun textOf(view: View): String =
        (view as? TextView)?.text?.toString() ?: ""

    private fun rootOf(activity: Activity): View =
        activity.window?.decorView
            ?: throw AssertionError("activity window/decorView is null")

    private fun findByIds(activity: Activity, names: List<String>): List<TextView> {
        val found = mutableListOf<TextView>()
        for (name in names) {
            val id = activity.resources.getIdentifier(name, "id", TARGET_PACKAGE)
            if (id != 0) {
                val view = activity.findViewById<View>(id) as? TextView
                if (view != null && !found.contains(view)) found.add(view)
            }
        }
        return found
    }

    private fun findGenerateButton(activity: Activity, views: List<View>): TextView? {
        val exact = views.filterIsInstance<TextView>()
            .firstOrNull { it is Button && textOf(it) == "生成密码" }
        if (exact != null) return exact
        val byText = views.filterIsInstance<TextView>()
            .firstOrNull { it is Button && textOf(it).contains("生成密码") }
        if (byText != null) return byText
        return findByIds(activity, GENERATE_ID_CANDIDATES).firstOrNull()
    }

    private fun findCopyButton(activity: Activity, views: List<View>): TextView? {
        val byText = views.filterIsInstance<TextView>()
            .firstOrNull { it is Button && textOf(it).contains("复制") }
        if (byText != null) return byText
        return findByIds(activity, COPY_ID_CANDIDATES).firstOrNull()
    }

    private fun findCompoundByText(views: List<View>, needle: String): CompoundButton? =
        views.filterIsInstance<CompoundButton>()
            .firstOrNull { textOf(it).contains(needle) }

    private fun findShowCheckBox(activity: Activity, views: List<View>): CompoundButton? =
        findCompoundByText(views, "显示")
            ?: findByIds(activity, SHOW_ID_CANDIDATES).filterIsInstance<CompoundButton>().firstOrNull()

    private fun findUpperCheckBox(activity: Activity, views: List<View>): CompoundButton? =
        findCompoundByText(views, "大写")
            ?: findByIds(activity, UPPER_ID_CANDIDATES).filterIsInstance<CompoundButton>().firstOrNull()

    private fun isBulletOnly(s: String): Boolean =
        s.isNotEmpty() && s.all { it == '●' || it == '•' }

    private fun isMaskLike(s: String): Boolean =
        s.length >= 4 && s.all { it == s[0] } && !s[0].isLetterOrDigit()

    /**
     * Locate the hidden password display after a generate click.
     * Order: bullet-only TextView, changed TextView now bullet-only,
     * id-based candidates (changed first), changed mask-like TextView,
     * then any id-based TextView. Must be called on the main thread.
     */
    private fun findPasswordDisplay(
        activity: Activity,
        views: List<View>,
        beforeTexts: Map<View, String>
    ): TextView? {
        val textViews = views.filterIsInstance<TextView>().filter { it !is Button }
        fun unchanged(v: TextView): Boolean =
            beforeTexts[v] != null && beforeTexts[v] == textOf(v)

        textViews.firstOrNull { isBulletOnly(textOf(it)) }?.let { return it }

        val byId = findByIds(activity, DISPLAY_ID_CANDIDATES).filter { it !is Button }
        byId.firstOrNull { isBulletOnly(textOf(it)) }?.let { return it }
        byId.firstOrNull { !unchanged(it) }?.let { return it }

        val changed = textViews.filter { !unchanged(it) }
        changed.firstOrNull { isBulletOnly(textOf(it)) }?.let { return it }
        changed.firstOrNull { isMaskLike(textOf(it)) }?.let { return it }

        return byId.firstOrNull()
    }

    // ------------------------------------------------------------------
    // Clipboard helpers (actions/read on main thread via runOnMain)
    // ------------------------------------------------------------------

    private fun clipboardManagerOnMain(context: Context): android.content.ClipboardManager {
        val cm = context.getSystemService(android.content.ClipboardManager::class.java)
        return cm ?: throw AssertionError("ClipboardManager unavailable")
    }

    private fun readClipboardTextOnMain(): String? = runOnMain {
        val cm = clipboardManagerOnMain(targetContext)
        val clip = cm.primaryClip ?: return@runOnMain null
        if (clip.itemCount <= 0) {
            null
        } else {
            val item = clip.getItemAt(0)
            item?.coerceToText(targetContext)?.toString()
        }
    }

    private fun clipboardClearedText(text: String?): Boolean = text.isNullOrEmpty()

    private fun sha256HexOf(text: String): String {
        val digest = MessageDigest.getInstance("SHA-256")
            .digest(text.toByteArray(Charsets.UTF_8))
        val sb = StringBuilder(digest.size * 2)
        for (b in digest) sb.append(String.format("%02x", b.toInt() and 0xFF))
        return sb.toString()
    }

    // ------------------------------------------------------------------
    // Item 1: cold start
    // ------------------------------------------------------------------

    private class ColdStartState(
        val generateFound: Boolean,
        val seekProgress: Int?,
        val attached: Boolean,
        val finishing: Boolean,
        val destroyed: Boolean,
        val focused: Boolean
    )

    private fun itemColdStart() {
        val activity = requireActivity()
        val state: ColdStartState = runOnMain {
            val root = rootOf(activity)
            val views = collectViews(root)
            ColdStartState(
                generateFound = findGenerateButton(activity, views) != null,
                seekProgress = views.filterIsInstance<SeekBar>().firstOrNull()?.progress,
                attached = root.isAttachedToWindow,
                finishing = activity.isFinishing,
                destroyed = activity.isDestroyed,
                focused = activity.hasWindowFocus()
            )
        }
        idleWait()
        // Framework android.app.Activity has no public isResumed() in the
        // API range targeted here, so "resumed" is approximated by
        // attached + not finishing/destroyed; hasWindowFocus is recorded
        // in the detail but not required (emulator focus can lag).
        val resumedApprox = state.attached && !state.finishing && !state.destroyed
        // MainActivity implements the 4..128 slider with a progress offset
        // (max=124, progress = length-4, so the default length 32 reads as
        // raw progress 28). Accept the raw value when the slider instead
        // uses setMin(4) (raw progress == length): effective length is 32
        // either way. This adapts the contract's "SeekBar 进度32" wording
        // to the shipped offset implementation; see TESTING-v0.2.0.md.
        val rawProgress = state.seekProgress
        val effectiveLength = when (rawProgress) {
            28 -> 32
            else -> rawProgress
        }
        setDetail(
            "generateButton=${state.generateFound};seekProgress=$rawProgress;" +
                "effectiveLength=$effectiveLength;" +
                "resumedApprox=$resumedApprox;hasWindowFocus=${state.focused}"
        )
        if (!state.generateFound || effectiveLength != 32 || !resumedApprox) {
            throw AssertionError(
                "cold start mismatch: generateButton=${state.generateFound} " +
                    "seekProgress=$rawProgress effectiveLength=$effectiveLength " +
                    "resumedApprox=$resumedApprox"
            )
        }
    }

    // ------------------------------------------------------------------
    // Item 2: JNI smoke + illegal parameters
    // ------------------------------------------------------------------

    /**
     * Test-local independent entropy expectation via inclusion-exclusion
     * over the selected character classes. This is a test-only cross-check
     * (production uses a DP over type masks in Rust); both compute
     * L*log2(N) + log2(P(all selected classes appear)).
     */
    private fun expectedEntropy(length: Int, groupSizes: List<Int>): Double {
        val n = groupSizes.sum().toDouble()
        val unconstrained = length * log2(n)
        if (groupSizes.size <= 1) return unconstrained
        var p = 0.0
        val masks = 1 shl groupSizes.size
        for (mask in 0 until masks) {
            var missing = 0
            var bits = 0
            for (i in groupSizes.indices) {
                if (mask and (1 shl i) != 0) {
                    missing += groupSizes[i]
                    bits++
                }
            }
            val term = ((n - missing) / n).pow(length)
            p += if (bits % 2 == 0) term else -term
        }
        return unconstrained + log2(p)
    }

    private fun itemJniSmoke() {
        val failedCodes = mutableListOf<String>()
        var generated: ByteArray? = null
        try {
            generated = nativeGenerate(
                length = 32, includeUpper = true, includeLower = true,
                includeDigits = true, includeSymbols = true,
                excludeAmbiguous = false, requireEachType = true
            )
            val g = generated
            if (g == null || g.size != 32) {
                failedCodes.add("defaultGenerateNullOrWrongLength")
            } else if (!g.all { it.toInt() in 0x21..0x7E }) {
                failedCodes.add("defaultGenerateNotPrintableAscii")
            }

            val entropy = nativeEntropyBits(
                length = 32, includeUpper = true, includeLower = true,
                includeDigits = true, includeSymbols = true,
                excludeAmbiguous = false, requireEachType = true
            )
            val expected = expectedEntropy(32, listOf(26, 26, 10, 32))
            if (!entropy.isFinite() || kotlin.math.abs(entropy - expected) > 1e-6) {
                failedCodes.add("defaultEntropyMismatch")
            }

            // Illegal lengths: generate -> null, entropy -> NaN.
            for (badLength in listOf(-1, 0, 3, 129)) {
                val bad = nativeGenerate(badLength, true, true, true, true, false, true)
                if (bad != null) {
                    failedCodes.add("illegalLengthGenerateNotNull")
                    wipe(bad)
                }
                val badEntropy = nativeEntropyBits(badLength, true, true, true, true, false, true)
                if (!badEntropy.isNaN()) {
                    failedCodes.add("illegalLengthEntropyNotNaN")
                }
            }
            // No character class selected: empty charset is illegal.
            val noType = nativeGenerate(32, false, false, false, false, false, true)
            if (noType != null) {
                failedCodes.add("noTypeGenerateNotNull")
                wipe(noType)
            }
            val noTypeEntropy =
                nativeEntropyBits(32, false, false, false, false, false, true)
            if (!noTypeEntropy.isNaN()) {
                failedCodes.add("noTypeEntropyNotNaN")
            }
        } finally {
            wipe(generated)
        }
        setDetail(
            "defaultLen32Printable=${"defaultGenerateNullOrWrongLength" !in failedCodes && "defaultGenerateNotPrintableAscii" !in failedCodes};" +
                "entropyMatchesTheory=${"defaultEntropyMismatch" !in failedCodes};" +
                "illegalRejected=${failedCodes.none { it.contains("illegal") || it.contains("noType") }}"
        )
        if (failedCodes.isNotEmpty()) {
            throw AssertionError("JNI smoke subchecks failed: " + failedCodes.joinToString(","))
        }
    }

    // ------------------------------------------------------------------
    // Item 3: algorithm consistency with the Windows/core semantics
    // ------------------------------------------------------------------

    private fun typeBitOf(byte: Byte): Int {
        val b = byte.toInt() and 0xFF
        return when {
            b in 'A'.code..'Z'.code -> 1
            b in 'a'.code..'z'.code -> 2
            b in '0'.code..'9'.code -> 4
            b in 0x21..0x2F || b in 0x3A..0x40 || b in 0x5B..0x60 || b in 0x7B..0x7E -> 8
            else -> 0
        }
    }

    private fun itemAlgorithmConsistency() {
        val failedCodes = mutableListOf<String>()
        val excludeIterations = if (isQuick) 20 else 200
        val requireIterations = if (isQuick) 3 else 20

        // Digits only, length 10: every byte must be an ASCII digit.
        var digits: ByteArray? = null
        try {
            digits = nativeGenerate(10, false, false, true, false, false, true)
            val d = digits
            if (d == null || d.size != 10 || !d.all { it.toInt() in '0'.code..'9'.code }) {
                failedCodes.add("digitsOnlyNotAllDigits")
            }
        } finally {
            wipe(digits)
        }

        // Exclude ambiguous: no output byte may be one of 0 O 1 l I o.
        val ambiguousBytes = AMBIGUOUS.toByteArray(Charsets.UTF_8).toSet()
        var sawAmbiguous = false
        var excludeBadLength = false
        repeat(excludeIterations) {
            var out: ByteArray? = null
            try {
                out = nativeGenerate(32, true, true, true, true, true, true)
                val o = out
                if (o == null || o.size != 32) {
                    excludeBadLength = true
                } else if (o.any { it in ambiguousBytes }) {
                    sawAmbiguous = true
                }
            } finally {
                wipe(out)
            }
        }
        if (sawAmbiguous) failedCodes.add("excludeAmbiguousLeaked")
        if (excludeBadLength) failedCodes.add("excludeAmbiguousBadOutput")

        // Require-each-type with all four classes at minimum length 4:
        // every result must contain all four classes.
        var requireIncomplete = false
        repeat(requireIterations) {
            var out: ByteArray? = null
            try {
                out = nativeGenerate(4, true, true, true, true, false, true)
                val o = out
                if (o == null || o.size != 4) {
                    requireIncomplete = true
                } else {
                    var mask = 0
                    for (byte in o) mask = mask or typeBitOf(byte)
                    if (mask != 15) requireIncomplete = true
                }
            } finally {
                wipe(out)
            }
        }
        if (requireIncomplete) failedCodes.add("requireEachTypeIncomplete")

        setDetail(
            "digitsOnlyOk=${"digitsOnlyNotAllDigits" !in failedCodes};" +
                "excludeIterations=$excludeIterations;" +
                "excludeAmbiguousOk=${!sawAmbiguous && !excludeBadLength};" +
                "requireIterations=$requireIterations;" +
                "requireEachTypeOk=${!requireIncomplete}"
        )
        if (failedCodes.isNotEmpty()) {
            throw AssertionError("algorithm consistency subchecks failed: " + failedCodes.joinToString(","))
        }
    }

    // ------------------------------------------------------------------
    // Item 4: UI flow generate -> hidden -> show -> hide -> param change
    // ------------------------------------------------------------------

    private class DisplayCapture(val view: TextView, val isBullets: Boolean, val length: Int)

    private fun itemUiFlow() {
        val activity = requireActivity()
        val failedCodes = mutableListOf<String>()

        // Phase A: click generate, display must show bullets only.
        val capture: DisplayCapture = runOnMain {
            val root = rootOf(activity)
            val viewsBefore = collectViews(root)
            val beforeTexts = viewsBefore.filterIsInstance<TextView>()
                .associateBy({ it as View }, { textOf(it) })
            val generate = findGenerateButton(activity, viewsBefore)
                ?: throw AssertionError("generate button not found by text/id")
            generate.performClick()
            val viewsAfter = collectViews(root)
            val display = findPasswordDisplay(activity, viewsAfter, beforeTexts)
                ?: throw AssertionError(
                    "password display not found after generate " +
                        "(bullet/id/changed-text heuristics exhausted)"
                )
            val text = textOf(display)
            DisplayCapture(display, isBulletOnly(text), text.length)
        }
        idleWait()
        if (!capture.isBullets || capture.length <= 0) {
            failedCodes.add("hiddenDisplayNotBullets")
        }
        val displayView = capture.view

        // Phase B: check "show" -> plaintext of length 32, printable ASCII.
        val shownLength: Int = runOnMain {
            val views = collectViews(rootOf(activity))
            val show = findShowCheckBox(activity, views)
                ?: throw AssertionError("show-password checkbox not found by text/id")
            if (!show.isChecked) show.performClick()
            val text = textOf(displayView)
            if (isBulletOnly(text) || text.any { it.code !in 0x21..0x7E }) {
                failedCodes.add("shownDisplayNotPlaintext32")
            }
            text.length
        }
        idleWait()
        if (shownLength != 32) failedCodes.add("shownLengthNot32")

        // Phase C: uncheck "show" -> bullets again.
        val hiddenAgain: Boolean = runOnMain {
            val views = collectViews(rootOf(activity))
            val show = findShowCheckBox(activity, views)
                ?: throw AssertionError("show-password checkbox not found by text/id")
            if (show.isChecked) show.performClick()
            isBulletOnly(textOf(displayView))
        }
        idleWait()
        if (!hiddenAgain) failedCodes.add("rehideDidNotReturnToBullets")

        // Phase D: uncheck uppercase -> password invalidated (empty or
        // bullets) and, if a copy button exists, it must be disabled.
        val phaseD: Triple<Boolean, Boolean?, Boolean> = runOnMain {
            val views = collectViews(rootOf(activity))
            val upper = findUpperCheckBox(activity, views)
                ?: throw AssertionError("uppercase checkbox not found by text/id")
            if (upper.isChecked) upper.performClick()
            val displayText = textOf(displayView)
            val cleared = displayText.isEmpty() || isBulletOnly(displayText)
            val copy = findCopyButton(activity, views)
            Triple(cleared, copy?.isEnabled, copy != null)
        }
        idleWait()
        if (!phaseD.first) failedCodes.add("paramChangeDidNotClearDisplay")
        if (!phaseD.third) {
            failedCodes.add("copyButtonNotFound")
        } else if (phaseD.second == true) {
            failedCodes.add("copyButtonStillEnabledAfterInvalidation")
        }

        setDetail(
            "hiddenBullets=${!("hiddenDisplayNotBullets" in failedCodes)};" +
                "shownLength32=${shownLength == 32};" +
                "rehideBullets=$hiddenAgain;" +
                "paramChangeCleared=${phaseD.first};" +
                "copyEnabledAfterInvalidation=${phaseD.second}"
        )
        if (failedCodes.isNotEmpty()) {
            throw AssertionError("UI flow subchecks failed: " + failedCodes.joinToString(","))
        }
    }

    // ------------------------------------------------------------------
    // Item 5: ClipboardGuard copy + timed clear, external replace safety
    // ------------------------------------------------------------------

    private fun itemClipboardCopyAndClear() {
        val failedCodes = mutableListOf<String>()
        val callbacksA = Collections.synchronizedList(mutableListOf<String>())

        // 5a: copy sentinel with a 2s timeout; after 2.5s it must be gone.
        // ClipboardGuard requires every public call on the main thread,
        // including construction-adjacent probes and onDestroy below.
        val guardA: ClipboardGuard = runOnMain { ClipboardGuard(targetContext) }
        val charsA = SENTINEL_A.toCharArray()
        var pendingAfterCopyA: Boolean? = null
        try {
            runOnMain {
                guardA.copySensitive(charsA, 2L) { message -> callbacksA.add(message) }
            }
            pendingAfterCopyA = try {
                runOnMain { guardA.hasPending() }
            } catch (_: Throwable) {
                null
            }
            sleepAndIdle(250)
            val immediateMatches = try {
                readClipboardTextOnMain() == SENTINEL_A
            } catch (_: Throwable) {
                false
            }
            if (!immediateMatches) failedCodes.add("clipboardNotSentinelShortlyAfterCopy")

            sleepAndIdle(2_250) // total wait after copy: ~2.5s
            val afterClear = readClipboardTextOnMain()
            if (!clipboardClearedText(afterClear)) {
                failedCodes.add("clipboardNotClearedAfterTimeout")
            }
        } finally {
            try {
                runOnMain { guardA.onDestroy() }
            } catch (_: Throwable) {
                // Cleanup failure is not the assertion; the reads above are.
            }
            charsA.fill('\u0000')
        }
        val sawClearCallbackA = synchronized(callbacksA) {
            callbacksA.any { it.contains("清除") }
        }
        if (!sawClearCallbackA) failedCodes.add("noClearCallbackMessage")

        // 5b: external replacement must NOT be cleared by our timer.
        val callbacksB = Collections.synchronizedList(mutableListOf<String>())
        val guardB: ClipboardGuard = runOnMain { ClipboardGuard(targetContext) }
        val charsB = SENTINEL_A.toCharArray()
        try {
            runOnMain {
                guardB.copySensitive(charsB, 2L) { message -> callbacksB.add(message) }
            }
            // Immediately overwrite the clipboard from the test side.
            runOnMain {
                val cm = clipboardManagerOnMain(targetContext)
                cm.setPrimaryClip(ClipData.newPlainText("other", SENTINEL_OTHER))
            }
            sleepAndIdle(2_500)
            val afterExternal = readClipboardTextOnMain()
            if (afterExternal != SENTINEL_OTHER) {
                failedCodes.add("externalClipboardContentWasClearedOrChanged")
            }
        } finally {
            try {
                runOnMain { guardB.onDestroy() }
            } catch (_: Throwable) {
            }
            charsB.fill('\u0000')
        }
        val callbackCountB = synchronized(callbacksB) { callbacksB.size }

        setDetail(
            "pendingAfterCopy=$pendingAfterCopyA;" +
                "sawClearCallback=$sawClearCallbackA;" +
                "externalReplacementPreserved=${"externalClipboardContentWasClearedOrChanged" !in failedCodes};" +
                "externalCaseCallbacks=$callbackCountB"
        )
        if (failedCodes.isNotEmpty()) {
            throw AssertionError("clipboard subchecks failed: " + failedCodes.joinToString(","))
        }
    }

    // ------------------------------------------------------------------
    // Item 6: rotation must not preserve the plaintext password
    // ------------------------------------------------------------------

    private fun rotateTo(orientation: Int, from: Activity): Activity {
        val monitor = ActivityMonitor(MAIN_ACTIVITY_CLASS, null, false)
        addMonitor(monitor)
        try {
            runOnMain { from.requestedOrientation = orientation }
            val recreated = monitor.waitForActivityWithTimeout(MONITOR_TIMEOUT_MS) as? Activity
            if (recreated != null) {
                currentActivity = recreated
                return recreated
            }
        } finally {
            removeMonitor(monitor)
        }
        sleepAndIdle(400)
        if (!from.isDestroyed) {
            // No recreation happened (e.g. configChanges handled). Keep the
            // same instance; the caller's plaintext check will judge it.
            currentActivity = from
            return from
        }
        throw AssertionError("activity recreated on rotation but no new instance was delivered")
    }

    /** Must be called on the main thread. Returns the shown plaintext. */
    private fun generateAndRevealOnMain(activity: Activity): String {
        val root = rootOf(activity)
        val viewsBefore = collectViews(root)
        val beforeTexts = viewsBefore.filterIsInstance<TextView>()
            .associateBy({ it as View }, { textOf(it) })
        val generate = findGenerateButton(activity, viewsBefore)
            ?: throw AssertionError("generate button not found by text/id")
        generate.performClick()
        val viewsAfter = collectViews(root)
        val display = findPasswordDisplay(activity, viewsAfter, beforeTexts)
            ?: throw AssertionError("password display not found after generate")
        val show = findShowCheckBox(activity, viewsAfter)
            ?: throw AssertionError("show-password checkbox not found by text/id")
        if (!show.isChecked) show.performClick()
        return textOf(display)
    }

    private fun itemRotation() {
        val activity0 = requireActivity()
        val failedCodes = mutableListOf<String>()
        var oldChars: CharArray? = null
        try {
            val plaintext: String = runOnMain { generateAndRevealOnMain(activity0) }
            idleWait()
            if (plaintext.length != 32 || isBulletOnly(plaintext)) {
                failedCodes.add("preRotationDisplayNotPlaintext32")
            }
            oldChars = plaintext.toCharArray()
            val captured = oldChars

            fun inspectOnMain(activity: Activity): Triple<Boolean, Boolean, Boolean> =
                runOnMain {
                    val views = collectViews(rootOf(activity))
                    val generateExists = findGenerateButton(activity, views) != null
                    val seekExists = views.any { it is SeekBar }
                    var showsOld = false
                    for (view in views.filterIsInstance<TextView>()) {
                        val textChars = textOf(view).toCharArray()
                        if (captured != null && textChars.contentEquals(captured)) {
                            showsOld = true
                        }
                        textChars.fill('\u0000')
                    }
                    Triple(generateExists, seekExists, showsOld)
                }

            val afterLandscapeActivity = rotateTo(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, activity0)
            sleepAndIdle(300)
            val afterLandscape = inspectOnMain(afterLandscapeActivity)
            idleWait()

            val afterPortraitActivity =
                rotateTo(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, afterLandscapeActivity)
            sleepAndIdle(300)
            val afterPortrait = inspectOnMain(afterPortraitActivity)
            idleWait()

            if (!afterLandscape.first || !afterLandscape.second) {
                failedCodes.add("controlsMissingAfterLandscape")
            }
            if (afterLandscape.third) failedCodes.add("plaintextSurvivedLandscape")
            if (!afterPortrait.first || !afterPortrait.second) {
                failedCodes.add("controlsMissingAfterPortrait")
            }
            if (afterPortrait.third) failedCodes.add("plaintextSurvivedPortrait")

            setDetail(
                "controlsAfterLandscape=${afterLandscape.first && afterLandscape.second};" +
                    "plaintextAfterLandscapePresent=${afterLandscape.third};" +
                    "controlsAfterPortrait=${afterPortrait.first && afterPortrait.second};" +
                    "plaintextAfterPortraitPresent=${afterPortrait.third}"
            )
        } finally {
            oldChars?.fill('\u0000')
        }
        if (failedCodes.isNotEmpty()) {
            throw AssertionError("rotation subchecks failed: " + failedCodes.joinToString(","))
        }
    }

    // ------------------------------------------------------------------
    // Item 7: no sentinel persisted to files/shared_prefs/databases
    // ------------------------------------------------------------------

    private fun containsBytes(haystack: ByteArray, needle: ByteArray): Boolean {
        if (needle.isEmpty() || haystack.size < needle.size) return false
        outer@ for (i in 0..haystack.size - needle.size) {
            for (j in needle.indices) {
                if (haystack[i + j] != needle[j]) continue@outer
            }
            return true
        }
        return false
    }

    private fun itemNoPersistence() {
        val target = targetContext
        val dirs = LinkedHashSet<File>()
        try {
            dirs.add(target.filesDir)
        } catch (_: Throwable) {
        }
        try {
            dirs.add(File(target.applicationInfo.dataDir, "shared_prefs"))
        } catch (_: Throwable) {
        }
        try {
            target.getDatabasePath("passgen_probe.db").parentFile?.let { dirs.add(it) }
        } catch (_: Throwable) {
        }
        val asciiNeedle = SENTINEL_A.toByteArray(Charsets.UTF_8)
        val utf16Needle = SENTINEL_A.toByteArray(Charsets.UTF_16LE)
        var scanned = 0
        var containsSentinel = false
        for (dir in dirs) {
            if (containsSentinel) break
            if (!dir.exists()) continue
            val files: List<File> = try {
                dir.walkTopDown().filter { it.isFile }.toList()
            } catch (_: Throwable) {
                emptyList()
            }
            for (file in files) {
                if (containsSentinel) break
                try {
                    if (file.length() > 2L * 1024 * 1024) continue
                    val bytes = file.readBytes()
                    scanned++
                    if (containsBytes(bytes, asciiNeedle) || containsBytes(bytes, utf16Needle)) {
                        containsSentinel = true
                    }
                } catch (_: Throwable) {
                    // Unreadable files are skipped; the sentinel scan is
                    // best-effort over the app-private directories.
                }
            }
        }
        setDetail("scannedFiles=$scanned;containsSentinel=$containsSentinel")
        if (containsSentinel) {
            throw AssertionError("test sentinel found in app-private storage")
        }
    }

    // ------------------------------------------------------------------
    // Item 8: consecutive copies (full mode only)
    // ------------------------------------------------------------------

    private fun itemConsecutiveCopy() {
        val failedCodes = mutableListOf<String>()
        val callbacks = Collections.synchronizedList(mutableListOf<String>())
        val guard: ClipboardGuard = runOnMain { ClipboardGuard(targetContext) }
        val charsA = SENTINEL_A.toCharArray()
        val charsB = SENTINEL_B.toCharArray()
        var pendingAtEnd: Boolean? = null
        try {
            runOnMain {
                guard.copySensitive(charsA, 2L) { message -> callbacks.add(message) }
            }
            runOnMain {
                guard.copySensitive(charsB, 2L) { message -> callbacks.add(message) }
            }
            // ~1.2s after A (and ~1.2s after B): B must still be intact,
            // i.e. A's superseded task must not have cleared anything.
            sleepAndIdle(1_200)
            val intermediate = readClipboardTextOnMain()
            val intermediateIsB = intermediate != null &&
                sha256HexOf(intermediate) == sha256HexOf(SENTINEL_B)
            if (!intermediateIsB) {
                failedCodes.add("intermediateClipboardNotSecondSentinel")
            }
            // Past both 2s deadlines: B's own task must have cleared it.
            sleepAndIdle(1_300)
            val finalText = readClipboardTextOnMain()
            if (!clipboardClearedText(finalText)) {
                failedCodes.add("clipboardNotClearedAfterSecondTimeout")
            }
            pendingAtEnd = try {
                runOnMain { guard.hasPending() }
            } catch (_: Throwable) {
                null
            }
        } finally {
            try {
                runOnMain { guard.onDestroy() }
            } catch (_: Throwable) {
            }
            charsA.fill('\u0000')
            charsB.fill('\u0000')
        }
        setDetail(
            "intermediateIsB=${"intermediateClipboardNotSecondSentinel" !in failedCodes};" +
                "clearedAfterSecondTimeout=${"clipboardNotClearedAfterSecondTimeout" !in failedCodes};" +
                "hasPendingAtEnd=$pendingAtEnd"
        )
        if (failedCodes.isNotEmpty()) {
            throw AssertionError("consecutive-copy subchecks failed: " + failedCodes.joinToString(","))
        }
    }
}
