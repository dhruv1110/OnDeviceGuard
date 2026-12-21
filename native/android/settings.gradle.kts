pluginManagement {
    repositories {
        google()
        maven {
            url = uri("https://maven-central.storage-download.googleapis.com/maven2/")
            content { excludeGroup("io.github.dhruv1110") }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        maven {
            url = uri("https://maven-central.storage-download.googleapis.com/maven2/")
            content { excludeGroup("io.github.dhruv1110") }
        }
        mavenCentral()
    }
}
rootProject.name = "OnDeviceGuard"
include(":guard", ":jvm-test")
