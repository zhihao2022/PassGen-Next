package com.zhihao2022.passgennext

/*
 * ClipboardGuard：Android 剪贴板敏感内容复制与定时清除。
 *
 * 归属确认原理：
 * 1. copySensitive 只把传入 CharArray 转为短暂存在的局部 String 与其 UTF-8 字节，
 *    计算该字节序列的 SHA-256 后立即把字节数组清零；本类不把明文字符串、CharArray
 *    引用或字节数组存入字段。CharArray 的所有权仍归调用方（B），本类不回写、
 *    不清零调用方数组、不缓存其引用。String 本身不可变、无法清零，只能做到不缓存。
 * 2. 到期（或恢复前台后发现已到期）时，本类只在应用处于前台时读取当前剪贴板首个
 *    文本项，计算其 UTF-8 SHA-256 并与任务保存的哈希比对。仅当完全相等时才调用
 *    clearPrimaryClip()；不相等则绝不清除当前内容，因为当前内容可能已是用户或
 *    其它应用后来复制的新内容，避免误清他人内容。
 * 3. 每个任务另有随机 nonce，Handler 回调执行时先确认当前待清除任务的 nonce 仍是
 *    自己；新内容写入成功后才取消旧任务的全部回调，所以旧定时器不可能在后来清除
 *    新复制的内容，写入失败时旧任务也仍有效。nonce 与哈希都只存在于内存中的待清除
 *    任务，任务结束、被新任务取代或真正的销毁（onDestroy）时随任务对象一起丢弃；
 *    本类不写日志、不落盘、不联网。配置变更（旋转等）时调用方应通过
 *    onRetainNonConfigurationInstance 保留本实例并跳过本次 onDestroy 转发，
 *    使未到期清除任务不因重建丢失（见 rebindStatusCallback）。
 *
 * 检查与清除之间的竞态（与 SECURITY.md 的披露口径一致）：
 * - ClipboardManager 没有“比对成功才原子清除”的 API。读取文本、计算哈希、调用
 *   clearPrimaryClip() 是三个连续动作，其中存在一个极短的窗口：如果另一个进程
 *   恰好在这个窗口内写入了新剪贴板内容，本类仍可能把刚被替换的内容清掉。
 *   后果是误清而非泄密，属于本机系统剪贴板无法提供原子比较并清除时的固有限制。
 * - 若替换发生在读取之前，则哈希不会相等，本类不会清除新内容。窗口仅限于本类
 *   在主线程上连续执行读、比对、清除这几步之间的时间，不能消除、只能如实披露。
 *
 * 后台限制与延迟重试策略：
 * - Android 10 起，非前台应用读取剪贴板会受到系统限制，可能拿到空内容。本类不尝试
 *   在后台读取或清除剪贴板，不启动服务、不使用后台 Timer 线程操作 ClipboardManager。
 * - onPause() 只登记“不在前台”；若到期回调在此期间触发，则不读剪贴板、保留任务。
 *   onResume() 把应用重新登记为前台，并仅在任务已经到期时补做一次 attemptClear()。
 * - 若已在前台却仍读不到可确认的文本（例如焦点尚未就绪、系统返回空剪贴板、
 *   剪贴板中无文本项或读取抛异常），则无法确认归属：本类不盲目清除；先以 1 秒
 *   间隔有界重试至多 5 次（覆盖 onResume 后焦点/剪贴板尚未就绪的瞬间），仍读不到
 *   才丢弃任务并通过状态回调提示用户手动清除。
 *
 * 敏感标记的保护范围：
 * - API 29 起，本类通过 ClipDescription.EXTRA_IS_SENSITIVE 声明内容敏感，目的是
 *   请求系统与其它应用不要把本内容纳入剪贴板预览、历史或云同步等留存路径。
 * - 该标记仅是一项声明：会读取标记的应用可以选择尊重或不尊重，恶意或不合规应用
 *   可以忽略它，最终行为取决于系统、设备厂商实现与各应用自身策略。它不是加密，
 *   也不是访问控制，不能阻止已获准读取剪贴板的应用读到内容。本类只向 ClipboardManager
 *   写入，无法保证所有设备与应用都按声明处理。
 *
 * 线程与生命周期约定：
 * - 所有公共方法与 Handler 回调都要求在主线程调用；调用方不要从后台线程调用本类。
 *   因此本类不需要锁，这也保证“取消旧任务、新任务生效、到期比对清除”不会互相穿插。
 * - 调用方应持有一个 ClipboardGuard 实例，并转发 onPause()/onResume()/onDestroy()。
 *   初始状态按前台处理，直到首次 onPause() 明确登记后台；真实界面切换仍须按生命周期
 *   及时调用 onResume() 与 onPause() 同步状态。
 */

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import java.security.MessageDigest
import java.util.UUID

/**
 * 纯逻辑的哈希与归属判断函数。
 *
 * 这里只依赖 Kotlin 标准库和 [MessageDigest]，不引用任何 Android 类，因此可在 JVM
 * 单元测试中直接调用 [ClipboardGuardMath]，不会触发 Android 类初始化。
 */
object ClipboardGuardMath {

    private val HEX_DIGITS = charArrayOf(
        '0', '1', '2', '3', '4', '5', '6', '7',
        '8', '9', 'a', 'b', 'c', 'd', 'e', 'f'
    )

    /**
     * 计算 [bytes] 的 SHA-256 并返回小写十六进制字符串。
     *
     * 本函数不修改入参；需要清零入参的调用方应在调用后自行把字节数组填零。
     */
    internal fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val result = StringBuilder(digest.size * 2)
        for (byte in digest) {
            val value = byte.toInt() and 0xFF
            result.append(HEX_DIGITS[value shr 4])
            result.append(HEX_DIGITS[value and 0x0F])
        }
        return result.toString()
    }

    /**
     * 判断当前剪贴板文本是否与任务保存的哈希完全一致。
     *
     * [currentClipText] 为 null 时无法确认归属，返回 false；调用方不得仅凭 false
     * 就清除剪贴板。比对前会把当前文本的 UTF-8 字节算完后立即填零，文本字符串
     * 本身只在本函数内短暂使用，不会被保存。
     */
    internal fun shouldClear(storedHash: String, currentClipText: String?): Boolean {
        if (currentClipText == null) {
            return false
        }
        val utf8Bytes = currentClipText.toByteArray(Charsets.UTF_8)
        return try {
            sha256Hex(utf8Bytes).equals(storedHash, ignoreCase = true)
        } finally {
            utf8Bytes.fill(0.toByte())
        }
    }
}

/**
 * Android 剪贴板定时清除守卫。
 *
 * 本类只使用 Android framework API，不依赖 AndroidX。所有公共方法都必须在主线程
 * 调用；事件处理也运行在主线程。状态只通过 copySensitive 传入的 onStatus 回调
 * 以固定中文文案报告，不记录、不输出任何密码或剪贴板明文。
 */
class ClipboardGuard(context: Context) {

    /**
     * 一次待清除任务的内存记录。
     *
     * 注意这里没有明文字段，只有 nonce、密码 UTF-8 字节的 SHA-256、复制时间、
     * 超时设置与状态回调引用。[token] 就是 nonce 字符串对象本身，专供
     * [Handler.removeCallbacksAndMessages] 按代际隔离取消；[runnable] 是本任务
     * 实际投递到 Handler 的那一个 Runnable，取消时两者都会使用。
     */
    private class PendingTask(
        val nonce: String,
        val hashHex: String,
        val copiedAtElapsedMs: Long,
        timeoutSecsInitial: Long,
        onStatusInitial: (String) -> Unit
    ) {
        val token: Any = nonce

        var timeoutSecs: Long = timeoutSecsInitial

        var runnable: Runnable? = null

        /** 配置变更后由新 Activity 实例重绑，避免状态回调落到已销毁实例。 */
        var onStatus: (String) -> Unit = onStatusInitial

        /** 前台读空时的有界重试计数（见 attemptClear）。 */
        var foregroundReadRetries: Int = 0
    }

    private companion object {
        const val DEFAULT_TIMEOUT_SECS: Long = 30L

        /** 前台读空重试次数上限与间隔（见 attemptClear）。 */
        const val MAX_FOREGROUND_READ_RETRIES: Int = 5
        const val FOREGROUND_READ_RETRY_DELAY_MS: Long = 1000L
    }

    // 只持有 applicationContext，避免意外延长 Activity 的生命周期。
    private val appContext: Context = context.applicationContext

    private val clipboardManager: ClipboardManager? =
        appContext.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager

    private val handler: Handler = Handler(Looper.getMainLooper())

    // true 表示调用方最近一次生命周期登记为前台；由 onPause/onResume 维护。
    private var foreground: Boolean = true

    private var destroyed: Boolean = false

    // 最近一次生效的超时秒数。无待清除任务时 setTimeoutSecs 只更新这个值，
    // 不会凭空创建任务；下一次 copySensitive 会用其传入值同步此值。
    private var storedTimeoutSecs: Long = DEFAULT_TIMEOUT_SECS

    private var pendingTask: PendingTask? = null

    /**
     * 把 [text] 作为敏感内容写入系统剪贴板，并登记到期清除任务。
     *
     * 复制成功后通过 [onStatus] 回报“已复制，将在 X 秒后清除剪贴板”；写入剪贴板
     * 失败时回报“复制失败，请重试”，且不会新建清除任务。调用方拥有的 [text]
     * 数组不会被本函数修改或保存。
     *
     * 本方法必须在主线程调用。
     */
    fun copySensitive(text: CharArray, timeoutSecs: Long, onStatus: (String) -> Unit) {
        if (destroyed) {
            onStatus("复制失败，请重试")
            return
        }

        val effectiveTimeoutSecs = timeoutSecs.coerceAtLeast(0L)

        // 旧任务的取消推迟到新内容写入成功之后（见下）：写入失败时旧密码的
        // 定时清除仍然有效；本方法在主线程同步执行，取消前旧回调不会插入执行。

        // 只短暂构造明文 String 以供 ClipboardManager 使用；计算哈希后立即清零
        // 其 UTF-8 字节数组。String 本身不存入任何字段，返回后只剩局部引用消亡。
        val plainText = String(text)
        val utf8Bytes = plainText.toByteArray(Charsets.UTF_8)
        val hashHex: String
        try {
            hashHex = ClipboardGuardMath.sha256Hex(utf8Bytes)
        } finally {
            utf8Bytes.fill(0.toByte())
        }

        val manager = clipboardManager
        if (manager == null) {
            onStatus("复制失败，请重试")
            return
        }

        val clipData: ClipData
        try {
            // 标签固定为应用名，绝不包含密码文本。
            clipData = ClipData.newPlainText("PassGen-Next", plainText)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                clipData.description.extras = PersistableBundle().apply {
                    putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
                }
            }
        } catch (e: Exception) {
            onStatus("复制失败，请重试")
            return
        }

        try {
            manager.setPrimaryClip(clipData)
        } catch (e: Exception) {
            // SecurityException 及其它写入异常都走统一失败路径，不新建任务，
            // 也不谎报已复制；旧任务保持不变，其定时清除仍对旧内容有效。
            onStatus("复制失败，请重试")
            return
        }

        // 写入成功后才取消旧任务：在此之前旧定时器若到期也只会处理旧归属，
        // 主线程同步执行保证其不会在本函数返回前插入清除新内容。
        pendingTask?.let { oldTask -> discardTask(oldTask) }

        val nonce = UUID.randomUUID().toString()
        val copiedAt = SystemClock.elapsedRealtime()
        storedTimeoutSecs = effectiveTimeoutSecs
        val task = PendingTask(
            nonce = nonce,
            hashHex = hashHex,
            copiedAtElapsedMs = copiedAt,
            timeoutSecsInitial = storedTimeoutSecs,
            onStatusInitial = onStatus
        )

        pendingTask = task

        // Runnable 捕获本任务的 nonce；执行时若当前任务已不是自己，直接退出。
        val runnable = Runnable {
            val currentTask = pendingTask ?: return@Runnable
            if (currentTask.nonce != nonce) {
                return@Runnable
            }
            attemptClear()
        }
        task.runnable = runnable

        scheduleTask(task, timeoutMsSaturated(effectiveTimeoutSecs))

        onStatus("已复制，将在${effectiveTimeoutSecs}秒后清除剪贴板")
    }

    /**
     * 更新超时秒数。
     *
     * 若当前有待清除任务，先取消其已投递的回调，再按
     * “copiedAt + 新超时时长 - 现在”的剩余时间重新投递；已经到期的任务将
     * 以 0 延迟立即投递。无待清除任务时只保存新值，不创建任务。本方法没有
     * 对应的失败点，因此不会发出虚假的结果状态。
     *
     * 本方法必须在主线程调用。
     */
    fun setTimeoutSecs(secs: Long) {
        val effectiveSecs = secs.coerceAtLeast(0L)
        storedTimeoutSecs = effectiveSecs

        val task = pendingTask ?: return
        task.timeoutSecs = storedTimeoutSecs

        cancelTaskCallbacks(task)
        val now = SystemClock.elapsedRealtime()
        scheduleTask(task, remainingDelayMs(task, now))
    }

    /**
     * 登记应用进入后台：仅把前台标志置为 false。
     *
     * 后台期间既不读取剪贴板，也不清除剪贴板；若定时回调在后台触发，
     * [attemptClear] 会直接保留任务，等 [onResume] 后再处理。
     *
     * 本方法必须在主线程调用。
     */
    fun onPause() {
        foreground = false
    }

    /**
     * 登记应用回到前台。
     *
     * 若存在已经到期的未清任务，立即安全尝试清除；若尚未到期，则不提前清除，
     * 已投递的定时回调会照常在到期时处理。
     *
     * 本方法必须在主线程调用。
     */
    fun onResume() {
        if (destroyed) {
            return
        }
        foreground = true

        val task = pendingTask ?: return
        val now = SystemClock.elapsedRealtime()
        if (now >= dueAtElapsedMs(task)) {
            attemptClear()
        }
    }

    /**
     * 销毁守卫：取消本实例投递到 Handler 的全部回调，并丢弃任务、token 与哈希。
     *
     * 本方法不强行清除剪贴板：销毁时无法再确认当前剪贴板是否仍为本应用写入的
     * 内容，贸然清除可能误删用户后来复制的内容。调用方应在销毁前让仍在前台的
     * 界面自行决定后续提示。
     *
     * 本方法必须在主线程调用。
     */
    fun onDestroy() {
        destroyed = true
        foreground = false

        // null token 表示取消本 Handler 的全部待处理消息；本 Handler 只属于本实例。
        handler.removeCallbacksAndMessages(null)

        // 丢弃待清除任务对象，连同其中的 nonce、哈希与状态回调引用一起释放。
        pendingTask = null
    }

    /** 当前是否存在尚未完成、未被取代的到期清除任务。供测试探针使用。 */
    fun hasPending(): Boolean {
        return pendingTask != null
    }

    /**
     * 配置变更（旋转等）保留本实例后，由新 Activity 实例重绑状态回调，
     * 使后续清除结果回调落到新实例而非已销毁的旧实例。无待清除任务时无操作。
     * 本方法必须在主线程调用。
     */
    fun rebindStatusCallback(onStatus: (String) -> Unit) {
        pendingTask?.onStatus = onStatus
    }

    /**
     * 到期或恢复前台时的安全清除尝试。
     *
     * 只有前台可见时才允许读取并比对剪贴板；后台时直接保留任务等待 [onResume]。
     * 前台读不到文本则无法确认归属，不清除并丢弃任务；读到文本时仅当哈希相等
     * 才清除；相等时先立即清除、再丢弃任务并回调，以尽量缩短“检查与清除”
     * 之间的竞态窗口。
     */
    private fun attemptClear() {
        val task = pendingTask ?: return
        if (destroyed) {
            return
        }
        if (!foreground) {
            // 后台限制下不读、不清剪贴板，保留 pending 等待 onResume()。
            return
        }

        val currentText: String? = readCurrentClipText()
        if (currentText == null) {
            // 前台仍无可读文本：可能是 onResume 后焦点尚未就绪的瞬间，有界重试
            // 至多 5 次（每次间隔 1 秒）；用尽后无法确认归属，不得盲目清除。
            if (task.foregroundReadRetries < MAX_FOREGROUND_READ_RETRIES) {
                task.foregroundReadRetries++
                scheduleTask(task, FOREGROUND_READ_RETRY_DELAY_MS)
                return
            }
            discardTask(task)
            task.onStatus("剪贴板内容无法确认，未自动清除，请手动清除")
            return
        }

        val matches = ClipboardGuardMath.shouldClear(task.hashHex, currentText)
        // currentText 只在此局部使用，不写入字段；其 UTF-8 字节副本已在
        // shouldClear 内算完哈希后填零。String 本身无法清零，离开作用域即释放引用。
        if (matches) {
            val cleared = tryClearPrimaryClip()
            discardTask(task)
            if (cleared) {
                task.onStatus("剪贴板已清除")
            } else {
                task.onStatus("剪贴板内容无法确认，未自动清除，请手动清除")
            }
        } else {
            // 当前内容已被替换：绝不清除用户或其它应用的新内容。
            discardTask(task)
            task.onStatus("剪贴板已被其他内容替换，未清除")
        }
    }

    /**
     * 读取当前剪贴板第一个文本项的文本。
     *
     * @return 读到的文本（可为空字符串），或在无剪贴板、无文本项、系统服务缺失、
     * 读取异常时返回 null；null 表示“无法确认归属”，不表示剪贴板为空。
     */
    private fun readCurrentClipText(): String? {
        val manager = clipboardManager ?: return null
        return try {
            val clip = manager.primaryClip
            if (clip == null) {
                null
            } else {
                var foundText: String? = null
                var index = 0
                while (index < clip.itemCount && foundText == null) {
                    foundText = clip.getItemAt(index).text?.toString()
                    index++
                }
                foundText
            }
        } catch (e: Exception) {
            // 后台限制、权限或系统异常都可能让读取失败；统一视为无法确认归属，
            // 交由 attemptClear 按前台状态决定保留任务还是提示手动清除。
            null
        }
    }

    /** 尝试清除系统主剪贴板；成功返回 true，SecurityException 等异常返回 false。 */
    private fun tryClearPrimaryClip(): Boolean {
        val manager = clipboardManager ?: return false
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                manager.clearPrimaryClip()
            } else {
                // API 29 以下没有公开的清除主剪贴板方法，只能写入空文本兜底；
                // minSdk 29 时不会走这里。调用方仍按本函数结果报告成功与否。
                manager.setPrimaryClip(ClipData.newPlainText("", ""))
            }
            true
        } catch (e: Exception) {
            false
        }
    }

    /** 取消指定任务已投递的 Handler 回调（按 Runnable 与 token 双重取消）。 */
    private fun cancelTaskCallbacks(task: PendingTask) {
        task.runnable?.let { runnable -> handler.removeCallbacks(runnable) }
        handler.removeCallbacksAndMessages(task.token)
    }

    /** 在 [pendingTask] 仍指向 [task] 时把它丢弃，并取消其回调。 */
    private fun discardTask(task: PendingTask) {
        if (pendingTask === task) {
            pendingTask = null
        }
        cancelTaskCallbacks(task)
    }

    /** 先取消该任务旧的投递，再按 [delayMs] 毫秒重新投递其 Runnable。 */
    private fun scheduleTask(task: PendingTask, delayMs: Long) {
        val runnable = task.runnable ?: return
        cancelTaskCallbacks(task)
        handler.postDelayed(runnable, delayMs)
    }

    /** 计算任务的到期时刻（elapsedRealtime 时间轴），饱和处理溢出。 */
    private fun dueAtElapsedMs(task: PendingTask): Long {
        val timeoutMs = timeoutMsSaturated(task.timeoutSecs)
        val copiedAt = task.copiedAtElapsedMs
        return if (copiedAt > Long.MAX_VALUE - timeoutMs) {
            Long.MAX_VALUE
        } else {
            copiedAt + timeoutMs
        }
    }

    /** 计算从 [now] 到任务到期时刻的剩余毫秒数，已到期时返回 0。 */
    private fun remainingDelayMs(task: PendingTask, now: Long): Long {
        val dueAt = dueAtElapsedMs(task)
        return if (dueAt <= now) 0L else dueAt - now
    }

    /** 把非负秒数饱和换算为毫秒数，避免乘法溢出。 */
    private fun timeoutMsSaturated(timeoutSecs: Long): Long {
        if (timeoutSecs <= 0L) {
            return 0L
        }
        return if (timeoutSecs > Long.MAX_VALUE / 1000L) {
            Long.MAX_VALUE
        } else {
            timeoutSecs * 1000L
        }
    }
}
