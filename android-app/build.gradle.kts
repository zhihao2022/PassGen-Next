// PassGen-Next Android 根工程（android-app/）
// 版本全部走 gradle/libs.versions.toml，禁止在此写死版本号。
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.android) apply false
}
