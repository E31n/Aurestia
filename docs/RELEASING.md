# Releasing Aurestia

Application builds are manual. Package registry workflows can run after publication. Publishing a tag does not launch a workflow. The [workflow](../.github/workflows/release.yml) has read access and stores build products as Actions artifacts for 14 days. Signing and publication run on the maintainer’s computer. No Android private key belongs in Actions.

## Check a build before tagging

On `develop`, use the reserved input `verify` with one platform at a time. The workflow compiles and packages the selected commit, checks the same size and packaging requirements, and skips the artifact upload. It does not create or move tags.

```powershell
gh workflow run release.yml --ref develop -f tag=verify -f target=web
gh workflow run release.yml --ref develop -f tag=verify -f target=android
```

## Prepare a version

The commands below illustrate a stable release using v0.1.0. Use a fresh version and tag for each future release. The [first alpha](https://github.com/E31n/Aurestia/releases/tag/v0.0.1) is preserved as v0.0.1 and [archive/v0.1.0-alpha](https://github.com/E31n/Aurestia/tree/archive/v0.1.0-alpha). The v0.1.0 tag now identifies the stable release.

1. Update the workspace version, lockfile, Android version name and increasing version code. Add release notes under `docs/releases/vX.Y.Z.md`. Keep `tools/release.py` and the Android version in agreement.
2. Run `python -m unittest tools.tests.test_release` and the repository checks for the release commit. Review the changes and promote the approved commit to `critical`. Use a clean checkout at that exact commit.
3. Create a lightweight tag. Dispatch from `critical`. Preparation rejects a version mismatch or a tag pointing at a different commit.

```powershell
git tag v0.1.0
git push origin refs/tags/v0.1.0
gh workflow run release.yml --ref critical -f tag=v0.1.0 -f target=all
gh run list --workflow release.yml --limit 1
```

## Build products

| Job | Output |
| --- | --- |
| windows-x86_64-setup | Per-user MSI for `%LOCALAPPDATA%\Programs\Aurestia`, no administrator rights needed |
| windows-x86_64-portable | Desktop ZIP with `portable.txt` for automatic portable mode |
| windows-x86_64-relay | Separate ZIP with `aurestia-relay.exe` for the web client |
| linux-x86_64 | Desktop and relay tarball, plus an Arch recipe in `aur.tar.gz` |
| macos-arm64 and macos-x86_64 | An ad hoc signed app bundle and relay for each CPU |
| web | Trunk output with offline cache and compressed assets |
| android | Unsigned APK containing arm64-v8a and x86_64 libraries |

An all-products run groups the three Windows downloads in one Windows artifact. Use a single target for a retry. Recheck the run commit before collecting its files. The Arch workflow checks the generated recipe with makepkg. Follow [the AUR guide](../packaging/aur/README.md) for a full Arch test and public submission.

Include the portable ZIP whenever you publish a Windows player update. Both Setup and Portable replace only the player executable from that archive. Setup keeps the system profile and Portable keeps its `portable.txt` marker. The relay updates separately.

Install [WiX 5.0.2](../packaging/windows/README.md) for the Setup target. To package Windows locally with the pinned Rust toolchain, use the commands below. On Unix source `tools/enter.sh` and select the matching platform name. The packaging command accepts `--bin` for a custom Cargo output folder.

```powershell
& ./tools/enter.ps1
cargo build --locked --profile dist -p aurestia-desktop -p aurestia-relay --features aurestia-desktop/full
python tools/release.py pack windows-x86_64-setup --out ../release
python tools/release.py pack windows-x86_64-portable --out ../release
python tools/release.py pack windows-x86_64-relay --out ../release
```

For web, use Trunk 0.22.3, Node and FFmpeg with libwebp. Follow the [optimized web build](../apps/web/README.md) and run `node size_budget.mjs` before packaging. The default Cargo release profile omits the size optimizations.

For Android, use JDK 21 and the SDK, NDK and cargo-ndk versions in [the catalog](../android/gradle/libs.versions.toml). From `android` run `./gradlew :app:assembleRelease`. On Linux, [the hosted build script](../tools/ci/android-release.sh) uses a temporary Cargo target directory. It verifies both native libraries and the generated Kotlin bindings, freeing Cargo intermediates after each phase before Gradle packages the APK. Use `tools/release.py pack web` or `pack android` from the repository root with `--out`.

## Collect, sign and publish

Use `--prerelease` for previews. Omit it only when publishing a stable release.

Desktop updates require OpenSSL 3 and a separate Ed25519 release key. Back up the private key securely outside the repository. The publisher reads `AU_UPDATE_SIGNING_KEY` or, on Windows, `%LOCALAPPDATA%\AurestiaPublishing\updates\signing.pem`. It checks the public half against `apps/desktop/src/update/public.der` before signing a manifest of package names, sizes and SHA-256 digests. Publish `aurestia-update.json` with the matching archives. The publish command includes it automatically.

Keep using the same key across releases. Changing the embedded public key requires a transition signed with the old key or a manual reinstall. Never upload the private key to a release or CI runner.

Use a new output directory outside the checkout. Download only artifacts from a successful, reviewed run. Replace the example run number. Verify the artifact names and test the unpacked applications before publishing.

```powershell
gh run download 123456 --dir ../artifacts
New-Item -ItemType Directory -Path ../release
Get-ChildItem ../artifacts -Recurse -File -Filter 'aurestia-0.1.0-*' | Copy-Item -Destination ../release
& ./tools/enter.ps1
& ./packaging/sign-android.ps1 -Directory ../release
python tools/release.py publish windows-x86_64-setup windows-x86_64-portable windows-x86_64-relay linux-x86_64 macos-arm64 macos-x86_64 web android --out ../release --commit (git rev-parse HEAD)
```

The final command publishes immediately. It checks the clean checkout and remote tag, checks the Windows Installer file header, signed APK and archive structure, and attaches the named products, `SHA256SUMS` and the signed update manifest when applicable. Leave out unavailable targets. Never replace a release tag to retry a build.

The Windows signing helper reads a PKCS#12 file and a DPAPI-protected password from `%LOCALAPPDATA%\AurestiaPublishing`. The encrypted password is tied to the Windows account and machine. **Back up the key and a recoverable password separately in secure storage before migrating the computer.** Losing either may prevent updates. Check the certificate fingerprint against [the installation guide](INSTALL.md#android).

## Publish to package registries

[AUR](../.github/workflows/aur.yml) and [WinGet](../.github/workflows/winget.yml) are independent workflows. Each runs on publication of a stable GitHub release and can also be started by hand. Drafts and prereleases never trigger submissions.

Each job reads the selected release from GitHub and verifies the artifact size, GitHub asset digest and matching `SHA256SUMS` entry. AUR needs the Linux x86-64 archive. WinGet needs the Windows x86-64 MSI. A missing or inconsistent file stops that job. No workflow builds the application or changes a release tag.

On a release event, a configured registry submits automatically. A registry without a publishing key only prepares and validates its files. For automatic runs, publish with an account authorized to trigger Actions. A release created with a workflow’s default `GITHUB_TOKEN` will not start another workflow.

### Manual run

Open **Actions → Publish to AUR** or **Publish to WinGet** and choose **Run workflow**. Choose `critical` and enter the exact stable tag, such as `v0.1.0`. Leave **Publish** unchecked to preview the package files. Inspect the run artifacts and rerun with **Publish** checked when ready. AUR updates its package repository. Microsoft reviews the WinGet pull request before the version appears in the index.

```powershell
gh workflow run aur.yml --ref critical -f tag=v0.1.0 -f publish=false
gh workflow run winget.yml --ref critical -f tag=v0.1.0 -f publish=false
```

### One-time credentials

Create GitHub **Environments** named `aur-publish` and `winget-publish` in the app repository. Restrict deployments to the `critical` branch and protected release tags matching `v*`. Keep `distribution-preview` free of credentials. Store these values under each publishing environment. Do not paste credentials in dispatch inputs or commit them.

| Environment | Type | Name | Value |
| --- | --- | --- | --- |
| aur-publish | Secret | `AUR_SSH_PRIVATE_KEY` | Dedicated automation key for your AUR account. Register only the public half with AUR. Use a key suitable for noninteractive SSH. |
| aur-publish | Variable | `AUR_KNOWN_HOSTS` | OpenSSH known-hosts entry for aur.archlinux.org. Verify the fingerprint against the [AUR host keys](https://aur.archlinux.org/) before saving. |
| aur-publish | Variables | `AUR_GIT_NAME`, `AUR_GIT_EMAIL` | Public commit identity for the package repository. |
| winget-publish | Secret | `WINGET_TOKEN` | Expiring GitHub classic PAT with `public_repo` for WinGetCreate. The workflow passes it through `WINGET_CREATE_GITHUB_TOKEN`. No delete permission is needed. |

Check the [Arch submission guidelines](https://wiki.archlinux.org/title/AUR_submission_guidelines) and confirm that `aurestia-bin` is available or maintained by your account. AUR accepts the recipe, desktop entry and `.SRCINFO` only. The workflow skips an already published version and refuses a downgrade. See the [Arch guide](../packaging/aur/README.md) for local checks.

The WinGet package ID is `E31n.Aurestia`. It uses the per-user x64 MSI. The workflow validates the manifests against Microsoft's schemas and checks for an existing version or open submission before calling [WinGetCreate submit](https://github.com/microsoft/winget-create/blob/main/doc/submit.md). See the [token guide](https://github.com/microsoft/winget-create/blob/main/doc/token.md) for permissions. Rotate the publishing secrets when they expire or access changes.
