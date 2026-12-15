import groovy.json.JsonOutput
import org.gradle.api.artifacts.component.ModuleComponentIdentifier
import java.security.MessageDigest

plugins { id("com.android.library"); id("maven-publish"); id("signing") }
group = "io.github.dhruv1110"
version = "0.1.0-beta.3"
android {
    sourceSets.getByName("main").kotlin.directories.add("../shared/src/main/kotlin")
    namespace = "io.github.dhruv1110.ondeviceguard"
    compileSdk = 36
    defaultConfig { minSdk = 24; consumerProguardFiles("consumer-rules.pro"); ndk { abiFilters += listOf("arm64-v8a", "x86_64") } }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    publishing { singleVariant("release") { withSourcesJar() } }
}
tasks.register("exportRuntimeInventory") {
    val destination = rootProject.layout.buildDirectory.file("reports/guard-runtime.json")
    outputs.file(destination)
    outputs.upToDateWhen { false }
    // Resolving is deliberate here, never at configuration time.
    doLast {
        val configuration = configurations.getByName("releaseRuntimeClasspath")
        val components = configuration.incoming.resolutionResult.allComponents.mapNotNull { component ->
            val id = component.id as? ModuleComponentIdentifier ?: return@mapNotNull null
            mapOf("group" to id.group, "name" to id.module, "version" to id.version)
        }.sortedBy { "${it["group"]}:${it["name"]}" }
        val artifacts = configuration.resolvedConfiguration.resolvedArtifacts.map { artifact ->
            val id = artifact.moduleVersion.id
            val digest = MessageDigest.getInstance("SHA-256").digest(artifact.file.readBytes()).joinToString("") { "%02x".format(it) }
            mapOf("group" to id.group, "name" to id.name, "version" to id.version, "fileName" to artifact.file.name, "sha256" to digest)
        }.sortedBy { "${it["group"]}:${it["name"]}:${it["version"]}:${it["fileName"]}:${it["sha256"]}" }
        val file = destination.get().asFile
        file.parentFile.mkdirs()
        val inputFiles=listOf(rootProject.file("build.gradle.kts"),rootProject.file("settings.gradle.kts"),rootProject.file("gradle.properties"),project.buildFile)
        val inputHashes=inputFiles.filter { it.exists() }.associate { input ->
            input.relativeTo(rootProject.file("../..")).invariantSeparatorsPath to MessageDigest.getInstance("SHA-256").digest(input.readBytes()).joinToString("") { "%02x".format(it) }
        }
        file.writeText(JsonOutput.prettyPrint(JsonOutput.toJson(mapOf("components" to components, "artifacts" to artifacts,"producerInputHashes" to inputHashes))))
    }
}
dependencies {
    // JNA must remain `api` because UniFFI 0.33.0 emits public `RustBuffer : Structure()` supertypes.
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
                url = "https://github.com/dhruv1110/OnDeviceGuard"
                scm { url = "https://github.com/dhruv1110/OnDeviceGuard"; connection = "scm:git:https://github.com/dhruv1110/OnDeviceGuard.git"; developerConnection = "scm:git:ssh://git@github.com/dhruv1110/OnDeviceGuard.git" }
                licenses {
                    license { name = "MIT"; url = "https://opensource.org/license/mit"; distribution = "repo" }
                    license { name = "Apache-2.0 (alternative)"; url = "https://www.apache.org/licenses/LICENSE-2.0.txt"; distribution = "repo" }
                }
                developers { developer { id = "dhruv1110"; name = "dhruv1110" } }
            }
        }
    }
    repositories { maven { name = "staging"; url = uri(rootProject.layout.buildDirectory.dir("maven")) } }
}


val generateApiDocs by tasks.registering(Exec::class) {
    commandLine("python3", rootProject.file("../../tools/kotlin_docs.py"), layout.buildDirectory.dir("docs/api").get().asFile)
    inputs.file(rootProject.file("../../generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt"))
    inputs.file(rootProject.file("../../docs/COVERAGE.md"))
    outputs.dir(layout.buildDirectory.dir("docs/api"))
}
val javadocJar by tasks.registering(Jar::class) {
    dependsOn(generateApiDocs); archiveClassifier.set("javadoc"); from(layout.buildDirectory.dir("docs/api"))
}
val thirdPartyArchive by tasks.registering(Zip::class) {
    archiveClassifier.set("third-party"); from(rootProject.file("../../artifacts/compliance"))
    doFirst { require(rootProject.file("../../artifacts/compliance/inventory.json").exists()) { "Run tools/third_party.py before staging release artifacts" } }
}
publishing.publications.named<MavenPublication>("release") {
    artifact(javadocJar); artifact(thirdPartyArchive)
}
signing {
    val key=providers.environmentVariable("ONDEVICE_GUARD_SIGNING_KEY").orNull
    val password=providers.environmentVariable("ONDEVICE_GUARD_SIGNING_PASSWORD").orNull
    isRequired=key!=null
    if(key!=null) { useInMemoryPgpKeys(key,password); sign(publishing.publications["release"]) }
}
abstract class PrepareNoticeAssets : DefaultTask() {
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val noticeFile: RegularFileProperty
    @get:OutputDirectory abstract val outputDirectory: DirectoryProperty
    @TaskAction fun prepare() {
        val destination=outputDirectory.file("ondevice_guard/THIRD_PARTY_NOTICES.txt").get().asFile
        destination.parentFile.mkdirs();noticeFile.get().asFile.copyTo(destination,overwrite=true)
    }
}
val prepareNoticeAssets by tasks.registering(PrepareNoticeAssets::class) {
    noticeFile.set(rootProject.layout.projectDirectory.file("../../artifacts/compliance/THIRD_PARTY_NOTICES.txt"))
    outputDirectory.set(layout.buildDirectory.dir("generated/noticeAssets"))
}
androidComponents.onVariants { variant ->
    variant.sources.assets?.addGeneratedSourceDirectory(prepareNoticeAssets, PrepareNoticeAssets::outputDirectory)
}
