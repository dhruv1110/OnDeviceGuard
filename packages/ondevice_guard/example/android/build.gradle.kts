allprojects {
    repositories {
        System.getenv("ONDEVICE_GUARD_MAVEN_REPOSITORY")?.let { maven { url = uri(it) } }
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
