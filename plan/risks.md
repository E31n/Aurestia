# Risks and open questions

| # | Risk | Sign | Answer |
|---|---|---|---|
| 1 | The widget builder is powerful but confusing | People who try the mockup (DSN-02) or the builder (HOM-17) get stuck | Start from copies and templates; keep the number of blocks small; everything has a sensible look without touching it |
| 2 | GPUI on the web is too big, too slow, or awkward on phones | SPK-02 misses its targets | Owner decides: ship desktop first and web later, or a small Svelte web client |
| 3 | Disk space on the owner's PC | Builds fail with "no space" | D has 38 GB since the clean-up of 2026-12-24. One shared target directory there, `cargo sweep` after merges |
| 4 | GPUI is before 1.0 and changes often | An upgrade breaks the UI | `gpui-kit` is pinned exactly; upgrades are their own `DEP-` task |
| 5 | Widget scripts can exhaust memory (Boa has no heap limit) | SPK-03 memory bomb test | QuickJS on native targets, or a separate process |
| 6 | Game art in presets draws a takedown request after the public release | A letter or a store rejection | Presets hold links only. Swapping them for original art is a one-file change (`assets/presets/`) |
| 7 | Wiki and Zerochan change or block access | Art stops loading | Cached copies stay, fallback art shows, users paste another link |
| 8 | Merging rules join or split the wrong songs | Bug reports after M2 | Manual split and merge that survives rescans (LIB-08, UIX-13) |
| 9 | AAC files are not gapless in Symphonia | SPK-04 | Trim with `iTunSMPB`; without that tag a tiny gap remains and is documented |
| 10 | Google Play rejects something | Review feedback | No downloaded executable code (widgets are interpreted data, plugins are remote services); F-Droid and GitHub are the main channels |
| 11 | Two coordinators finish work but only one can push | Conflicts on `develop` | Small merges, merge often, one pushing coordinator at a time |
| 12 | No automatic CI: something breaks on Linux or macOS unnoticed | A hand-started run fails at a milestone | `tools/check.py` before every merge, including the browser target; run the other systems before each milestone |
| 13 | Four agents and a UI build at once need more memory than this PC has (23 GB) | A build or an agent is killed | One target directory, so builds queue. Look at free memory before starting another agent |

## Open, to be settled by a task

| Question | Settled by |
|---|---|
| Which Opus decoder: `opus-pure` or `opus-decoder` | SPK-04 |
| Which time-stretcher: `timestretch` or `signalsmith-stretch` | SPK-04 |
| Script engine: Boa or QuickJS | SPK-03 |
| Web audio backend and thread model | SPK-02 |
| Whether Android can run the Rust audio engine | SPK-05 |
| Does GPUI expose accessibility and text input properly in browsers | SPK-02 |
| Exact Jellyfin endpoints for the pinned version | SRC-07, SRC-08 |

## Open, for the owner

| Question | Needed by |
|---|---|
| App id. Proposed: `dev.aurestia.aurestia`, following `dev.zafkiel.zafkiel` | First public build (REL-01) |
| Logo | First public build |
| Translation service for lyrics (sympHH uses MyMemory: free, small daily limit) | LYR-06 |
