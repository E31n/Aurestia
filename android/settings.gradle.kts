import java.io.File
import java.security.MessageDigest
import java.util.Locale

pluginManagement {
    includeBuild("build-logic")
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
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        maven {
            url = uri("https://github.com/rustls/rustls-platform-verifier/raw/maven-archive/android-release-support/maven/")
            content { includeGroup("org.rustls") }
        }
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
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
    val androidRoot = rootDir.canonicalFile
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
        val relative = if (path == ":") "root" else path.trimStart(':').replace(':', '/')
        layout.buildDirectory.set(File(checkoutBuildRoot, relative))
    }
}

rootProject.name = "Aurestia"

include(":app")
include(":core-bridge")
include(":playback")
include(":design")
include(":live")
include(":home-stage")
include(":home-blocks")
include(":home-editor")
include(":home-pickers")
include(":widget-builder")
include(":feature-library")
include(":feature-player")
include(":feature-lyrics")
include(":feature-discover")
include(":feature-settings")
include(":feature-sound")
include(":feature-connect")
include(":offline")
include(":auto")
include(":glance")
include(":testing")
