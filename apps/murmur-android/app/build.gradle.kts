import java.util.zip.ZipFile

plugins {
    id("com.android.application")
}

// ---- Product version (D26, docs/versioning.md) ----
// The repo's VERSION file is the only source; versionName/versionCode are derived here and
// tools/check-version.sh fails on a literal. The formula is duplicated in
// dev.murmur.data.AppVersion (app code cannot be called from here); AppVersionTest pins the two.
val murmurVersionFile: File = rootProject.file("../../VERSION")
val murmurVersion: String = providers.fileContents(rootProject.layout.projectDirectory.file("../../VERSION")).asText.get().trim()
fun murmurVersionCode(v: String): Int {
    val m = Regex("""(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)""").matchEntire(v)
        ?: throw GradleException("VERSION '$v' is not MAJOR.MINOR.PATCH (docs/versioning.md)")
    val (major, minor, patch) = m.groupValues.drop(1).map { it.toInt() }
    if (major > 209_999 || minor > 99 || patch > 99) throw GradleException("VERSION '$v' does not fit a versionCode")
    return major * 10_000 + minor * 100 + patch
}
// Build metadata: the commit and whether the tree had uncommitted changes (tracked files only).
// MURMUR_GIT_SHA / MURMUR_GIT_DIRTY override (a build from a tarball without .git shows "unknown").
fun murmurGit(vararg args: String): String? = runCatching {
    providers.exec {
        commandLine("git", *args)
        workingDir = rootDir
        isIgnoreExitValue = true
    }.standardOutput.asText.get().trim()
}.getOrNull()?.takeIf { it.isNotEmpty() }
val murmurGitSha: String = System.getenv("MURMUR_GIT_SHA") ?: murmurGit("rev-parse", "--short=7", "HEAD") ?: ""
val murmurGitDirty: Boolean = System.getenv("MURMUR_GIT_DIRTY")?.let { it == "1" || it == "true" }
    ?: (murmurGit("status", "--porcelain", "--untracked-files=no") != null)
val murmurBuild: String = when {
    murmurGitSha.isEmpty() -> "unknown"
    murmurGitDirty -> "$murmurGitSha-dirty"
    else -> murmurGitSha
}

android {
    namespace = "dev.murmur"
    compileSdk = 36
    // Same NDK as tools/build-native.sh, so AGP can strip the prebuilt jniLibs.
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "dev.murmur"
        minSdk = 33
        targetSdk = 35
        versionCode = murmurVersionCode(murmurVersion)
        versionName = murmurVersion
        buildConfigField("String", "GIT_SHA", "\"$murmurGitSha\"")
        buildConfigField("boolean", "GIT_DIRTY", "$murmurGitDirty")
        buildConfigField("String", "BUILD", "\"$murmurBuild\"")
        ndk { abiFilters += listOf("arm64-v8a") }
    }

    // One build (D123): on-device ASR + the user's own murmur-server + opt-in cloud STT. The
    // `local` and `remote` product flavours (D17) were retired; applicationId is unchanged, so the APK
    // updates an install of any old flavour in place. jniLibs live in src/main/jniLibs
    // (tools/build-native.sh).
    buildFeatures { buildConfig = true }
    sourceSets {
        // RouterJsonTest parses the router's own fixtures (no copies).
        getByName("test").resources.directories.add("../../../crates/murmur-router/fixtures")
        // AppVersionTest: the version-rule vectors tools/versioning/test_versioning.py also checks.
        getByName("test").resources.directories.add("../../../tools/versioning/fixtures")
        // InsightsVectorsTest: murmur-core's Insights vectors (insights/insights_vectors.json).
        getByName("test").resources.directories.add("../../../crates/murmur-core/fixtures")
    }

    // Release signing without secrets in git: the keystore and its passwords come from Gradle
    // properties or environment variables (e.g. ~/.gradle/gradle.properties, or CI secrets):
    //   murmur.release.storeFile / MURMUR_RELEASE_STORE_FILE, murmur.release.storePassword / MURMUR_RELEASE_STORE_PASSWORD,
    //   murmur.release.keyAlias / MURMUR_RELEASE_KEY_ALIAS, murmur.release.keyPassword / MURMUR_RELEASE_KEY_PASSWORD.
    // Without them `assembleRelease` still builds, unsigned (INSTALL.md "Release build").
    fun releaseProp(name: String, env: String): String? =
        providers.gradleProperty("murmur.release.$name").orNull ?: System.getenv(env)
    val releaseStore = releaseProp("storeFile", "MURMUR_RELEASE_STORE_FILE")?.let { file(it) }?.takeIf { it.isFile }
    if (releaseStore != null) {
        signingConfigs {
            create("release") {
                storeFile = releaseStore
                storePassword = releaseProp("storePassword", "MURMUR_RELEASE_STORE_PASSWORD")
                keyAlias = releaseProp("keyAlias", "MURMUR_RELEASE_KEY_ALIAS")
                keyPassword = releaseProp("keyPassword", "MURMUR_RELEASE_KEY_PASSWORD")
            }
        }
    }

    // D56: CI signs debug builds with the owner's fixed debug key, decoded from a repo secret to a
    // file named by murmur.debug.storeFile / MURMUR_DEBUG_STORE_FILE (standard AGP debug keystore:
    // password "android", alias "androiddebugkey"). Unset or missing file: AGP's default
    // ~/.android/debug.keystore, as before (local builds).
    val debugStore = (providers.gradleProperty("murmur.debug.storeFile").orNull ?: System.getenv("MURMUR_DEBUG_STORE_FILE"))
        ?.let { file(it) }?.takeIf { it.isFile }
    if (debugStore != null) {
        signingConfigs.getByName("debug") {
            storeFile = debugStore
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            if (releaseStore != null) signingConfig = signingConfigs.getByName("release")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    testOptions {
        unitTests.isReturnDefaultValues = true
        // Robolectric gets the real resources (drawables): the bubble's mode wheel is drawn in tests (D154).
        unitTests.isIncludeAndroidResources = true
    }
}

dependencies {
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    // English 1 spike (docs/findings/2026-11-02-pixel-offline-dictation.md, PQ-a): ML Kit GenAI speech
    // (Gemini Nano) for the debug-only probe screen in src/debug. Debug only, so no release APK
    // carries it (its telemetry deps would add network code).
    // alpha1, not alpha2: alpha2 is built with Kotlin 2.4 metadata, which our Kotlin 2.2 cannot read.
    debugImplementation("com.google.mlkit:genai-speech-recognition:1.0.0-alpha1")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.10.2")
    testImplementation("org.json:json:20240303")
    // SecretFieldTest: real View / AccessibilityNodeInfo behaviour (the a11y tree must never hold a secret).
    testImplementation("org.robolectric:robolectric:4.16.1")
}

// tools/jni_stub/run.sh: link-test NativeMurmurCore against a host stub .so.
// tools/host_native/run.sh: load a host build of the real crates/murmur-ffi instead.
val jniStubDir = providers.gradleProperty("murmur.jniStubDir").orNull
val jniLibDir = providers.gradleProperty("murmur.jniLibDir").orNull
tasks.withType<Test>().configureEach {
    testLogging { exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL }
    // Robolectric writes a lot of temp files; in RAM the UI tests don't wait for the disk. Needs room: Docker gives 64 MB.
    if (File("/dev/shm").usableSpace > 1L shl 30) systemProperty("java.io.tmpdir", "/dev/shm")
    // The UI tests hold up to 500 MB, and a test JVM gets 512 MB by default.
    maxHeapSize = "1g"
    // A runner has 4 cores and nothing else to do; a shared machine runs one test JVM.
    maxParallelForks = if (System.getenv("CI") != null) 3 else 1
    systemProperty("murmur.versionFile", murmurVersionFile.absolutePath)
    // ServerCatalogTest: the Android pins equal the shared catalogue's (one set of hashes), the ids and engines murmur-protocol's.
    systemProperty("murmur.catalogue", rootProject.file("../../crates/murmur-core/src/catalogue.rs").absolutePath)
    systemProperty("murmur.protocolLibrary", rootProject.file("../../crates/murmur-protocol/src/library.rs").absolutePath)
    // tools/screens.sh: ScreensTest draws the screens whose name contains this ("" = all) in every look.
    providers.gradleProperty("murmur.screens").orNull?.let { systemProperty("murmur.screens", it) }
    if (jniStubDir != null) {
        systemProperty("java.library.path", jniStubDir)
        systemProperty("murmur.jniStub", "1")
    } else if (jniLibDir != null) {
        systemProperty("java.library.path", jniLibDir)
        systemProperty("murmur.jniReal", "1")
        for (k in listOf("murmur.server", "murmur.model", "murmur.wav", "murmur.threads", "murmur.reportDir", "murmur.llmModel", "murmur.llmLib")) {
            providers.gradleProperty(k).orNull?.let { systemProperty(k, it) }
        }
        testLogging { showStandardStreams = true }
    }
}

// D80: the repo's COPYRIGHT, NOTICE and THIRD-PARTY-LICENSES ship in every APK as
// assets/licenses/{COPYRIGHT,NOTICE,THIRD-PARTY-LICENSES}.txt
// (next to the fonts' OFL texts), copied from the repo root at build time so there is one copy.
abstract class LegalAssets : DefaultTask() {
    @get:InputFiles abstract val sources: ConfigurableFileCollection
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @TaskAction
    fun copy() {
        val dir = outputDir.get().asFile.resolve("licenses")
        dir.deleteRecursively()
        dir.mkdirs()
        for (f in sources.files) {
            if (!f.isFile) throw GradleException("$f not found (D80: every APK carries it)")
            f.copyTo(dir.resolve("${f.name}.txt"), overwrite = true)
        }
    }
}
val legalAssets = tasks.register<LegalAssets>("legalAssets") {
    sources.from(file("../../../COPYRIGHT"), file("../../../NOTICE"), file("../../../THIRD-PARTY-LICENSES"))
    outputDir.set(layout.buildDirectory.dir("generated/legal-assets"))
}

// ---- Privacy / packaging gates (docs/hybrid-architecture.md §1.4) ----
// Each reads the variant's MERGED manifest (so permissions added by any dependency count)
// or its packaged APK. assemble*/test*UnitTest/check depend on them; ManifestPrivacyTest
// re-checks the same facts from the unit-test suite.
val networkPermissions = setOf(
    "android.permission.INTERNET",
    "android.permission.ACCESS_NETWORK_STATE",
    "android.permission.CHANGE_NETWORK_STATE",
    "android.permission.ACCESS_WIFI_STATE",
    "android.permission.CHANGE_WIFI_STATE",
)
// ACCESS_NETWORK_STATE: an app update (D233) and a speech model (D238) ask before they use mobile data.
val allowedNetworkPermissions = setOf("android.permission.INTERNET", "android.permission.ACCESS_NETWORK_STATE")

abstract class VerifyManifestNetwork : DefaultTask() {
    @get:InputFile abstract val manifest: RegularFileProperty
    @get:OutputFile abstract val report: RegularFileProperty
    /** Network permissions the app must declare. */
    @get:Input abstract val required: SetProperty<String>
    @get:Input abstract val forbidden: SetProperty<String>

    @TaskAction
    fun verify() {
        val xml = manifest.get().asFile.readText()
        val declared = Regex("""<uses-permission(?:-sdk-23)?\s[^>]*android:name="([^"]+)"""")
            .findAll(xml).map { it.groupValues[1] }.toSet()
        val bad = declared intersect forbidden.get()
        val missing = required.get() - declared
        report.get().asFile.apply { parentFile.mkdirs() }
            .writeText("declared=${declared.sorted()}\nforbidden=${bad.sorted()}\nmissing=${missing.sorted()}\n")
        if (bad.isNotEmpty()) throw GradleException(
            "Merged manifest declares network permissions $bad that the app must not have (only ${required.get()}).",
        )
        if (missing.isNotEmpty()) throw GradleException("Merged manifest lacks $missing")
        if (Regex("""usesCleartextTraffic="true"""").containsMatchIn(xml)) throw GradleException("usesCleartextTraffic=true in merged manifest")
    }
}

/**
 * Release variants: the debug "WAV as microphone" receiver, the BenchActivity (src/debug) and the
 * EnglishProbeActivity (src/debug) must
 * not be in the merged manifest, so nothing outside the app can make a release build dictate. NoDebugWavReceiverTest
 * re-checks it (and that the class is absent) from the release unit-test suite.
 */
abstract class VerifyNoDebugReceiver : DefaultTask() {
    @get:InputFile abstract val manifest: RegularFileProperty
    @get:OutputFile abstract val report: RegularFileProperty

    @TaskAction
    fun verify() {
        val xml = manifest.get().asFile.readText()
        val found = listOf("WavMicReceiver", "dev.murmur.debug.PLAY_WAV", "BenchActivity", "CallDecodeReceiver", "EnglishProbeActivity").filter { xml.contains(it) }
        report.get().asFile.apply { parentFile.mkdirs() }.writeText("found=$found\n")
        if (found.isNotEmpty()) throw GradleException("Release manifest contains a debug-only component ($found)")
    }
}

/**
 * Copies murmur-core's `data/app-groups.json` (D81) into a generated Java-resource dir, so that
 * file alone ships (PolicyLists reads it); later files under crates/murmur-core/data do not.
 */
abstract class CopyAppGroups : DefaultTask() {
    @get:InputFile abstract val source: RegularFileProperty
    @get:OutputDirectory abstract val outDir: DirectoryProperty

    @TaskAction
    fun copy() {
        val d = outDir.get().asFile
        d.deleteRecursively()
        source.get().asFile.copyTo(File(d.apply { mkdirs() }, "app-groups.json"))
    }
}

/** Fails when a packaged APK lacks `app-groups.json` (PolicyLists would fall back to hiding the bubble everywhere). */
abstract class VerifyApkAppGroups : DefaultTask() {
    @get:InputFiles abstract val apkDir: DirectoryProperty
    @get:OutputFile abstract val report: RegularFileProperty

    @TaskAction
    fun verify() {
        val apks = apkDir.get().asFile.walk().filter { it.isFile && it.name.endsWith(".apk") }.toList()
        if (apks.isEmpty()) throw GradleException("no APK in ${apkDir.get().asFile}")
        val missing = apks.filter { apk -> ZipFile(apk).use { it.getEntry("app-groups.json") == null } }.map { it.name }
        report.get().asFile.apply { parentFile.mkdirs() }
            .writeText(apks.joinToString("\n") { "${it.name}: app-groups.json ${if (it.name in missing) "MISSING" else "ok"}" } + "\n")
        if (missing.isNotEmpty()) throw GradleException("app-groups.json missing from $missing (D81)")
    }
}

androidComponents {
    // AGP 9 creates unit tests only for the tested build type (debug). Release keeps its own
    // suite (src/testRelease) so it can prove the debug-only "WAV as microphone" receiver is absent.
    beforeVariants(selector().withBuildType("release")) { v ->
        (v as? com.android.build.api.variant.HasHostTestsBuilder)
            ?.hostTests?.get(com.android.build.api.variant.HostTestBuilder.UNIT_TEST_TYPE)?.enable = true
    }
    onVariants { variant ->
        variant.sources.assets?.addGeneratedSourceDirectory(legalAssets, LegalAssets::outputDir)
        val cap = variant.name.replaceFirstChar { it.uppercase() }
        val manifestGate = tasks.register<VerifyManifestNetwork>("verify${cap}OnlyInternetPermission") {
            manifest.set(variant.artifacts.get(com.android.build.api.artifact.SingleArtifact.MERGED_MANIFEST))
            report.set(layout.buildDirectory.file("reports/network-permissions/${variant.name}.txt"))
            required.set(allowedNetworkPermissions)
            forbidden.set(networkPermissions - allowedNetworkPermissions)
        }
        // D81: PolicyLists reads app-groups.json, the app groups murmur-core and the Windows app use.
        val appGroups = tasks.register<CopyAppGroups>("copy${cap}AppGroups") {
            source.set(rootProject.layout.projectDirectory.file("../../crates/murmur-core/data/app-groups.json"))
        }
        variant.sources.resources?.addGeneratedSourceDirectory(appGroups, CopyAppGroups::outDir)
        val appGroupsGate = tasks.register<VerifyApkAppGroups>("verify${cap}AppGroups") {
            apkDir.set(variant.artifacts.get(com.android.build.api.artifact.SingleArtifact.APK))
            report.set(layout.buildDirectory.file("reports/app-groups/${variant.name}.txt"))
        }
        tasks.matching { it.name == "assemble$cap" || it.name == "check" }
            .configureEach { dependsOn(appGroupsGate) }
        tasks.matching { it.name == "assemble$cap" || it.name == "test${cap}UnitTest" || it.name == "check" }
            .configureEach { dependsOn(manifestGate) }
        if (variant.buildType == "release") {
            val noDebugReceiver = tasks.register<VerifyNoDebugReceiver>("verify${cap}NoDebugWavReceiver") {
                manifest.set(variant.artifacts.get(com.android.build.api.artifact.SingleArtifact.MERGED_MANIFEST))
                report.set(layout.buildDirectory.file("reports/debug-receiver/${variant.name}.txt"))
            }
            tasks.matching { it.name == "assemble$cap" || it.name == "test${cap}UnitTest" || it.name == "check" }
                .configureEach { dependsOn(noDebugReceiver) }
        }
    }
}
