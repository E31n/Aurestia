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

val externalBuildRoot = providers.environmentVariable("AU_ANDROID_BUILD")
    .orNull
    ?.takeIf { it.isNotBlank() }

if (externalBuildRoot != null) {
    gradle.beforeProject {
        val relative = if (path == ":") "root" else path.trimStart(':').replace(':', '/')
        layout.buildDirectory.set(File(externalBuildRoot, relative))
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
