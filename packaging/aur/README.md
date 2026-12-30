# Aurestia on Arch Linux

For a published stable release, use the [manual package registry workflow](../../docs/RELEASING.md#publish-a-released-version-to-aur-or-winget). It generates the recipe from the selected tag and verifies the release archive before building. The following steps are also available for local packaging.


The release workflow prepares **aurestia-bin** for x86-64. It packages the upstream Linux executable and relay, desktop entry, icon and notices. The files in this directory are templates. The generated PKGBUILD contains the current version and real checksums. See the [Arch submission guidelines](https://wiki.archlinux.org/title/AUR_submission_guidelines).

## Prepare on Windows

Run the Linux release job. Download its `aur.tar.gz` build artifact and extract it with `tar -xzf aur.tar.gz`. It contains only the generated PKGBUILD, desktop entry and .SRCINFO. To regenerate the recipe locally from a release archive in `out`, run `python tools/release.py aur --out out`. Regenerate .SRCINFO with `makepkg --printsrcinfo > .SRCINFO` in Arch after any recipe change.

## Test before submitting

Wait until the release can be downloaded without a GitHub token. Check that the name is free in both Arch repositories and the AUR. In an up-to-date Arch installation or Arch on WSL, use an ordinary user in the generated directory. Review the PKGBUILD first.

```sh
makepkg --verifysource
makepkg -s
namcap PKGBUILD ./*.pkg.tar.zst
makepkg --printsrcinfo > .SRCINFO
```

Test on an Arch desktop with working audio and graphics. Check runtime dependencies and startup with an empty profile. A Linux CI packaging check cannot verify those devices.

## Publish from Windows

Git for Windows and OpenSSH can push the three text files. Add the public key of your chosen SSH identity to your AUR account and configure `User aur` for `Host aur.archlinux.org`. Verify the server fingerprint. Clone the new package repository only when ready to submit. Run these from the parent of the generated directory.

```powershell
git clone ssh://aur@aur.archlinux.org/aurestia-bin.git aur-publish
Copy-Item -LiteralPath aurestia-bin/PKGBUILD,aurestia-bin/.SRCINFO,aurestia-bin/aurestia.desktop -Destination aur-publish
git -C aur-publish -c core.autocrlf=false add PKGBUILD .SRCINFO aurestia.desktop
git -C aur-publish diff --cached
git -C aur-publish commit -m "Initial release of aurestia-bin"
git -C aur-publish push origin HEAD:master
```

Do not commit the executable, release archive, local keys or tokens to the AUR. For updates, reuse the AUR checkout and replace the generated files for the new release.
