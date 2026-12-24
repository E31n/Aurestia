import java.io.File
import java.security.MessageDigest
import java.util.Locale

dependencyResolutionManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
    versionCatalogs {
        create("libs") {
            from(files("../gradle/libs.versions.toml"))
        }
    }
}

fun checkoutBuildDirName(androidRoot: File): String {
    val isWindows = System.getProperty("os.name").startsWith("Windows", ignoreCase = true)
    val canonical = androidRoot.canonicalFile
    val normalized = canonical.toPath().toAbsolutePath().normalize().toString()
        .replace('\\', '/')
        .let { if (isWindows) it.lowercase(Locale.ROOT) else it }
    val hash = MessageDigest.getInstance("SHA-256")
        .digest(normalized.toByteArray(Charsets.UTF_8))
        .take(4)
        .joinToString("") { "%02x".format(it) }
    val parentName = canonical.parentFile?.name?.takeIf { it.isNotBlank() }
    val tail = listOfNotNull(parentName, canonical.name)
        .joinToString("-") { it.replace(Regex("[^A-Za-z0-9._-]"), "-").trim('-') }
        .trim('-')
        .ifEmpty { "checkout" }
    return "$tail-$hash"
}

val externalBuildRoot = providers.environmentVariable("AU_ANDROID_BUILD")
    .orNull
    ?.takeIf { it.isNotBlank() }

if (externalBuildRoot != null) {
    val isWindows = System.getProperty("os.name").startsWith("Windows", ignoreCase = true)
    val buildRootPath = File(externalBuildRoot).canonicalFile.toPath().toAbsolutePath().normalize()
    val androidRoot = rootDir.parentFile.canonicalFile
    val androidRootPath = androidRoot.toPath().toAbsolutePath().normalize()
    val buildDrive = buildRootPath.root?.toString()
    val checkoutDrive = androidRootPath.root?.toString()
    if (buildDrive != null && checkoutDrive != null &&
        !buildDrive.equals(checkoutDrive, ignoreCase = isWindows)
    ) {
        error(
            "AU_ANDROID_BUILD ($buildRootPath) is on a different drive than this checkout ($androidRootPath); " +
                "move the checkout onto the same drive as AU_ANDROID_BUILD or point AU_ANDROID_BUILD to the checkout's drive."
        )
    }

    val checkoutBuildRoot = File(buildRootPath.toFile(), checkoutBuildDirName(androidRoot))
    gradle.beforeProject {
        layout.buildDirectory.set(File(checkoutBuildRoot, "build-logic"))
    }
}

rootProject.name = "build-logic"
