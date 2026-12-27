plugins {
    id("com.android.application") version "9.2.1"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10"
}

android {
    namespace = "com.anora.music"
    compileSdk = 36
    defaultConfig {
        applicationId = "com.anora.music"
        minSdk = 26
        targetSdk = 36
        versionCode = 2
        versionName = "1.10.0"
    }
    buildFeatures { compose = true }
    // The desktop app's icons and fonts, without copies.
    sourceSets["main"].assets.directories += listOf("../../crates/ui/icons/web", "../../crates/ui/fonts")
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            // shortcut: this PC's test key signs it, and an update must have the same key; its own key before a public release
            signingConfig = signingConfigs["debug"]
        }
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.03.00"))
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.12.4")
    testImplementation("junit:junit:4.13.2")
}
