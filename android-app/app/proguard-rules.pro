# PassGen-Next proguard-rules.pro
# 目标：release 混淆后 JNI 入口类名/原生方法名不得被重命名或裁剪，
# 否则 Rust 侧 Java_ 符号（按类全名 mangle）与 RegisterNatives 注册名将对不上。

# JNI 桥接类（Kotlin object 编译形态：类内含 INSTANCE 与 @JvmStatic native 方法时亦生效）
-keep class com.zhihao2022.passgennext.PassGenNative {
    native <methods>;
}
-keep,allowoptimization class com.zhihao2022.passgennext.PassGenNative {
    native <methods>;
}

# 兜底：任意声明了 native 方法的类一律保留类名与 native 方法签名
# （覆盖原生方法最终落在 MainActivity / 伴生对象等其它形态的情况）。
-keepclasseswithmembernames class * {
    native <methods>;
}

# Kotlin object 的单例实例由 JNI_OnLoad 或 Kotlin 侧经 INSTANCE 访问时不得被裁剪/改名。
-keepclassmembers class com.zhihao2022.passgennext.PassGenNative {
    public static final *** INSTANCE;
}
