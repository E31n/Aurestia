import java.util.Properties

plugins {
    id("aurestia.android.library")
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "dev.aurestia.bridge"
    defaultConfig.consumerProguardFiles("consumer-rules.pro")
}

val checkout = rootProject.projectDir.parentFile
val lock = providers.fileContents(rootProject.layout.projectDirectory.file("../Cargo.lock")).asText.get()
val verifierVersion = lock.lineSequence().dropWhile { it != "name = \"rustls-platform-verifier-android\"" }
    .drop(1).first().substringAfter('"').substringBefore('"')

dependencies {
    api(libs.androidx.activity.base)
    api(libs.kotlinx.coroutines.android)
    api(libs.kotlinx.serialization.json)
    implementation("net.java.dev.jna:jna:${libs.versions.jna.get()}@aar")
    implementation("org.rustls:rustls-platform-verifier:$verifierVersion")
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}

val sdk = rootProject.file("local.properties").takeIf { it.exists() }?.let { file ->
    Properties().apply { file.inputStream().use { load(it) } }.getProperty("sdk.dir")
} ?: providers.environmentVariable("ANDROID_HOME").orNull
val ndk = providers.environmentVariable("ANDROID_NDK_HOME").orNull
    ?: sdk?.let { File(it, "ndk/${libs.versions.ndk.get()}").absolutePath }
val rustSources = fileTree(checkout.resolve("crates")) { exclude("**/target/**") }
val windows = System.getProperty("os.name").startsWith("Windows", ignoreCase = true)

fun Exec.cargo(arguments: List<String>) {
    workingDir(checkout)
    inputs.files(checkout.resolve("Cargo.toml"), checkout.resolve("Cargo.lock"), rustSources)
    if (ndk != null) environment("ANDROID_NDK_HOME", ndk)
    if (windows) {
        val args = arguments.joinToString(" ") { "'" + it.replace("'", "''") + "'" }
        commandLine("powershell.exe", "-NoProfile", "-Command",
            "\$ErrorActionPreference='Stop'; & ./tools/enter.ps1; cargo $args; exit \$LASTEXITCODE")
    } else {
        commandLine(listOf("cargo") + arguments)
    }
}

listOf("debug", "release").forEach { variant ->
    val suffix = variant.replaceFirstChar { it.uppercaseChar() }
    val nativeDir = layout.buildDirectory.dir("rust/$variant/jniLibs")
    val bindings = layout.buildDirectory.dir("rust/$variant/kotlin")
    val minSdk = libs.versions.minSdk.get()
    val buildRust = tasks.register<Exec>("cargoNdk$suffix") {
        val output = nativeDir.get().asFile
        outputs.dir(output)
        val args = listOf("ndk", "-t", "arm64-v8a", "-t", "x86_64", "-P", minSdk,
            "-o", output.absolutePath, "build", "--locked", "--lib", "-p", "au-ffi")
        if (variant == "release") {
            // Preserve the original .so here. AGP strips the copy packaged in the APK.
            environment("CARGO_PROFILE_RELEASE_DEBUG", "1")
            environment("CARGO_PROFILE_RELEASE_STRIP", "none")
            cargo(args + "--release")
        } else {
            cargo(args)
        }
    }
    val generate = tasks.register<Exec>("generateUniFfi$suffix") {
        dependsOn(buildRust)
        val library = nativeDir.get().file("arm64-v8a/libau_ffi.so").asFile
        val output = bindings.get().asFile
        inputs.file(library)
        outputs.dir(output)
        cargo(listOf("run", "--locked", "-p", "au-ffi", "--features", "bindgen", "--bin",
            // All exported types live in this workspace. Resolving the full graph also
            // downloads desktop and browser dependencies on Android build machines.
            "uniffi-bindgen", "--", "generate", "--metadata-no-deps", "--no-format", "--language", "kotlin",
            "--out-dir", output.absolutePath, library.absolutePath))
    }
    android.sourceSets.maybeCreate(variant).apply {
        // Plain paths: the source sets refuse providers. The order comes from the pre-build task below.
        jniLibs.directories.add(nativeDir.get().asFile.path)
        kotlin.directories.add(bindings.get().asFile.path)
    }
    tasks.matching { it.name == "pre${suffix}Build" }.configureEach { dependsOn(generate) }
}

tasks.withType<Test>().configureEach {
    val golden = rootProject.file("../crates/au-contracts/tests/golden")
    inputs.dir(golden)
    systemProperty("contracts.golden", golden.absolutePath)
}
