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
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        val localMaven = System.getenv("ONDEVICE_GUARD_MAVEN_REPOSITORY")
            ?.let { file(it) }
            ?: file("../../native/android/build/maven")
        if (localMaven.exists()) {
            maven { url = uri(localMaven) }
        }
        google()
        maven {
            url = uri("https://maven-central.storage-download.googleapis.com/maven2/")
            content { excludeGroup("io.github.dhruv1110") }
        }
        mavenCentral()
    }
}

rootProject.name = "OnDeviceGuardAndroidTestApp"
include(":app")
