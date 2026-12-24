allprojects {
    repositories {
        val localMaven = System.getenv("ONDEVICE_GUARD_MAVEN_REPOSITORY")
            ?.let { file(it) }
            ?: rootProject.file("../../../native/android/build/maven")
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

val newBuildDir: Directory =
    rootProject.layout.buildDirectory
        .dir("../../build")
        .get()
rootProject.layout.buildDirectory.value(newBuildDir)

subprojects {
    val newSubprojectBuildDir: Directory = newBuildDir.dir(project.name)
    project.layout.buildDirectory.value(newSubprojectBuildDir)
}
subprojects {
    project.evaluationDependsOn(":app")
}

tasks.register<Delete>("clean") {
    delete(rootProject.layout.buildDirectory)
}
