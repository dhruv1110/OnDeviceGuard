plugins { id("com.android.library"); id("maven-publish") }
group = "io.github.dhruv1110"
version = "0.1.0-beta.1"
android {
    namespace = "io.github.dhruv1110.ondeviceguard"
    compileSdk = 36
    defaultConfig { minSdk = 24; consumerProguardFiles("consumer-rules.pro"); ndk { abiFilters += listOf("arm64-v8a", "x86_64") } }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    publishing { singleVariant("release") { withSourcesJar() } }
}
dependencies {
    api("net.java.dev.jna:jna:5.19.1@aar")
    api("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
}
publishing {
    publications {
        register<MavenPublication>("release") {
            artifactId = "ondevice-guard"
            afterEvaluate { from(components["release"]) }
            pom {
                name = "OnDeviceGuard"; description = "Local text PII and credential checks using the shared Rust engine."
                licenses { license { name = "MIT OR Apache-2.0"; url = "https://opensource.org/license/mit" } }
                developers { developer { id = "dhruv1110"; name = "dhruv1110" } }
            }
        }
    }
    repositories { maven { name = "staging"; url = uri(rootProject.layout.buildDirectory.dir("maven")) } }
}
