plugins { id("org.jetbrains.kotlin.jvm") }
kotlin { jvmToolchain(21) }
sourceSets.main { kotlin.srcDir("../../../generated/io") }
sourceSets.main { kotlin.srcDir("../shared/src/main/kotlin") }
dependencies {
    implementation("net.java.dev.jna:jna:5.19.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.2")
    testImplementation(kotlin("test"))
    testImplementation("org.json:json:20250517")
}
tasks.test {
    systemProperty("jna.library.path", rootProject.file("../../target/debug").absolutePath)
    systemProperty("guard.corpus", rootProject.file("../../fixtures/contract-v1.json").absolutePath)
    maxHeapSize = "256m"
    forkEvery = 1 // ColdStartTest must get a fresh JVM/JNA descriptor cache.
}
