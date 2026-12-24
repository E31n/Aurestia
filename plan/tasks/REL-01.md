+++
id = "REL-01"
title = "Desktop installers"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["APP-01"]
resources = ["packaging/", ".github/workflows/release.yml"]
requirements = ["R-Q-05"]
+++

# REL-01 · Desktop installers

**Goal:** Install Aurestia like any other program.

**Read:** [quality](../quality.md), [risks](../risks.md), [dependencies](../dependencies.md)

## Interfaces

Windows installer (per user, no admin rights) and portable zip; Linux AppImage and Flatpak; macOS `.dmg`. SHA-256 list and generated notices for all licences.

## Tests first

- `installs_starts_and_uninstalls` on the workflow's clean machines for Windows and Linux; user data stays after uninstalling.
- `notices_are_complete`: every crate in the lock file and every `NOTICE.md` in the source tree appears.

## Build

- The workflow is started by hand with a version number and makes a draft release. No tag starts it. Publishing stays with the owner: GitHub shows followers new releases of public repositories.
- The Windows installer can also be built on the owner's PC.
- Unsigned at first; document the warning Windows and macOS show.
- Source code link and licence in the About page, as the GPL requires, and 480 Design with CC BY 4.0 for the icons.

## Verify

```sh
gh workflow run release.yml -f dry_run=true
```

## Done when

- A dry run produces all files.
