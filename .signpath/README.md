# Windows signing preparation

The [portable archive configuration](artifact-configuration.xml) is a proposal. Aurestia currently ships Windows packages without Authenticode signatures. The [release workflow](../.github/workflows/release.yml) does not submit files to SignPath.

The archive layout comes from [the packager](../tools/release.py). Any future integration must also account for the separate relay ZIP and the per-user WiX MSI. Build the MSI from the same signed player that ships in the portable archive, then sign the MSI before calculating the final checksums.

The [desktop update manifest](../docs/RELEASING.md#collect-sign-and-publish) is signed separately. Version information in Windows file properties identifies the build and does not establish publisher identity.
