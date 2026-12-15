pluginManagement {
    repositories {
        google()
        mavenCentral()
        // Kotlin/Android 插件标记（plugin marker）主要发布在 Plugin Portal，
        // 仅 google()+mavenCentral() 无法解析 kotlin android 插件标记时由此补齐。
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "PassGen-Next"
include(":app")
