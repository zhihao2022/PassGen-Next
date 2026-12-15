import java.io.File

// PassGen-Next Android 应用模块
// 版本组合锁定：AGP 8.7.3 / Kotlin 2.0.21（gradle/libs.versions.toml）
// compileSdk/targetSdk=35、minSdk=29

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
}

// ---------------------------------------------------------------------------
// 发布签名：仅当环境变量 ANDROID_KEYSTORE_BASE64 存在（非空）时才配置 release
// keystore 文件由 CI 步骤（.github/workflows/*）从 base64 解到 $RUNNER_TEMP，
// 路径由 ANDROID_KEYSTORE_PATH 指向；本机/普通 CI 无此 secret 时 release 为
// 未签名构建（仅供 CI 测试，不得作为正式发布产物）。正式发布工作流必须在
// 构建前显式检查 secrets 缺失直接失败（见 G 的 release.yml）。
// ---------------------------------------------------------------------------
val releaseKeystoreBase64 = System.getenv("ANDROID_KEYSTORE_BASE64")
val hasReleaseSigning = !releaseKeystoreBase64.isNullOrBlank()
val releaseKeystorePath: String? = if (hasReleaseSigning) {
    System.getenv("ANDROID_KEYSTORE_PATH")
        ?: System.getenv("RUNNER_TEMP")?.let { "$it/passgen-release.keystore" }
        ?: error(
            "ANDROID_KEYSTORE_BASE64 已设置，但既无 ANDROID_KEYSTORE_PATH 也无 RUNNER_TEMP，" +
                "无法定位 keystore 文件；请由 CI 在构建前完成解码步骤。"
        )
} else {
    null
}

android {
    namespace = "com.zhihao2022.passgennext"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.zhihao2022.passgennext"
        minSdk = 29
        targetSdk = 35
        versionCode = 3
        versionName = "0.2.1"

        // 标准 AndroidX Test Runner（自定义 Instrumentation 子类已在 API35 模拟器
        // 实测卡在绑定阶段零输出挂起，改用此标准 Runner + JUnit4，见
        // PassGenInstrumentationTest）
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        // 注意：ndk.abiFilters 不在此写死。ABI 由下方 splits 控制，
        // CI 以 cargo-ndk 预构建 .so 到 src/main/jniLibs/<abi>/ 后打包：
        // 正式发布取 arm64-v8a 产物，CI 模拟器测试取 x86_64 产物。
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = File(checkNotNull(releaseKeystorePath))
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            } else {
                // 无发布签名 secret 时保持未签名（仅 CI 测试构建），不回退到 debug key。
                signingConfig = null
            }
        }
    }

    // ABI splits：产物按 ABI 分开（arm64-v8a / x86_64），无 universal APK。
    // AGP 命名：app-arm64-v8a-release[-unsigned].apk / app-x86_64-release[-unsigned].apk
    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "x86_64")
            isUniversalApk = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            // 新式打包：.so 在 APK 内未压缩且对齐（配合 16KB 页支持），不使用旧式 legacy packaging。
            useLegacyPackaging = false
        }
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }

    lint {
        abortOnError = true
        warningsAsErrors = false
        // 不使用 lint baseline（门禁按 CI 结果调整）。
    }

    // kotlinOptions 位于 android{} 内（BaseAppModuleExtension 扩展函数）
    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    // JVM 单测用 JUnit4；仪器测试用标准 AndroidX Test Runner + JUnit4
    // （ext-junit 提供 AndroidJUnit4，test-core 提供 ActivityScenario，
    // runner 提供 AndroidJUnitRunner 本体并锁定 1.6.1）。
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.runner)
}
