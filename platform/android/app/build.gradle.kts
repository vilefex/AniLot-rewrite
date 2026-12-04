plugins {
    id("com.android.application")
}

android {
    namespace = "org.aateam.anilot"
    compileSdk = 34

    defaultConfig {
        applicationId = "org.aateam.anilot"
        minSdk = 26 // требование gpui-mobile (Vulkan / GL ES 3.0)
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += listOf("arm64-v8a") }
        // имя .so без lib и .so — см. AndroidManifest.xml
        manifestPlaceholders["nativeLibraryName"] = "anilot_mobile"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    // .so кладёт cargo-ndk: scripts/build-android.sh → app/src/main/jniLibs
    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")
}

dependencies {
    // FileProvider: открытие скачанных серий во внешних плеерах через content://
    implementation("androidx.core:core:1.13.1")
}
