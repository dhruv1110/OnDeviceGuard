plugins {
    id("com.android.application")
}

val sdkVersion: String = run {
    val guardBuild = rootProject.file("../../native/android/guard/build.gradle.kts")
    val match = Regex("""(?m)^version\s*=\s*"([^"]+)"$""").find(guardBuild.readText())
    requireNotNull(match) { "Could not read SDK version from ${guardBuild.path}" }.groupValues[1]
}

android {
    namespace = "io.github.dhruv1110.ondeviceguardtest"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.github.dhruv1110.ondeviceguardtest"
        minSdk = 24
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }
}

dependencies {
    implementation("io.github.dhruv1110:ondevice-guard:$sdkVersion")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
}
