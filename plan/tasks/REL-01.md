+++
id = "REL-01"
title = "Desktop installers"
milestone = "M3"
size = "M"
role = "primary"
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

- `installs_starts_and_uninstalls` on clean CI machines for Windows and Linux; user data stays after uninstalling.
- `notices_are_complete`: every crate in the lock file and every `NOTICE.md` in the source tree appears.

## Build

- Built by a tag, as a draft release. Publishing stays with the owner: GitHub shows followers new releases of public repositories.
- Unsigned at first; document the warning Windows and macOS show.
- Source code link and licence in the About page, as the GPL requires.

## Verify

```sh
gh workflow run release.yml -f dry_run=true
```

## Done when

- A dry run produces all files.
