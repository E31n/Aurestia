+++
id = "AND-13"
title = "Android release"
milestone = "M4"
size = "L"
role = "coordinator"
review = "deep"
gate = "owner"
depends = ["AND-02", "AND-04", "AND-05", "AND-06", "AND-07", "AND-09", "AND-10", "AND-11", "AND-12", "APP-04", "AND-17", "AND-18"]
resources = [
  "android/app/",
  "android/fastlane/",
  "crates/au-engine/src/compose/android.rs",
  "crates/au-engine/tests/compose_android.rs",
  ".github/workflows/android.yml",
]
requirements = ["R-LIB-01", "R-OS-03", "R-SYN-01", "R-SYN-03", "R-LYR-01", "R-Q-05", "R-Q-03"]
+++

# AND-13 · Android release

**Goal:** The whole of Aurestia on a phone, ready to install.

**Read:** [quality](../quality.md), [architecture](../architecture.md), [risks](../risks.md)

## Tests first

- `compose_android`: the same tour as `compose_servers` and `compose_home`.
- An instrumented tour: onboarding, play, lock screen, lobby, edit, offline.
- `size`: APK under 45 MB for one CPU type, without the Japanese dictionary.
- Start to usable under 1.2 s on a mid-range phone.

## Build

- The Japanese dictionary is fetched when furigana is switched on, checked, and listed under Network and privacy.
- Signed APK and AAB, built on the owner's PC or by the hand-started workflow. Keys stay with the owner or in the repository's secrets, never in a file of the repository.
- F-Droid metadata and a reproducible build where possible.
- Nothing in the Play version downloads executable code (`risks.md`, 10).

## Verify

```sh
cd android && ./gradlew :app:assembleRelease :app:connectedDebugAndroidTest
```

## Done when

- The M4 gate in `quality.md` passes on the owner's phone.
