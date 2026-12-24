+++
id = "FND-06"
title = "Android project skeleton"
milestone = "M0"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-01"]
resources = ["android/"]
requirements = ["R-Q-01"]
+++

# FND-06 · Android project skeleton

**Goal:** An empty Compose app builds, with every module the later tasks need.

**Read:** [architecture](../architecture.md), [dependencies](../dependencies.md)

## Interfaces

- Gradle modules: `:app`, `:core-bridge`, `:playback`, `:design`, `:live`, `:home-stage`, `:home-blocks`, `:home-editor`, `:home-pickers`, `:widget-builder`, `:feature-library`, `:feature-player`, `:feature-lyrics`, `:feature-discover`, `:feature-settings`, `:feature-sound`, `:feature-connect`, `:offline`, `:auto`, `:glance`, `:testing`.
- `:testing` provides `FakeCore`, a hand-written Kotlin stand-in for the generated bindings, until AND-01 replaces its types.

## Tests first

- `:app:testDebugUnitTest` contains one Compose test: the start screen shows "Aurestia".

## Build

- Version catalog `gradle/libs.versions.toml` holds every version from `dependencies.md`, also those only later cards need. No library version anywhere else.
- `applicationId = "dev.aurestia.aurestia"` (proposal, see risks), `minSdk 26`, `compileSdk` 37.1 (Compose 1.13.1 demands it; install it with `sdkmanager "platforms;android-37.1"`), Kotlin DSL, configuration cache on.
- Build output goes to `AU_ANDROID_BUILD` when set, so worktrees do not fill the disk. Every checkout has a folder of its own in there, and must lie on the same drive.
- Portrait and landscape, edge to edge, Material 3 as the base.

## Verify

```sh
cd android && ./gradlew :app:testDebugUnitTest :app:assembleDebug
```

## Done when

- Both commands pass on the owner's PC, with the Gradle and build folders off C:. The space they take is in the summary.
