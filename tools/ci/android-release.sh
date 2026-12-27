#!/usr/bin/env bash
# Gradle stores the copied libraries and Kotlin sources outside Cargo's target
# directory. Release each phase's compiler output before starting the next.
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
# Cargo only writes its CACHEDIR.TAG safety marker when it creates the
# directory itself. Reserve a private parent and leave the child absent.
scratch=$(mktemp -d "${RUNNER_TEMP:-/tmp}/aurestia-android.XXXXXXXX")
targets="$scratch/target"
export CARGO_TARGET_DIR="$targets"
gradle=(bash android/gradlew -p android --no-daemon --max-workers=2 --no-configuration-cache)
output=android/core-bridge/build/rust/release

"${gradle[@]}" :core-bridge:cargoNdkRelease
for abi in arm64-v8a x86_64; do
    test -s "$output/jniLibs/$abi/libau_ffi.so"
done
cargo clean --target-dir "$targets"

"${gradle[@]}" :core-bridge:generateUniFfiRelease -x :core-bridge:cargoNdkRelease
test -n "$(find "$output/kotlin" -name '*.kt' -size +0c -print -quit)"
cargo clean --target-dir "$targets"

"${gradle[@]}" :app:assembleRelease -x :core-bridge:cargoNdkRelease -x :core-bridge:generateUniFfiRelease
