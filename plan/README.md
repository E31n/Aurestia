# Aurestia: the plan

**Goal:** a music player people open for fun. One library from local files and self-hosted servers, word-by-word lyrics, and an Arknights-style home screen (the *lobby*) that users can rebuild completely.

**How:** one Rust core does everything. GPUI draws the desktop app and, compiled to WebAssembly, the web app. Jetpack Compose draws the Android app on the same core. YouTube Music and similar sources connect only as external plugins from their own repositories.

**Status (2026-12-24):** planned, nothing built. Next: M0.

## Start here

| You are | Read, in this order | Then |
|---|---|---|
| **Owner** | This page, [decisions](decisions.md), [lobby](design/lobby.md), [risks](risks.md) | Answer the open questions in `risks.md`; approve cards marked "owner approves" |
| **Controller** (runs the agents) | [orchestration](orchestration.md), [COMMON](COMMON.md), [architecture](architecture.md) | `python plan/tools/plan.py ready` |
| **Worker** (builds one card) | The brief you were given. It contains the card, the rules and every doc it needs | Build exactly that card |
| **Reviewer** | The card, the contracts it names, [quality](quality.md) | Judge the diff against them |

## What is where

| File | Holds |
|---|---|
| [TASKS](TASKS.md) | All cards with their order (generated) |
| [tasks/](tasks/) | One card per task: goal, interfaces, tests, build notes, checks |
| [requirements](requirements.md) | Every wish from the brief with a permanent id |
| [contracts/](contracts/README.md) | Types and protocols everyone builds against |
| [design/](design/lobby.md) | [Lobby](design/lobby.md), [app](design/app.md), [visual language](design/language.md), wireframes |
| [architecture](architecture.md), [dependencies](dependencies.md) | Crates and their allowed links; exact library versions |
| [quality](quality.md) | Budgets, test kinds, milestone gates, what usually breaks |
| [decisions](decisions.md), [risks](risks.md) | Why things are as they are; what could go wrong |
| [orchestration](orchestration.md) | Running many agents with tri |
| [spikes/](spikes/README.md) | Reports of the five experiments in M0 |
| [tools/](tools/) | `plan.py` (tasks and locks), `lobby.py` (reference geometry) |

## Milestones

| | Result |
|---|---|
| **M0** | Workspace, contracts, fakes, five experiments, a clickable lobby mockup |
| **M1** | Playable desktop app with local music |
| **M2** | Navidrome, Jellyfin, plugins, sync, downloads, web app |
| **M3** | Lobby, skins, editor, script widgets, lyrics, visualisers. **First public release** |
| **M4** | Android |
| **M5** | Sound tools, smart playlists, Vibe Radio, practice |
| **M6** | Handoff, listening rooms, casting, command line |
| **M7** | Automix, video canvas, Android Auto |

What "finished" means for each one: [quality](quality.md#milestone-gates).

## Before the first card

1. **Free 25 GB on one drive.** FND-02 does not fit on this PC today ([details](orchestration.md#this-pc)).
2. Approve who plays which role: `tri agents list`, then `tri configure`. Proposed: Claude coordinates and reviews, OMP builds.
3. Say whether the controller may push `critical` after each merge. Without that, only one machine can work.
4. `python plan/tools/plan.py ready`. FND-01 and DSN-01 can start at once.

## Rules that hold everywhere

- One card, one worktree, one lock. Touch only the paths the card owns.
- Tests first. Nobody believes pasted output; the controller runs the checks again.
- Contracts change only through a `CCR-` task.
- Licence GPL-3.0-only. No AGPL code, no Fraunhofer AAC, no copyrighted art or lyrics in the repository.
- No telemetry. Every outside service is listed in the settings and can be switched off.
- Commits are small and conventional, without trailers.

Claude sessions: `superpowers:subagent-driven-development` fits this plan. `plan.py claim` and the cards take the place of its task list.
