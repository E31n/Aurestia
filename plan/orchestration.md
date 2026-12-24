# Running the agents with tri

tri hands out locks on file paths, stored on the `tri/state` branch of `origin`. `plan.py` knows the task graph. Together: any number of agents can ask "what can I do now?" and never collide.

## The team

- **Four agents with an equal say.** `.tri/agents.json` names them, with provider, model and effort. Nothing else in this repository does.
- All four develop, fix, review and approve. Work is shared out by what an agent is good at and what it already has on its plate, so nobody only writes or only reviews.
- One of them also **coordinates**: it claims, starts agents, merges, keeps the records and talks to the owner. It builds as well, and its opinion counts no more than the others'.
- Never swap a model, lower an effort or speak for another agent. Changes to the file need the owner's yes.
- An agent is missing or out of quota: tell the owner at once. The others go on with cards that are ready. Nothing is approved or merged until the missing one has reviewed it, unless the owner names another one for its seat. That one works in a thread of its own and signs with its own name, and the missing one looks over what was merged as soon as it is back.
- Reports, discussions and approvals of single agents stay in `.tri/.local/` on the coordinator's machine (git-ignored). They never go into commits, pull requests or documents.

## From card to `develop`

| Step | Every card | Also for `review = "deep"`, contracts, and what shapes several cards |
|---|---|---|
| 1. Think | The builder studies card, contracts and code | All four write their own analysis without seeing the others: problems, risks, a solution, its weak points, what must be checked |
| 2. Discuss | | Share all four and challenge them. Tests, sources and measurements decide, not votes. No agreement: the owner gets both sides |
| 3. Build | One agent, one worktree, tests first | |
| 4. Review | All four alone, the builder too, as in [REVIEW](REVIEW.md) | |
| 5. Settle | Check every finding in the code, whoever found it. Fix the cause, then all four look again | Until nobody has an open point |
| 6. Merge | Four approvals of the same commit, and every check passes | The owner's yes when `gate = "owner"` |

```powershell
python plan/tools/plan.py ready                                          # what can start now
python plan/tools/plan.py claim AUD-01 --owner <you> --env <machine>     # lock it (runs tri claim)
python plan/tools/plan.py brief AUD-01 -o <folder>/AUD-01.md             # everything the builder needs
#    … an agent builds it on task/AUD-01, in a worktree of its own …
python plan/tools/plan.py verify AUD-01                                  # tri validate: only its own files changed?
python plan/tools/plan.py brief AUD-01 --review -o <folder>/AUD-01-review.md    # everything the four reviewers need
#    … review, settle, four approvals …
git merge --no-ff <approved commit> -m "merge(AUD-01): <title>"         # on develop
python plan/tools/plan.py done AUD-01 <approved commit>                  # release as merged; dependents open up
```

## Merging a card

1. `plan.py verify <ID>` passes.
2. Run the card's **Verify** commands yourself, then `python tools/check.py` (from FND-05 on). Never trust pasted output.
3. Search the added lines for the red flags listed in [COMMON](COMMON.md#rules).
4. Every commit has the owner's name and address as author and committer, no trailers, and follows [COMMON](COMMON.md#commits).
5. Four approvals of exactly this commit are noted in `.tri/.local/reviews/<ID>.md`.
6. `gate = "owner"`: show the owner the result and wait for a yes before merging.
7. Merge that commit into `develop` by its hash, never the branch: whatever was added to the branch later has no reviews. If `develop` moved since the branch started, run the card's tests again.
8. `plan.py done <ID> <commit>`, with `--approved-by <name>` when the owner said yes in step 6. It refuses when any other commit was merged. Remove the worktrees, delete the branch, `git worktree prune`, check `df -h`. Add proposed decisions and settled `[verify]` marks to the plan.
9. Every fifth merge: the full test suite.
10. Push `develop`, so other machines see it. Never force, never push task branches. Only the coordinator pushes.

## From `develop` to `critical`

- `critical` is what the owner has accepted. Nothing goes in without their yes (ADR-25).
- Offer a batch at each milestone, when a card with `gate = "owner"` is ready, and otherwise about every ten cards. Say what is in it, what a person can now do, what was checked and what is still open.
- After the yes: `git switch critical`, `git merge --no-ff <the commit of develop the owner saw> -m "merge: <what this batch brings>"`, push, back to `develop`.

## Starting an agent

- **T3 Code:** `delegate_task` with `isolation: "worktree"`, the brief as the task, and provider, model and options from `.tri/agents.json`. The new worktree starts from the coordinator's commit, so check out `develop` first. The agent's first command is `git switch -c task/<ID>`, a reviewer's is `git switch --detach task/<ID>`.
- **Android cards on Windows** need a checkout on the drive of the build folder (`AU_ANDROID_BUILD`), or the Android plugin stops. Make the worktree yourself as in the next line and name it in the task.
- **A person or another tool:** `git worktree add ../au-wt/<ID> -b task/<ID> develop`, and the same brief.
- Builds share one target directory and queue there by themselves. Before starting another agent, look at free memory: a build of the UI needs several GB.

## Why this plan parallelises

- **Contracts first.** After FND-03 and FND-04, nobody waits for a real implementation: fakes exist for the engine, the audio backend, providers and the clock.
- **Disjoint paths.** `plan.py check` proves that any two tasks which could run together own different files.
- **No hot files.** FND-02 creates every crate, module folder, dependency and `Cargo.lock` entry up front. ENG-04 and UIX-01 write a stub for every later module, so a feature fills its own folder and is already connected.
- **How far it scales.** Simulated with S = 1, M = 2, L = 4 units of work: 2 workers are busy 100 % of the time, 4 workers 96 %, 6 workers 92 %, 8 workers 88 %. Beyond about 12 the longest chain decides (38 of 343 units), not the number of agents. The narrow spot is FND-02 to FND-04; meanwhile the experiments, the check command, the Android skeleton and the mockups can run.

## tri facts, tested with 0.1.1 on 2026-12-24

Every machine needs tri 0.1.1 or later (`tri --version`). With 0.1.0, features block their own tasks, only the last `--resources` counts, and a Git hook in a linked worktree can break the main checkout.

| Behaviour | What to do |
|---|---|
| Two overlapping claims: exactly one wins (6 agents racing, 1 winner). Different paths all succeed | Nothing, this is the point |
| A feature and its own tasks may hold the same paths. Everyone else is kept out | Name the feature with `--feature` when claiming a task by hand |
| `--depends-on` is stored but **not enforced** | Use `plan.py claim`; it refuses while a dependency is open |
| A task released as merged can be claimed again | `plan.py claim` refuses finished tasks |
| Lock tokens are plain text on `tri/state` | Keep the repository private, or treat locks as advisory |
| Tokens are shown once, at claim | `plan.py` saves them in `.tri/.local/claims/` |
| `tri update` overwrites `.tri/workflow.ts` and `tri-validate.yml` | Do not edit them by hand |
| `tri configure --from-json` keeps the revision number of the file | Raise `revision` in the file yourself |

Exit codes: 0 ok · 3 configuration · 4 wrong files changed · 5 already taken · 6 wrong token · 7 remote unreachable. Never treat 7 as success.

## Special tasks

### Changing a contract

`CCR-<n>`: the one task type that may touch `crates/au-contracts/` after FND-03. Additive only, owner approves, merged before anything that needs it.

```powershell
tri claim --kind task --id CCR-1 --owner <you> --env <machine> --resources crates/au-contracts/src/audio.rs plan/contracts/03-audio.md
```

### Adding a dependency

`DEP-<n>`: claim `Cargo.toml`, `Cargo.lock` and the crate's `Cargo.toml`, add it, run `cargo deny check`, merge within minutes, release. Builders never add dependencies inside a card.

### Stuck or abandoned work

- An agent died: resume its session. Not resumable: `plan.py drop <ID> --reason "<why>"`, keep the branch, claim again later.
- Someone else holds the lock and is gone: only the owner decides. `tri transfer … --approved-by <owner>`. Never edit `tri/state` by hand.

### After FND-02

`commands` in `.tri/config.json` holds only the plan check, because there is no workspace yet. When FND-02 is merged, the coordinator sets build and lint there (the file is protected, so no builder can). Tests stay per card.

## Leading a lane

The coordinator of another machine can take a whole lane and hand out its cards:

```powershell
tri claim --kind feature --id F-AUD --owner <you> --env <machine>
```

## This PC

- Free on 2026-12-24 after a clean-up: C: 9 GB, **D: 38 GB**, E: 8 GB. Everything Aurestia builds goes to one target directory on D, next to the checkout (`../au-target`). FND-02 records its real size.
- Cargo, Gradle and Bun caches live on C: by default. `tools/enter.ps1` warns below 5 GB and prints the variables to move them (`CARGO_HOME`, `GRADLE_USER_HOME`).
- After every merge: `df -h /c /d /e`, then `cargo sweep --maxsize 15GB` on the shared target directory (one debug build of the UI alone is 3 GB; a smaller limit would build everything again and again).
- Windows, browser and Android builds run here. Linux, macOS and release builds run in GitHub Actions, started by hand ([quality](quality.md#checks-before-a-merge)).
