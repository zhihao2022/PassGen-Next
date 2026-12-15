package com.zhihao2022.passgennext

/**
 * PassGen-Next Android 原生核心的 JNI 入口（子智能体 A 负责实现）。
 *
 * 库名固定为 `passgen_android`（对应原生构建产出的 `libpassgen_android.so`，由 A/G
 * 集成进 APK）。本对象仅声明 extern 接口，不包含生成逻辑。
 *
 * 契约（与统一接口一致，不得改名/改签名）：
 * - [generate] 成功返回密码的 UTF-8 字节数组；参数不合法、约束不可满足或随机源
 *   失败时返回 null（不抛异常、不返回空数组冒充成功）。调用方须立即把字节数组
 *   转为 CharArray 保存，并清零该字节数组（见 MainActivity）。
 * - [entropyBits] 返回当前参数组合的熵（bit）；参数不合法时返回 NaN，调用方按
 *   “熵：不可用”处理，不得把 NaN 当作强熵展示。
 */
object PassGenNative {
    init {
        System.loadLibrary("passgen_android")
    }

    @JvmStatic
    external fun generate(
        length: Int,
        includeUpper: Boolean,
        includeLower: Boolean,
        includeDigits: Boolean,
        includeSymbols: Boolean,
        excludeAmbiguous: Boolean,
        requireEach: Boolean
    ): ByteArray?

    @JvmStatic
    external fun entropyBits(
        length: Int,
        includeUpper: Boolean,
        includeLower: Boolean,
        includeDigits: Boolean,
        includeSymbols: Boolean,
        excludeAmbiguous: Boolean,
        requireEach: Boolean
    ): Double
}
