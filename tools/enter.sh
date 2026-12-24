# Prepares this shell to build Aurestia on Linux and macOS. Source it inside the checkout, in bash or zsh:
#
#     . tools/enter.sh [--low-memory] [--tools]
#
# --low-memory  one build job at a time
# --tools       install what is missing, in the versions of plan/dependencies.md
#
# Your own settings win: AU_TARGET_DIR, AU_MIN_FREE_GB, ANDROID_HOME, ANDROID_NDK_HOME, JAVA_HOME, CC_wasm32_unknown_unknown.
# On Windows: & ./tools/enter.ps1

_au_wanted="trunk@0.22.3 wasm-pack@0.15.2 cargo-deny@0.22.3 cargo-sweep@0.8.0 cargo-ndk@4.1.2"

# These functions also run in strict shells (set -euo pipefail), so no line may end in a failed test.
_au_missing() { # wanted, but not installed in exactly this version
  local have tool
  have="$(cargo install --list 2>/dev/null | sed -n 's/^\([a-z-]*\) v\([^ :]*\).*/ \1@\2 /p')" || have=''
  for tool in $(echo "$_au_wanted"); do
    case "$have" in *" $tool "*) ;; *) echo "$tool" ;; esac
  done
}

_au_find() { # name and value of a setting, what its folder must have (one of these), then defaults: the first folder that fits
  local name="$1" own="$2" probes="$3" dir probe
  shift 3
  for dir in "$own" "$@"; do
    for probe in $(echo "$probes"); do
      if [ -n "$dir" ] && [ -e "$dir/$probe" ]; then echo "$dir"; return 0; fi
    done
    if [ -n "$dir" ] && [ "$dir" = "$own" ]; then echo "Warning: $name is '$own', but there is no ${probes%% *} in it. Looking elsewhere." >&2; fi
  done
}

_au_ndk() { # the newest complete NDK of the SDK
  local dir
  if [ -z "$ANDROID_HOME" ] || [ ! -d "$ANDROID_HOME/ndk" ]; then return 0; fi
  ls "$ANDROID_HOME/ndk" | grep -E '^[0-9]+(\.[0-9]+)+$' | sort -t. -k1,1nr -k2,2nr -k3,3nr | while read -r dir; do
    if [ -e "$ANDROID_HOME/ndk/$dir/source.properties" ]; then echo "$ANDROID_HOME/ndk/$dir"; break; fi
  done || true
}

_au_clang() { # one candidate per line, including when the SDK path contains spaces
  printf '%s\n' "$(command -v clang || true)" /opt/homebrew/opt/llvm/bin/clang /usr/local/opt/llvm/bin/clang
  if [ -n "${ANDROID_NDK_HOME:-}" ] && [ -d "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" ]; then
    find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -maxdepth 3 -name clang 2>/dev/null || true
  fi
}

_au_set() { if [ -n "$2" ]; then export "$1=$2"; else unset "$1"; fi; }

_au_enter() {
  local jobs=4 tools='' arg common main dir free tool missing build
  local IFS=$' \n' # strict scripts often change it, and the lists below need both
  for arg in "$@"; do
    case "$arg" in
      --low-memory) jobs=1 ;;
      --tools) tools=1 ;;
      *) echo "enter.sh: unknown option $arg" >&2; return 1 ;;
    esac
  done
  case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) echo "On Windows, build from PowerShell: & ./tools/enter.ps1" >&2; return 1 ;;
  esac
  common="$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null)" || { echo "enter.sh: run this inside the Aurestia checkout" >&2; return 1; }
  command -v cargo >/dev/null || { echo "enter.sh: cargo is not on PATH. Install Rust from https://rustup.rs" >&2; return 1; }
  main="$(CDPATH='' cd "$(dirname "$common")" && pwd)" || return 1

  dir="${AU_TARGET_DIR:-$(dirname "$main")/au-target}"
  case "$dir" in /*) ;; *) dir="$PWD/$dir" ;; esac
  export CARGO_TARGET_DIR="$dir"
  export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS="$jobs"

  export ANDROID_HOME="$(_au_find ANDROID_HOME "${ANDROID_HOME:-}" "platform-tools ndk cmdline-tools" "${ANDROID_SDK_ROOT:-}" "$HOME/Android/Sdk" "$HOME/Library/Android/sdk")"
  _au_set ANDROID_NDK_HOME "$(_au_find ANDROID_NDK_HOME "${ANDROID_NDK_HOME:-}" source.properties "$(_au_ndk)")"
  _au_set ANDROID_HOME "$ANDROID_HOME"
  _au_set JAVA_HOME "$(_au_find JAVA_HOME "${JAVA_HOME:-}" bin/java "/Applications/Android Studio.app/Contents/jbr/Contents/Home" /opt/android-studio/jbr "$HOME/android-studio/jbr")"

  # SQLite for the browser is written in C. Apple's clang does not know WebAssembly, the one in the Android kit does.
  if [ -z "${CC_wasm32_unknown_unknown:-}" ]; then
    while IFS= read -r tool; do
      if [ -x "$tool" ] && [ "$("$tool" --print-targets 2>/dev/null | grep -c wasm32 || true)" != 0 ]; then
        export CC_wasm32_unknown_unknown="$tool"
        break
      fi
    done < <(_au_clang)
  fi

  if [ -n "$tools" ]; then
    rustup toolchain install || return 1 # what rust-toolchain.toml asks for
    mkdir -p "$CARGO_TARGET_DIR" && build="$(mktemp -d "$CARGO_TARGET_DIR/helper-build-XXXXXX")" || return 1 # its own folder: the clean-up must not touch another installation
    for tool in $(_au_missing); do cargo install --locked --target-dir "$build" "$tool" || { rm -rf "$build"; return 1; }; done
    rm -rf "$build"
  fi

  mkdir -p "$CARGO_TARGET_DIR" || return 1
  free="$(df -Pk "$CARGO_TARGET_DIR" | awk 'NR == 2 { print int($4 / 1048576) }')"
  for dir in "$CARGO_TARGET_DIR" "${CARGO_HOME:-$HOME/.cargo}" "${GRADLE_USER_HOME:-$HOME/.gradle}"; do
    while [ ! -d "$dir" ] && [ "$dir" != / ] && [ "$dir" != . ]; do dir="$(dirname "$dir")"; done # not there yet: the folder above it
    df -Pk "$dir"
  done | awk -v limit="${AU_MIN_FREE_GB:-5}" '$4 ~ /^[0-9]+$/ && $4 < limit * 1048576 {
    drive = $6; for (i = 7; i <= NF; i++) drive = drive " " $i
    if (!seen[drive]++) printf "Warning: only %d GB free on %s. CARGO_HOME and GRADLE_USER_HOME can move downloads to another drive.\n", $4 / 1048576, drive }' >&2
  missing="$(_au_missing | tr '\n' ' ')"
  echo "Aurestia builds into $CARGO_TARGET_DIR ($free GB free).${missing:+ Missing: ${missing}To install: . tools/enter.sh --tools}"
}

_au_enter "$@"
