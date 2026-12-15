package com.zhihao2022.passgennext

import android.annotation.SuppressLint
import android.app.Activity
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.CompoundButton
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Spinner
import android.widget.TextView
import java.util.Arrays
import java.util.Locale

/**
 * PassGen-Next Android 原生界面：单 Activity + 纯 framework Views（程序化构建，
 * 无 XML layout、无 AndroidX、无 Compose）。
 *
 * 安全约束（与 SECURITY.md / Windows 客户端一致）：
 * - 当前密码只以 [passwordChars]（CharArray）长持；失效时清零并置 null。
 * - 从原生层取回的 ByteArray 立即转 CharArray 并清零字节数组。
 * - 密码默认隐藏（圆点串不泄长度），每次生成后强制隐藏；参数变更立即失效旧密码。
 * - 窗口加 FLAG_SECURE；密码控件禁用自动填充；不写任何日志，不持久化密码状态。
 * - 披露：显示密码时本类向 TextView 传入 CharArray 副本并在调用后立即清零该
 *   副本数组；但 Android TextView 内部会由此构造并持有 String 副本，这份
 *   String 副本无法被 CharArray 清零擦除（不可变、待 GC 回收）。因此进程内存
 *   残留的披露与 SECURITY.md 一致：恶意本地进程/内存读取不在防御范围内。
 *
 * ClipboardGuard 对接（已按 C 交付的 ClipboardGuard.kt 核对签名）：
 * copySensitive(CharArray, Long, (String) -> Unit)、setTimeoutSecs(Long)、
 * onPause()、onResume()、onDestroy()。销毁时调 onDestroy() 而非基础接口里
 * 出现的 cancelPendingOnDestroy()/cancelPending(Boolean) 别名（C 未提供该名）。
 * C 的 copySensitive 同步消费入参、不保存 CharArray 引用也不回写调用方数组，
 * 且要求全部调用在主线程；本类因此传入副本并在返回后清零该副本。
 */
class MainActivity : Activity() {

    companion object {
        private const val MIN_LENGTH = 4
        private const val MAX_LENGTH = 128
        private const val DEFAULT_LENGTH = 32
        private const val DEFAULT_TIMEOUT_INDEX = 1
        private val TIMEOUT_SECS = longArrayOf(15L, 30L, 60L)
        // 与 Windows 端 HIDDEN_DOTS 一致：恒定 12 个圆点，不随密码长度变化。
        private val HIDDEN_DOTS: String = "•".repeat(12)
    }

    // 主题颜色（全部来自主题属性解析，深色/浅色跟随系统，不写死十六进制色值）。
    // getColor 的兜底色仅在主题缺失对应属性时生效（Color.BLACK/WHITE 具名常量）。
    private var primaryColor: Int = 0
    private var secondaryColor: Int = 0
    private var backgroundColor: Int = 0
    private var accentColor: Int = 0

    private lateinit var lengthSeekBar: SeekBar
    private lateinit var lengthEdit: EditText
    private lateinit var upperCheckBox: CheckBox
    private lateinit var lowerCheckBox: CheckBox
    private lateinit var digitsCheckBox: CheckBox
    private lateinit var symbolsCheckBox: CheckBox
    private lateinit var excludeAmbiguousCheckBox: CheckBox
    private lateinit var requireEachCheckBox: CheckBox
    private lateinit var passwordView: TextView
    private lateinit var showCheckBox: CheckBox
    private lateinit var generateButton: Button
    private lateinit var copyButton: Button
    private lateinit var timeoutSpinner: Spinner
    private lateinit var entropyView: TextView
    private lateinit var statusView: TextView

    /** 与滑块“已提交值”镜像的长度（触摸拖动中的中间值只同步编辑框文本）。 */
    private var currentLength: Int = DEFAULT_LENGTH

    /** 当前密码的唯一长持副本；失效即清零并置 null，禁止改存 String 字段。 */
    private var passwordChars: CharArray? = null

    private var showPassword: Boolean = false

    /** 防同步回环：程序化改控件（如滑块<->编辑框互同步）期间为 true。 */
    private var updating: Boolean = false

    /** 手指正按住滑块拖动时为 true；此间只同步文本，终值在松手时提交。 */
    private var sliderTracking: Boolean = false

    private var timeoutSecs: Long = TIMEOUT_SECS[DEFAULT_TIMEOUT_INDEX]

    private lateinit var clipboardGuard: ClipboardGuard

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // 防截屏/录屏窥看密码显示区（系统截屏能力以系统设置为准）。
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        resolveThemeColors()
        // 配置变更（旋转等）时保留同一个 ClipboardGuard 实例，使未到期的
        // 剪贴板清除任务不因 Activity 重建丢失（R2-01）；其余情况新建。
        clipboardGuard = (lastNonConfigurationInstance as? ClipboardGuard)
            ?: ClipboardGuard(this)
        clipboardGuard.rebindStatusCallback { message -> setStatus(message) }
        val content = buildContentView()
        setContentView(content)
        applyEdgeToEdgeInsets()
        // 与 Windows 端一致：初始熵计算成功 -> 状态“就绪”；失败 -> 熵标签不可用
        // 且状态显示熵错误文案（由 refreshEntropy 内部设置）。
        if (refreshEntropy()) {
            setStatus("就绪")
        }
    }

    override fun onPause() {
        super.onPause()
        sliderTracking = false
        // 后台前先切回隐藏：同步取消“显示密码”勾选并换回圆点串。
        if (showPassword) {
            setShowChecked(false)
            if (::passwordView.isInitialized) {
                refreshPasswordDisplay()
            }
        }
        // 登记待清除的焦点恢复重试；不在后台强行清剪贴板（C 的语义）。
        if (::clipboardGuard.isInitialized) {
            clipboardGuard.onPause()
        }
    }

    override fun onResume() {
        super.onResume()
        // 焦点恢复后由 C 安全重试到期的剪贴板清除（见上方对接说明）。
        if (::clipboardGuard.isInitialized) {
            clipboardGuard.onResume()
        }
    }

    override fun onRetainNonConfigurationInstance(): Any? {
        // 保留 ClipboardGuard 跨旋转等配置变更：其内部只持 applicationContext
        // 与哈希/nonce（无明文），保留不会泄漏已销毁 Activity 的密码状态；
        // 新实例的密码字段仍为空，须重新生成。
        return if (::clipboardGuard.isInitialized) clipboardGuard else null
    }

    override fun onDestroy() {
        wipePassword()
        if (::passwordView.isInitialized) {
            passwordView.setText("")
        }
        // 真正销毁（isFinishing）时才销毁 Guard（取消未到期任务丢弃记录，
        // 不强行清剪贴板）；配置变更销毁时保留实例，任务在新实例继续。
        if (::clipboardGuard.isInitialized && isFinishing) {
            clipboardGuard.onDestroy()
        }
        super.onDestroy()
    }

    // 故意不重写 onSaveInstanceState 保存密码/参数状态：旋转等配置变更默认重建
    // Activity（Manifest 不声明 configChanges），重建后回空状态“就绪”，须重新
    // 生成，符合“参数变更即失效、密码不落盘”的安全设计。

    // ------------------------------------------------------------------ 主题与尺寸

    // 用 TypedArray.getColor 解析主题色：属性值多为颜色资源引用，
    // 必须由 TypedArray 解析成实际色值；直接读 TypedValue.data 会拿到
    // 资源 ID 当色值，导致文字与背景颜色错乱（真机实测文字不可见）。
    // 此处属性数组为手写 attr 列表而非 R.styleable.*，lint 的 ResourceType
    // 检查是误报，故在函数级抑制该项检查。
    @SuppressLint("ResourceType")
    private fun resolveThemeColors() {
        val attrs = intArrayOf(
            android.R.attr.textColorPrimary,
            android.R.attr.textColorSecondary,
            android.R.attr.windowBackground,
            android.R.attr.colorAccent
        )
        val typedArray = theme.obtainStyledAttributes(attrs)
        try {
            primaryColor = typedArray.getColor(0, Color.BLACK)
            secondaryColor = typedArray.getColor(1, primaryColor)
            backgroundColor = typedArray.getColor(2, Color.WHITE)
            accentColor = typedArray.getColor(3, primaryColor)
        } finally {
            typedArray.recycle()
        }
    }

    private fun dp(value: Int): Int =
        TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            value.toFloat(),
            resources.displayMetrics
        ).toInt()

    private fun setStatus(text: String) {
        if (::statusView.isInitialized) {
            statusView.text = text
        }
    }

    // ------------------------------------------------------------------ 边到边

    @Suppress("DEPRECATION")
    private fun applyEdgeToEdgeInsets() {
        // 状态栏/导航栏颜色与对比度不硬编码，交给系统与主题处理。
        window.decorView.setOnApplyWindowInsetsListener { v, insets ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                // API 30+：使用 WindowInsets.Type.systemBars()。
                val bars = insets.getInsets(WindowInsets.Type.systemBars())
                if (bars != null) {
                    v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                }
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                // API 29：使用已弃用但该版本可用的 systemWindowInsets 字段。
                val sys = insets.systemWindowInsets
                if (sys != null) {
                    v.setPadding(sys.left, sys.top, sys.right, sys.bottom)
                }
            }
            insets
        }
    }

    // ------------------------------------------------------------------ 界面构建

    private fun buildContentView(): ScrollView {
        val scrollView = ScrollView(this)
        scrollView.setBackgroundColor(backgroundColor)
        scrollView.setFillViewport(true)

        val root = LinearLayout(this)
        root.orientation = LinearLayout.VERTICAL
        root.setBackgroundColor(backgroundColor)
        root.setPadding(dp(16), dp(16), dp(16), dp(16))
        scrollView.addView(
            root,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        )

        // 密码长度标签。
        val lengthLabel = makeLabel("密码长度", primaryColor, 16f)
        root.addView(lengthLabel, matchWrapLayoutParams(8))

        // 长度行：滑块（4..128，默认 32）+ 数值编辑框，互相同步。
        val lengthRow = LinearLayout(this)
        lengthRow.orientation = LinearLayout.HORIZONTAL
        lengthRow.gravity = Gravity.CENTER_VERTICAL

        lengthSeekBar = SeekBar(this)
        // 用 progress 偏移实现最小值 4，避免调用 API 26 才有的 SeekBar.setMin。
        lengthSeekBar.max = MAX_LENGTH - MIN_LENGTH
        lengthSeekBar.progress = DEFAULT_LENGTH - MIN_LENGTH
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.LOLLIPOP) {
            val tint = ColorStateList.valueOf(accentColor)
            lengthSeekBar.progressTintList = tint
            lengthSeekBar.thumbTintList = tint
        }
        val seekParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        seekParams.rightMargin = dp(12)
        lengthRow.addView(lengthSeekBar, seekParams)

        lengthEdit = EditText(this)
        lengthEdit.setText(currentLength.toString())
        lengthEdit.setTextColor(primaryColor)
        lengthEdit.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
        lengthEdit.inputType = InputType.TYPE_CLASS_NUMBER
        lengthEdit.imeOptions = EditorInfo.IME_ACTION_DONE
        lengthEdit.setSingleLine(true)
        disableAutofill(lengthEdit)
        lengthRow.addView(
            lengthEdit,
            LinearLayout.LayoutParams(dp(64), ViewGroup.LayoutParams.WRAP_CONTENT)
        )
        root.addView(lengthRow, matchWrapLayoutParams(12))

        // 字符类型复选框（默认全勾）+ 两项约束复选框。
        upperCheckBox = makeCheckBox("大写字母", true)
        root.addView(upperCheckBox, matchWrapLayoutParams(4))
        lowerCheckBox = makeCheckBox("小写字母", true)
        root.addView(lowerCheckBox, matchWrapLayoutParams(4))
        digitsCheckBox = makeCheckBox("数字", true)
        root.addView(digitsCheckBox, matchWrapLayoutParams(4))
        symbolsCheckBox = makeCheckBox("特殊符号", true)
        root.addView(symbolsCheckBox, matchWrapLayoutParams(4))
        excludeAmbiguousCheckBox = makeCheckBox("排除易混淆字符 0O1lIo", false)
        root.addView(excludeAmbiguousCheckBox, matchWrapLayoutParams(4))
        requireEachCheckBox = makeCheckBox("保证每种类型至少出现一个", true)
        root.addView(requireEachCheckBox, matchWrapLayoutParams(12))

        // 密码显示区：大号等宽、不可编辑、不可选取、禁用自动填充。
        val passwordLabel = makeLabel("密码", primaryColor, 16f)
        root.addView(passwordLabel, matchWrapLayoutParams(8))

        passwordView = TextView(this)
        passwordView.setText("")
        passwordView.setTextColor(primaryColor)
        passwordView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
        passwordView.typeface = Typeface.MONOSPACE
        passwordView.setTextIsSelectable(false)
        passwordView.gravity = Gravity.START or Gravity.CENTER_VERTICAL
        passwordView.setPadding(dp(12), dp(12), dp(12), dp(12))
        passwordView.setMinimumHeight(dp(56))
        val passwordBackground = GradientDrawable()
        passwordBackground.setCornerRadius(dp(8).toFloat())
        passwordBackground.setStroke(dp(1), primaryColor)
        passwordBackground.setColor(backgroundColor)
        passwordView.background = passwordBackground
        disableAutofill(passwordView)
        root.addView(passwordView, matchWrapLayoutParams(8))

        // 显示/隐藏（默认隐藏；生成后强制隐藏；取消勾选立即换回圆点）。
        showCheckBox = makeCheckBox("显示密码", false)
        root.addView(showCheckBox, matchWrapLayoutParams(12))

        // 生成（兼重新生成）与复制（无有效密码时禁用）。
        generateButton = makeButton("生成密码")
        root.addView(generateButton, matchWrapLayoutParams(8))
        copyButton = makeButton("复制密码")
        copyButton.isEnabled = false
        root.addView(copyButton, matchWrapLayoutParams(12))

        // 剪贴板清除时间（默认 30 秒）。
        val timeoutLabel = makeLabel("剪贴板清除时间", primaryColor, 16f)
        root.addView(timeoutLabel, matchWrapLayoutParams(8))

        timeoutSpinner = Spinner(this)
        val timeoutAdapter = ArrayAdapter<String>(
            this,
            android.R.layout.simple_spinner_item,
            arrayOf("15 秒", "30 秒", "60 秒")
        )
        timeoutAdapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item)
        timeoutSpinner.adapter = timeoutAdapter
        timeoutSpinner.setSelection(DEFAULT_TIMEOUT_INDEX)
        root.addView(timeoutSpinner, matchWrapLayoutParams(12))

        // 熵标签与状态文本（次级颜色，字号用 sp 以响应系统字体缩放）。
        entropyView = makeLabel("", secondaryColor, 16f)
        root.addView(entropyView, matchWrapLayoutParams(4))
        statusView = makeLabel("", secondaryColor, 14f)
        root.addView(statusView, matchWrapLayoutParams(0))

        attachListeners()
        return scrollView
    }

    private fun makeLabel(text: String, color: Int, textSizeSp: Float): TextView {
        val view = TextView(this)
        view.text = text
        view.setTextColor(color)
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, textSizeSp)
        return view
    }

    private fun makeCheckBox(text: String, checked: Boolean): CheckBox {
        val view = CheckBox(this)
        view.text = text
        view.isChecked = checked
        view.setTextColor(primaryColor)
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            view.buttonTintList = ColorStateList.valueOf(accentColor)
        }
        return view
    }

    private fun makeButton(text: String): Button {
        val view = Button(this)
        view.text = text
        view.setTextColor(primaryColor)
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
        return view
    }

    private fun matchWrapLayoutParams(bottomMarginDp: Int): LinearLayout.LayoutParams {
        val params = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT
        )
        params.bottomMargin = dp(bottomMarginDp)
        return params
    }

    private fun disableAutofill(view: View) {
        // setImportantForAutofill / setAutofillHints 自 API 26 提供，低版本跳过。
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO)
            view.setAutofillHints(null)
        }
    }

    // ------------------------------------------------------------------ 事件接线

    private fun attachListeners() {
        lengthSeekBar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(seekBar: SeekBar, progress: Int, fromUser: Boolean) {
                if (updating || !fromUser) {
                    return
                }
                val tentative = progress + MIN_LENGTH
                // 拖动期间实时同步编辑框文本（守卫防回环）。
                setLengthEditText(tentative)
                if (sliderTracking) {
                    // 触摸拖动中：仅在松手（终值）提交并失效旧密码。
                    return
                }
                // 键盘/无障碍步进不产生 tracking 回调，变化即终值，立即提交。
                if (tentative != currentLength) {
                    currentLength = tentative
                    invalidatePasswordAfterParamChange()
                }
            }

            override fun onStartTrackingTouch(seekBar: SeekBar) {
                sliderTracking = true
            }

            override fun onStopTrackingTouch(seekBar: SeekBar) {
                sliderTracking = false
                if (updating) {
                    return
                }
                val tentative = seekBar.progress + MIN_LENGTH
                setLengthEditText(tentative)
                if (tentative != currentLength) {
                    currentLength = tentative
                    invalidatePasswordAfterParamChange()
                }
            }
        })

        lengthEdit.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {
            }

            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {
                if (updating) {
                    return
                }
                val text = s?.toString()?.trim().orEmpty()
                if (text.isEmpty()) {
                    // 空文本不刷状态；失焦时恢复为已提交长度的文本。
                    return
                }
                val parsed = text.toIntOrNull()
                if (parsed == null || parsed < MIN_LENGTH || parsed > MAX_LENGTH) {
                    // 非法/越界：保持旧长度与滑块位置，仅提示。
                    setStatus("长度无效，已保持原设置")
                    return
                }
                if (parsed == currentLength) {
                    return
                }
                currentLength = parsed
                updating = true
                try {
                    lengthSeekBar.progress = parsed - MIN_LENGTH
                } finally {
                    updating = false
                }
                invalidatePasswordAfterParamChange()
            }

            override fun afterTextChanged(s: Editable?) {
            }
        })

        lengthEdit.setOnEditorActionListener { v, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_DONE) {
                v.clearFocus()
                true
            } else {
                false
            }
        }
        lengthEdit.setOnFocusChangeListener { _, hasFocus ->
            if (!hasFocus) {
                restoreLengthEditText()
            }
        }

        val paramListener = CompoundButton.OnCheckedChangeListener { _, _ ->
            if (!updating) {
                invalidatePasswordAfterParamChange()
            }
        }
        upperCheckBox.setOnCheckedChangeListener(paramListener)
        lowerCheckBox.setOnCheckedChangeListener(paramListener)
        digitsCheckBox.setOnCheckedChangeListener(paramListener)
        symbolsCheckBox.setOnCheckedChangeListener(paramListener)
        excludeAmbiguousCheckBox.setOnCheckedChangeListener(paramListener)
        requireEachCheckBox.setOnCheckedChangeListener(paramListener)

        showCheckBox.setOnCheckedChangeListener { _, isChecked ->
            if (!updating) {
                showPassword = isChecked
                refreshPasswordDisplay()
            }
        }

        generateButton.setOnClickListener { onGenerateClicked() }
        copyButton.setOnClickListener { onCopyClicked() }

        timeoutSpinner.setOnItemSelectedListener(object : AdapterView.OnItemSelectedListener {
            override fun onItemSelected(
                parent: AdapterView<*>?,
                view: View?,
                position: Int,
                id: Long
            ) {
                if (position < 0 || position >= TIMEOUT_SECS.size) {
                    return
                }
                val secs = TIMEOUT_SECS[position]
                if (secs == timeoutSecs) {
                    // 同时吞掉监听挂载时的初始选中回调（默认 30 秒，无需通知）。
                    return
                }
                timeoutSecs = secs
                // 仅更新本地变量并通知 C；已在途任务的剩余时间由 C 按复制时刻重算。
                if (::clipboardGuard.isInitialized) {
                    clipboardGuard.setTimeoutSecs(secs)
                }
            }

            override fun onNothingSelected(parent: AdapterView<*>?) {
            }
        })
    }

    private fun setLengthEditText(value: Int) {
        val desired = value.toString()
        if (lengthEdit.text.toString() == desired) {
            return
        }
        updating = true
        try {
            lengthEdit.setText(desired)
        } finally {
            updating = false
        }
    }

    private fun restoreLengthEditText() {
        // 失焦时把编辑框纠正为已提交长度文本（非法/越界中间态在此收敛）。
        setLengthEditText(currentLength)
    }

    private fun setShowChecked(checked: Boolean) {
        showPassword = checked
        if (!::showCheckBox.isInitialized) {
            return
        }
        updating = true
        try {
            showCheckBox.isChecked = checked
        } finally {
            updating = false
        }
    }

    // ------------------------------------------------------------------ 核心动作

    private fun onGenerateClicked() {
        val bytes: ByteArray? = try {
            PassGenNative.generate(
                currentLength,
                upperCheckBox.isChecked,
                lowerCheckBox.isChecked,
                digitsCheckBox.isChecked,
                symbolsCheckBox.isChecked,
                excludeAmbiguousCheckBox.isChecked,
                requireEachCheckBox.isChecked
            )
        } catch (e: Exception) {
            null
        } catch (e: LinkageError) {
            // 原生库未加载等 LinkageError 同样按生成失败处理；不输出异常细节。
            null
        } catch (e: OutOfMemoryError) {
            // JNI 分配失败（若 pending 异常未被原生侧清除）同样按生成失败处理。
            null
        }
        if (bytes == null || bytes.isEmpty()) {
            // 生成失败不保留旧密码，避免误认为本次生成结果。
            wipePassword()
            setShowChecked(false)
            refreshPasswordDisplay()
            setStatus("生成失败，请重试")
            return
        }
        // 密码为纯 ASCII 字节，直接逐字节转 CharArray，避免不可清零的中间
        // String；字节数组在 finally 中必清零（R1-L1/R2-04）。
        val chars: CharArray = try {
            CharArray(bytes.size) { index -> bytes[index].toInt().toChar() }
        } finally {
            Arrays.fill(bytes, 0.toByte())
        }
        wipePassword()
        passwordChars = chars
        // 每次生成后强制隐藏。
        setShowChecked(false)
        refreshPasswordDisplay()
        if (refreshEntropy()) {
            setStatus("已生成")
        }
    }

    private fun onCopyClicked() {
        val current = passwordChars
        if (current == null) {
            if (::copyButton.isInitialized) {
                copyButton.isEnabled = false
            }
            return
        }
        // 给 C 的必须是副本：即使 C 清零其入参，也不会误伤主密码数组。
        val copyForGuard = current.copyOf()
        try {
            clipboardGuard.copySensitive(copyForGuard, timeoutSecs) { message ->
                // 状态文案由 C 回调（已复制/清除结果等），此处只负责显示。
                setStatus(message)
            }
        } catch (e: Exception) {
            setStatus("复制失败")
        } catch (e: LinkageError) {
            setStatus("复制失败")
        } finally {
            Arrays.fill(copyForGuard, '\u0000')
        }
    }

    /**
     * 参数实际变更后调用：旧密码立即失效、显示区回空、复制禁用、熵按新参数重算。
     * 熵计算失败时由 [refreshEntropy] 自行设置状态文案（不覆盖为“参数已变更”）。
     */
    private fun invalidatePasswordAfterParamChange() {
        wipePassword()
        setShowChecked(false)
        refreshPasswordDisplay()
        if (refreshEntropy()) {
            setStatus("参数已变更，请重新生成")
        }
    }

    private fun wipePassword() {
        val old = passwordChars
        if (old != null) {
            Arrays.fill(old, '\u0000')
        }
        passwordChars = null
    }

    private fun refreshPasswordDisplay() {
        val current = passwordChars
        if (current == null) {
            passwordView.setText("")
            copyButton.isEnabled = false
            return
        }
        if (showPassword) {
            // 先转 String 再交给 TextView：TextView 可能保留传入的 char[] 引用，
            // 直接喂数组并随后清零会把已显示文本毁成 NUL（CI 仪器测试实测）。
            // String 副本由 TextView 内部持有（不可清零的披露见类头注释），
            // 临时 CharArray 副本在 finally 中清零。
            val shownCopy = current.copyOf()
            try {
                passwordView.setText(String(shownCopy))
            } finally {
                Arrays.fill(shownCopy, '\u0000')
            }
        } else {
            passwordView.setText(HIDDEN_DOTS)
        }
        copyButton.isEnabled = true
    }

    /**
     * 按当前控件参数重算熵标签；成功返回 true。失败（NaN/Inf/负数/原生异常）
     * 显示“熵：不可用”并设置状态文案，返回 false。
     */
    private fun refreshEntropy(): Boolean {
        val bits: Double = try {
            PassGenNative.entropyBits(
                currentLength,
                upperCheckBox.isChecked,
                lowerCheckBox.isChecked,
                digitsCheckBox.isChecked,
                symbolsCheckBox.isChecked,
                excludeAmbiguousCheckBox.isChecked,
                requireEachCheckBox.isChecked
            )
        } catch (e: Exception) {
            Double.NaN
        } catch (e: LinkageError) {
            Double.NaN
        }
        if (bits.isNaN() || bits.isInfinite() || bits < 0.0) {
            entropyView.text = "熵：不可用"
            setStatus("熵计算失败，请调整参数后重试")
            return false
        }
        entropyView.text =
            "熵：%.1f bit（%s）".format(Locale.ROOT, bits, strengthLabel(bits))
        return true
    }

    private fun strengthLabel(bits: Double): String = when {
        bits < 28.0 -> "很弱"
        bits < 36.0 -> "弱"
        bits < 60.0 -> "中等"
        bits < 128.0 -> "强"
        else -> "很强"
    }
}
