# Windows MSI

Install [WiX Toolset 5.0.2](https://github.com/wixtoolset/wix/releases/tag/v5.0.2) with `dotnet tool install --global wix --version 5.0.2` on Windows. Alternatively, set `WIX_DLL` to the absolute path of the WiX 5.0.2 CLI assembly to run it with the installed .NET runtime. The dialog that asks for the folder needs one extension: `wix extension add --global WixToolset.UI.wixext/5.0.2`.

Follow the [Windows build instructions](../../docs/RELEASING.md#build-products) and run `python tools/release.py pack windows-x86_64-setup --out ../release`. The packager stages the desktop executable, update marker, artwork, licence and notices. It runs WiX validation on the resulting per-user MSI. The portable and relay ZIPs do not need WiX.

The MSI uses an invariant upgrade code and a version-specific product code shared with the WinGet manifest. Keep the upgrade code unchanged for future versions. Close the player and remove a previous EXE installation from Windows Settings before switching. The MSI preserves the regular profile, asks for the folder of the program, creates a Start menu shortcut and opens `.aurx` lobbies with Aurestia. Updates keep the folder. For a quiet installation elsewhere, pass it on the command line: `msiexec /i aurestia.msi /qn INSTALLFOLDER="D:\Apps\Aurestia"`. There is no portable marker in the MSI.

To reproduce the v0.1.0 packaging step from a verified official portable ZIP, extract it into a new temporary folder. With the matching packaging tools on `critical`, point the following command at the extracted directory and output file.

```powershell
python -c "from pathlib import Path; from tools.windows_msi import build; build(Path('stage/aurestia'), Path('aurestia-0.1.0-windows-x86_64-setup.msi'), '0.1.0')"
```

WiX assigns a new package identity on each build. Use the SHA-256 of the actual published MSI when creating WinGet manifests.
