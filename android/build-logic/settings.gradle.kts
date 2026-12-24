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

val externalBuildRoot = providers.environmentVariable("AU_ANDROID_BUILD")
    .orNull
    ?.takeIf { it.isNotBlank() }

if (externalBuildRoot != null) {
    gradle.beforeProject {
        layout.buildDirectory.set(File(externalBuildRoot, "build-logic"))
    }
}

rootProject.name = "build-logic"
