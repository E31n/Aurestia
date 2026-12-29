# Windows Setup

Install [Inno Setup 6.3 or later](https://jrsoftware.org/isinfo.php). Follow the [Windows build commands](../../docs/RELEASING.md#build-products) to compile the desktop and generate notices. The packer finds `ISCC.exe` on PATH or in the standard Inno Setup 6 and 7 install folders.

To compile directly from the repository root, extract the portable ZIP into `stage` and run this in PowerShell with `iscc` on PATH. Match the version to the build.

```powershell
iscc /DAppVersion=0.0.4 "/DInputDir=$PWD\stage\aurestia" "/DOutputDir=$PWD\artifacts" packaging\windows\aurestia.iss
```

The script includes the desktop executable, icon, licence, notices and `aurestia.updates`. It omits the portable marker. Test with a standard account and check that uninstall removes the shortcuts and program files while preserving the profile.
