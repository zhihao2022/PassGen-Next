package com.zhihao2022.passgennext

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.CompoundButton
import android.widget.EditText
import android.widget.SeekBar
import android.widget.TextView
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.MessageDigest
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.log2
import kotlin.math.pow
import org.junit.After
import org.junit.Assert
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Standard AndroidX Test Runner + JUnit4 instrumentation test.
 *
 * Migrated from the custom android.app.Instrumentation subclass
 * PassGenInstrumentation (deleted): that subclass hung at bind time with
 * zero output on the API 35 emulator (CI run 49473417167). This class is
 * run by androidx.test.runner.AndroidJUnitRunner (see
 * app/build.gradle.kts testInstrumentationRunner); the <instrumentation>
 * element and runner classes in the test APK are generated from the
 * AndroidX test AAR dependencies, so androidTest/AndroidManifest.xml is
 * no longer needed.
 *
 * Run it manually:
 *   adb shell am instrument -w -r \
 *       com.zhihao2022.passgennext.test/androidx.test.runner.AndroidJUnitRunner
 * (CI uses scripts/android/emulator-test.sh, which keys success off
 * "INSTRUMENTATION_CODE: -1" plus the absence of FAILURES.)
 *
 * Loop counts are fixed to the old custom runner's "full" mode
 * (item 3: 200 exclude / 20 require iterations, item 8 included). The old
 * "quick" mode argument was a custom-runner feature and is dropped.
 *
 * Threading model (load-bearing, do not "simplify"):
 *  - Test methods run on the instrumentation thread. All blocking waits
 *    (SystemClock.sleep, latch awaits, file IO) happen there.
 *    ActivityScenario.launch/onActivity/recreate/close are called from
 *    this thread; they synchronously dispatch to the main thread.
 *  - Every UI / clipboard action body runs on the main thread via a
 *    Handler(Looper.getMainLooper()) + CountDownLatch bridge
 *    ([runOnMain], bounded by MAIN_TASK_TIMEOUT_MS). Timed waits are
 *    orchestrated by sleeping on the instrumentation thread, never by
 *    sleeping the main thread, so the app's own delayed clipboard-clear
 *    task can fire meanwhile. The unbounded idle-sync API is never used; [idleWait]
 *    is the bounded Handler+Latch (3s) implementation carried over.
 *  - [currentActivity] is captured via scenario.onActivity{} in [setUp]
 *    and after every recreate(); onActivity runs its block on the main
 *    thread synchronously, so saving the reference is safe.
 *
 * Reporting: assertion failures use org.junit.Assert (throws
 * AssertionError, which JUnit records) at the failure point. Log.i stage
 * markers (TAG) are emitted per test. Messages contain only booleans,
 * counts and fixed codes - never a generated password, never a clipboard
 * sentinel, never view text. Sentinel/clipboard comparisons therefore
 * use assertTrue(boolean) rather than assertEquals(expected, actual),
 * whose failure text would print the values.
 *
 * PRODUCTION SIGNATURES (verified against the shipped sources; unchanged
 * by this migration):
 *  - object PassGenNative {
 *        external fun generate(length: Int, includeUpper: Boolean,
 *            includeLower: Boolean, includeDigits: Boolean,
 *            includeSymbols: Boolean, excludeAmbiguous: Boolean,
 *            requireEach: Boolean): ByteArray?
 *        external fun entropyBits(same parameters): Double
 *    }
 *    All PassGenNative calls go through the two private wrappers below,
 *    so a future signature change is a two-function edit.
 *  - class ClipboardGuard(context: Context) {
 *        fun copySensitive(text: CharArray, timeoutSecs: Long, onStatus: (String) -> Unit)
 *        fun setTimeoutSecs(secs: Long)
 *        fun onPause(); fun onResume(); fun onDestroy(); fun hasPending(): Boolean
 *    }
 *    copySensitive's timeout is SECONDS and every ClipboardGuard call
 *    must be made on the main thread - construction, probes and
 *    onDestroy in items 5/8 therefore also go through runOnMain.
 *  - MainActivity is com.zhihao2022.passgennext.MainActivity, designed as:
 *    a "生成密码" button, a SeekBar defaulting to 32, a password display
 *    TextView that shows only bullet chars (●/•) while hidden, a
 *    "显示密码" checkbox and an "大写字母" checkbox, and a copy button
 *    whose text contains "复制". View lookup below is text/id based with
 *    documented fallbacks.
 *  - The manifest must NOT declare android:configChanges for
 *    orientation/screenSize, otherwise item 6's "password not preserved
 *    across rotation" expectation does not apply.
 */
@RunWith(AndroidJUnit4::class)
class PassGenInstrumentationTest {

    private companion object {
        const val TAG = "PassGenTest"

        const val TARGET_PACKAGE = "com.zhihao2022.passgennext"
        const val MAIN_TASK_TIMEOUT_MS = 10_000L

        // Fake, test-only sentinels. Never logged, never asserted via
        // assertEquals (whose failure text would print them).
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

    private var mainHandler: Handler? = null
    private var scenario: ActivityScenario<MainActivity>? = null
    private var currentActivity: Activity? = null

    // ------------------------------------------------------------------
    // Lifecycle: fresh MainActivity per test via ActivityScenario
    // ------------------------------------------------------------------

    @Before
    fun setUp() {
        mainHandler = Handler(Looper.getMainLooper())
        Log.i(TAG, "setUp launching MainActivity")
        val launched = ActivityScenario.launch(MainActivity::class.java)
        scenario = launched
        captureCurrentActivity()
        idleWait()
        Log.i(TAG, "setUp MainActivity launched")
    }

    @After
    fun tearDown() {
        try {
            scenario?.close()
        } catch (t: Throwable) {
            // Cleanup failure must not mask the test result itself.
            Log.w(TAG, "tearDown ActivityScenario.close failed: ${t.javaClass.simpleName}")
        } finally {
            scenario = null
            currentActivity = null
        }
    }

    /** Stage markers: start/finish Log.i per test, even on failure. */
    private fun traced(name: String, block: () -> Unit) {
        Log.i(TAG, "$name starting")
        try {
            block()
        } finally {
            Log.i(TAG, "$name finished")
        }
    }

    /**
     * Capture the scenario's current Activity via onActivity (synchronous
     * dispatch to the main thread) and store it in [currentActivity].
     * Must be called from the instrumentation (test) thread, never from
     * inside a runOnMain block.
     */
    private fun captureCurrentActivity(): Activity {
        val sc = scenario
            ?: throw AssertionError("ActivityScenario not launched (setUp did not run)")
        var captured: Activity? = null
        sc.onActivity { activity -> captured = activity }
        val act = captured
            ?: throw AssertionError("ActivityScenario.onActivity delivered no activity")
        currentActivity = act
        return act
    }

    // ------------------------------------------------------------------
    // Threading helpers (carried over from the custom runner)
    // ------------------------------------------------------------------

    /**
     * Run [block] on the main thread and return its result. Safe to call
     * from the instrumentation thread (posts and waits with a timeout) or
     * from the main thread itself (runs inline). Never blocks on an
     * unbounded idle-sync or sleeps long: [block] must be a short UI action.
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
     * with a timeout. Deliberately avoids the unbounded idle-sync API,
     * which was observed to block indefinitely in CI. Posting to the main
     * queue drains everything queued ahead of the empty task, which is the
     * idle semantics the tests actually need; a timeout is logged and ignored.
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
            // Idle failures must not abort the test; asserts will judge.
        }
    }

    /**
     * 等待 Activity 窗口获得焦点（有界 5s）。剪贴板测试依赖前台焦点：
     * 焦点未就绪时系统会拒绝/返回空剪贴板内容（Android 10+ 后台限制），
     * 表现为复制后立即读不到哨兵的时序型失败。
     */
    private fun awaitWindowFocus(activity: Activity) {
        val deadline = SystemClock.uptimeMillis() + 5_000L
        while (SystemClock.uptimeMillis() < deadline) {
            val focused = try {
                runOnMain { activity.hasWindowFocus() }
            } catch (_: Throwable) {
                false
            }
            if (focused) return
            SystemClock.sleep(100)
        }
        Log.w(TAG, "awaitWindowFocus timed out after 5s; proceeding anyway")
    }

    /** Sleep on the instrumentation thread, then let the UI go idle. */
    private fun sleepAndIdle(ms: Long) {
        SystemClock.sleep(ms)
        idleWait()
    }

    private fun requireActivity(): Activity {
        currentActivity?.let { return it }
        return captureCurrentActivity()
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
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val cm = clipboardManagerOnMain(ctx)
        val clip = cm.primaryClip ?: return@runOnMain null
        if (clip.itemCount <= 0) {
            null
        } else {
            val item = clip.getItemAt(0)
            item?.coerceToText(ctx)?.toString()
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

    @Test
    fun test01ColdStart() {
        traced("test01ColdStart") {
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
            // in the log but not required (emulator focus can lag).
            val resumedApprox = state.attached && !state.finishing && !state.destroyed
            // MainActivity implements the 4..128 slider with a progress offset
            // (max=124, progress = length-4, so the default length 32 reads as
            // raw progress 28). Accept the raw value when the slider instead
            // uses setMin(4) (raw progress == length): effective length is 32
            // either way.
            val rawProgress = state.seekProgress
            val effectiveLength = when (rawProgress) {
                28 -> 32
                else -> rawProgress
            }
            Log.i(
                TAG,
                "test01ColdStart generateButton=${state.generateFound};" +
                    "seekProgress=$rawProgress;effectiveLength=$effectiveLength;" +
                    "resumedApprox=$resumedApprox;hasWindowFocus=${state.focused}"
            )
            Assert.assertTrue(
                "cold start: generate button not found",
                state.generateFound
            )
            Assert.assertEquals(
                "cold start: effective length mismatch (rawProgress=$rawProgress)",
                32,
                effectiveLength
            )
            Assert.assertTrue(
                "cold start: activity not resumed-approx " +
                    "(attached=${state.attached}, finishing=${state.finishing}, destroyed=${state.destroyed})",
                resumedApprox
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

    @Test
    fun test02JniSmoke() {
        traced("test02JniSmoke") {
            var generated: ByteArray? = null
            try {
                generated = nativeGenerate(
                    length = 32, includeUpper = true, includeLower = true,
                    includeDigits = true, includeSymbols = true,
                    excludeAmbiguous = false, requireEachType = true
                )
                Assert.assertNotNull(
                    "jni smoke: default generate returned null",
                    generated
                )
                val g = generated!!
                Assert.assertEquals(
                    "jni smoke: default generate length",
                    32,
                    g.size
                )
                Assert.assertTrue(
                    "jni smoke: default generate not printable ASCII",
                    g.all { it.toInt() in 0x21..0x7E }
                )

                val entropy = nativeEntropyBits(
                    length = 32, includeUpper = true, includeLower = true,
                    includeDigits = true, includeSymbols = true,
                    excludeAmbiguous = false, requireEachType = true
                )
                val expected = expectedEntropy(32, listOf(26, 26, 10, 32))
                Assert.assertTrue(
                    "jni smoke: default entropy not finite",
                    entropy.isFinite()
                )
                Assert.assertEquals(
                    "jni smoke: default entropy mismatch",
                    expected,
                    entropy,
                    1e-6
                )

                // Illegal lengths: generate -> null, entropy -> NaN.
                for (badLength in listOf(-1, 0, 3, 129)) {
                    val bad = nativeGenerate(badLength, true, true, true, true, false, true)
                    try {
                        Assert.assertNull(
                            "jni smoke: illegal length $badLength generate should be null",
                            bad
                        )
                    } finally {
                        wipe(bad)
                    }
                    val badEntropy = nativeEntropyBits(badLength, true, true, true, true, false, true)
                    Assert.assertTrue(
                        "jni smoke: illegal length $badLength entropy should be NaN",
                        badEntropy.isNaN()
                    )
                }
                // No character class selected: empty charset is illegal.
                val noType = nativeGenerate(32, false, false, false, false, false, true)
                try {
                    Assert.assertNull(
                        "jni smoke: no-type generate should be null",
                        noType
                    )
                } finally {
                    wipe(noType)
                }
                val noTypeEntropy =
                    nativeEntropyBits(32, false, false, false, false, false, true)
                Assert.assertTrue(
                    "jni smoke: no-type entropy should be NaN",
                    noTypeEntropy.isNaN()
                )
            } finally {
                wipe(generated)
            }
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

    @Test
    fun test03AlgorithmConsistency() {
        traced("test03AlgorithmConsistency") {
            val excludeIterations = 200
            val requireIterations = 20

            // Digits only, length 10: every byte must be an ASCII digit.
            var digits: ByteArray? = null
            try {
                digits = nativeGenerate(10, false, false, true, false, false, true)
                Assert.assertNotNull(
                    "algorithm: digits-only generate returned null",
                    digits
                )
                val d = digits!!
                Assert.assertEquals(
                    "algorithm: digits-only length",
                    10,
                    d.size
                )
                Assert.assertTrue(
                    "algorithm: digits-only output not all ASCII digits",
                    d.all { it.toInt() in '0'.code..'9'.code }
                )
            } finally {
                wipe(digits)
            }

            // Exclude ambiguous: no output byte may be one of 0 O 1 l I o.
            val ambiguousBytes = AMBIGUOUS.toByteArray(Charsets.UTF_8).toSet()
            repeat(excludeIterations) {
                var out: ByteArray? = null
                try {
                    out = nativeGenerate(32, true, true, true, true, true, true)
                    Assert.assertNotNull(
                        "algorithm: exclude-ambiguous generate returned null",
                        out
                    )
                    val o = out!!
                    Assert.assertEquals(
                        "algorithm: exclude-ambiguous length",
                        32,
                        o.size
                    )
                    Assert.assertTrue(
                        "algorithm: exclude-ambiguous leaked an ambiguous char",
                        o.none { it in ambiguousBytes }
                    )
                } finally {
                    wipe(out)
                }
            }

            // Require-each-type with all four classes at minimum length 4:
            // every result must contain all four classes.
            repeat(requireIterations) {
                var out: ByteArray? = null
                try {
                    out = nativeGenerate(4, true, true, true, true, false, true)
                    Assert.assertNotNull(
                        "algorithm: require-each generate returned null",
                        out
                    )
                    val o = out!!
                    Assert.assertEquals(
                        "algorithm: require-each length",
                        4,
                        o.size
                    )
                    var mask = 0
                    for (byte in o) mask = mask or typeBitOf(byte)
                    Assert.assertEquals(
                        "algorithm: require-each result missing a character class (mask)",
                        15,
                        mask
                    )
                } finally {
                    wipe(out)
                }
            }
            Log.i(
                TAG,
                "test03AlgorithmConsistency digitsOnlyOk=true;" +
                    "excludeIterations=$excludeIterations;excludeAmbiguousOk=true;" +
                    "requireIterations=$requireIterations;requireEachTypeOk=true"
            )
        }
    }

    // ------------------------------------------------------------------
    // Item 4: UI flow generate -> hidden -> show -> hide -> param change
    // ------------------------------------------------------------------

    private class DisplayCapture(val view: TextView, val isBullets: Boolean, val length: Int)

    @Test
    fun test04UiFlow() {
        traced("test04UiFlow") {
            val activity = requireActivity()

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
            Assert.assertTrue(
                "ui flow: hidden display is not bullets-only",
                capture.isBullets
            )
            Assert.assertTrue(
                "ui flow: hidden display is empty",
                capture.length > 0
            )
            val displayView = capture.view

            // Phase B: check "show" -> plaintext of length 32, printable ASCII.
            // 点击与读取拆成两个主线程块并在中间 idle 等待，避免同块内即时读
            // 到切换前的旧文本；失败消息只带长度/布尔（不含文本内容）。
            val showCheckedAfterClick: Boolean = runOnMain {
                val views = collectViews(rootOf(activity))
                val show = findShowCheckBox(activity, views)
                    ?: throw AssertionError("show-password checkbox not found by text/id")
                if (!show.isChecked) show.performClick()
                show.isChecked
            }
            idleWait()
            val shownLength: Int = runOnMain {
                val text = textOf(displayView)
                Assert.assertTrue(
                    "ui flow: shown display is not plaintext " +
                        "(showChecked=$showCheckedAfterClick len=${text.length} " +
                        "bullets=${isBulletOnly(text)} " +
                        "outOfRangeCodes=${text.filter { it.code !in 0x21..0x7E }.map { it.code }.distinct().sorted()})",
                    !isBulletOnly(text) && text.none { it.code !in 0x21..0x7E }
                )
                text.length
            }
            idleWait()
            Assert.assertEquals(
                "ui flow: shown length is not 32",
                32,
                shownLength
            )

            // Phase C: uncheck "show" -> bullets again.
            runOnMain {
                val views = collectViews(rootOf(activity))
                val show = findShowCheckBox(activity, views)
                    ?: throw AssertionError("show-password checkbox not found by text/id")
                if (show.isChecked) show.performClick()
            }
            idleWait()
            val hiddenAgain: Boolean = runOnMain {
                isBulletOnly(textOf(displayView))
            }
            idleWait()
            Assert.assertTrue(
                "ui flow: re-hide did not return to bullets",
                hiddenAgain
            )

            // Phase D: uncheck uppercase -> password invalidated (empty or
            // bullets) and, if a copy button exists, it must be disabled.
            runOnMain {
                val views = collectViews(rootOf(activity))
                val upper = findUpperCheckBox(activity, views)
                    ?: throw AssertionError("uppercase checkbox not found by text/id")
                if (upper.isChecked) upper.performClick()
            }
            idleWait()
            val phaseD: Triple<Boolean, Boolean?, Boolean> = runOnMain {
                val views = collectViews(rootOf(activity))
                val displayText = textOf(displayView)
                val cleared = displayText.isEmpty() || isBulletOnly(displayText)
                val copy = findCopyButton(activity, views)
                Triple(cleared, copy?.isEnabled, copy != null)
            }
            idleWait()
            Assert.assertTrue(
                "ui flow: param change did not clear display",
                phaseD.first
            )
            Assert.assertTrue(
                "ui flow: copy button not found",
                phaseD.third
            )
            Assert.assertTrue(
                "ui flow: copy button still enabled after invalidation",
                phaseD.second == false
            )
            Log.i(
                TAG,
                "test04UiFlow hiddenBullets=true;shownLength32=true;" +
                    "rehideBullets=$hiddenAgain;paramChangeCleared=${phaseD.first};" +
                    "copyEnabledAfterInvalidation=${phaseD.second}"
            )
        }
    }

    // ------------------------------------------------------------------
    // Item 5: ClipboardGuard copy + timed clear, external replace safety
    // ------------------------------------------------------------------

    @Test
    fun test05ClipboardCopyAndClear() {
        traced("test05ClipboardCopyAndClear") {
            awaitWindowFocus(requireActivity())
            val callbacksA = Collections.synchronizedList(mutableListOf<String>())

            // 5a: copy sentinel with a 2s timeout; after 2.5s it must be gone.
            // ClipboardGuard requires every public call on the main thread,
            // including construction-adjacent probes and onDestroy below.
            val guardA: ClipboardGuard = runOnMain {
                ClipboardGuard(InstrumentationRegistry.getInstrumentation().targetContext)
            }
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
                Assert.assertTrue(
                    "clipboard: clipboard is not the sentinel shortly after copy",
                    immediateMatches
                )

                sleepAndIdle(2_250) // total wait after copy: ~2.5s
                val afterClear = readClipboardTextOnMain()
                Assert.assertTrue(
                    "clipboard: clipboard not cleared after timeout",
                    clipboardClearedText(afterClear)
                )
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
            Assert.assertTrue(
                "clipboard: no clear callback message received",
                sawClearCallbackA
            )

            // 5b: external replacement must NOT be cleared by our timer.
            val callbacksB = Collections.synchronizedList(mutableListOf<String>())
            val guardB: ClipboardGuard = runOnMain {
                ClipboardGuard(InstrumentationRegistry.getInstrumentation().targetContext)
            }
            val charsB = SENTINEL_A.toCharArray()
            try {
                runOnMain {
                    guardB.copySensitive(charsB, 2L) { message -> callbacksB.add(message) }
                }
                // Immediately overwrite the clipboard from the test side.
                runOnMain {
                    val cm = clipboardManagerOnMain(
                        InstrumentationRegistry.getInstrumentation().targetContext
                    )
                    cm.setPrimaryClip(ClipData.newPlainText("other", SENTINEL_OTHER))
                }
                sleepAndIdle(2_500)
                val afterExternal = readClipboardTextOnMain()
                Assert.assertTrue(
                    "clipboard: external clipboard content was cleared or changed",
                    afterExternal == SENTINEL_OTHER
                )
            } finally {
                try {
                    runOnMain { guardB.onDestroy() }
                } catch (_: Throwable) {
                }
                charsB.fill('\u0000')
            }
            val callbackCountB = synchronized(callbacksB) { callbacksB.size }
            Log.i(
                TAG,
                "test05ClipboardCopyAndClear pendingAfterCopy=$pendingAfterCopyA;" +
                    "sawClearCallback=$sawClearCallbackA;" +
                    "externalReplacementPreserved=true;externalCaseCallbacks=$callbackCountB"
            )
        }
    }

    // ------------------------------------------------------------------
    // Item 6: rotation must not preserve the plaintext password
    // ------------------------------------------------------------------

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

    private class RotationInspection(
        val generateExists: Boolean,
        val seekExists: Boolean,
        val displayEmptyOrBullets: Boolean,
        val plaintextLikeShown: Boolean
    )

    /**
     * Inspect a freshly recreated activity (on the main thread via
     * runOnMain; no plaintext is retained or compared - the pre-rotation
     * plaintext is dropped before recreate() and this check instead
     * requires the password display to be empty/bullets-only and no
     * 32-char printable-ASCII plaintext-like text to be shown anywhere).
     */
    private fun inspectRotationOnMain(activity: Activity): RotationInspection = runOnMain {
        val views = collectViews(rootOf(activity))
        val plainViews = views.filterIsInstance<TextView>()
            .filter { it !is Button && it !is CompoundButton && it !is EditText }
        RotationInspection(
            generateExists = findGenerateButton(activity, views) != null,
            seekExists = views.any { it is SeekBar },
            displayEmptyOrBullets = plainViews.any {
                val text = textOf(it)
                text.isEmpty() || isBulletOnly(text)
            },
            plaintextLikeShown = plainViews.any {
                val text = textOf(it)
                text.length == 32 && !isBulletOnly(text) &&
                    text.all { ch -> ch.code in 0x21..0x7E }
            }
        )
    }

    @Test
    fun test06Rotation() {
        traced("test06Rotation") {
            val activity0 = requireActivity()
            val sc = scenario
                ?: throw AssertionError("ActivityScenario not launched (setUp did not run)")

            // Generate and reveal; assert shape only inside this scope,
            // then do not retain the plaintext across recreate()
            // (no CharArray copy is kept, the local goes out of scope).
            run {
                val plaintext: String = runOnMain { generateAndRevealOnMain(activity0) }
                idleWait()
                Assert.assertEquals(
                    "rotation: pre-rotation display length is not 32",
                    32,
                    plaintext.length
                )
                Assert.assertFalse(
                    "rotation: pre-rotation display is still bullets",
                    isBulletOnly(plaintext)
                )
            }

            // Two recreations, mirroring the old landscape+portrait
            // rotations. Each must yield a new instance whose controls
            // exist and whose password display is empty/bullets-only.
            var previousActivity: Activity = activity0
            repeat(2) { round ->
                sc.recreate()
                idleWait()
                val freshActivity = captureCurrentActivity()
                Assert.assertNotSame(
                    "rotation round ${round + 1}: activity instance unchanged after recreate",
                    previousActivity,
                    freshActivity
                )
                val inspection = inspectRotationOnMain(freshActivity)
                idleWait()
                Log.i(
                    TAG,
                    "test06Rotation round=${round + 1} " +
                        "controlsGenerate=${inspection.generateExists};" +
                        "controlsSeek=${inspection.seekExists};" +
                        "displayEmptyOrBullets=${inspection.displayEmptyOrBullets};" +
                        "plaintextLikeShown=${inspection.plaintextLikeShown}"
                )
                Assert.assertTrue(
                    "rotation round ${round + 1}: generate button missing after recreate",
                    inspection.generateExists
                )
                Assert.assertTrue(
                    "rotation round ${round + 1}: seek bar missing after recreate",
                    inspection.seekExists
                )
                Assert.assertTrue(
                    "rotation round ${round + 1}: password display not empty/bullets after recreate",
                    inspection.displayEmptyOrBullets
                )
                Assert.assertFalse(
                    "rotation round ${round + 1}: plaintext-like password still shown after recreate",
                    inspection.plaintextLikeShown
                )
                previousActivity = freshActivity
            }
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

    @Test
    fun test07NoPersistence() {
        traced("test07NoPersistence") {
            val target = InstrumentationRegistry.getInstrumentation().targetContext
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
            Log.i(TAG, "test07NoPersistence scannedFiles=$scanned;containsSentinel=$containsSentinel")
            Assert.assertFalse(
                "no persistence: test sentinel found in app-private storage",
                containsSentinel
            )
        }
    }

    // ------------------------------------------------------------------
    // Item 8: consecutive copies
    // ------------------------------------------------------------------

    @Test
    fun test08ConsecutiveCopy() {
        traced("test08ConsecutiveCopy") {
            awaitWindowFocus(requireActivity())
            val callbacks = Collections.synchronizedList(mutableListOf<String>())
            val guard: ClipboardGuard = runOnMain {
                ClipboardGuard(InstrumentationRegistry.getInstrumentation().targetContext)
            }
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
                Assert.assertTrue(
                    "consecutive copy: intermediate clipboard is not the second sentinel",
                    intermediateIsB
                )
                // Past both 2s deadlines: B's own task must have cleared it.
                sleepAndIdle(1_300)
                val finalText = readClipboardTextOnMain()
                Assert.assertTrue(
                    "consecutive copy: clipboard not cleared after second timeout",
                    clipboardClearedText(finalText)
                )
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
            val callbackCount = synchronized(callbacks) { callbacks.size }
            Log.i(
                TAG,
                "test08ConsecutiveCopy intermediateIsB=true;" +
                    "clearedAfterSecondTimeout=true;hasPendingAtEnd=$pendingAtEnd;" +
                    "callbacks=$callbackCount"
            )
        }
    }
}
