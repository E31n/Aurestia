# Running many agents with tri

tri hands out locks on file paths, stored on the `tri/state` branch of `origin`. `plan.py` knows the task graph. Together: any number of agents can ask "what can I do now?" and never collide.

## The loop

```powershell
python plan/tools/plan.py ready                                          # 1. what can start now
python plan/tools/plan.py claim AUD-01 --owner <you> --env <machine>     # 2. lock it (runs tri claim)
git worktree add ../au-wt/AUD-01 -b task/AUD-01 critical                 # 3. isolate it
python plan/tools/plan.py brief AUD-01 -o ../au-wt/briefs/AUD-01.md      # 4. one self-contained brief
#    … an agent does the work and commits on task/AUD-01 …
python plan/tools/plan.py verify AUD-01                                  # 5. tri validate: only its own files changed?
#    … review, run the card's tests, merge …
python plan/tools/plan.py done AUD-01                                    # 6. release as merged; dependents open up
git worktree remove ../au-wt/AUD-01
```

Step 6 unlocks every task that waited for this one. Run `ready` again and start the next batch.

## Who does what

| Role | Does | Never |
|---|---|---|
| **Controller** (one per machine, a Claude session) | Claims, creates worktrees and briefs, starts workers, verifies, reviews, merges, releases | Writes feature code while workers run |
| **Worker** (OMP, a T3 delegate, or a person) | One card in one worktree | Claims, merges, pushes, edits outside its card |
| **Reviewer** (a fresh Claude agent, cards with `review = "deep"`) | Reads the diff against the card and contracts | Reviews its own work |
| **Owner** | Approves cards with `gate = "owner"` | |

- Every controller claims through tri, so several machines can run at once.
- The owner's PC runs **two workers at a time** (memory limit). Another machine adds its own.

## Why this plan parallelises

- **Contracts first.** After FND-03 and FND-04, nobody waits for a real implementation: fakes exist for the engine, the audio backend, providers and the clock.
- **Disjoint paths.** `plan.py check` proves that any two tasks which could run together own different files.
- **No hot files.** FND-02 creates every crate, module folder, dependency and `Cargo.lock` entry up front. ENG-04 and UIX-01 write a stub for every later module, so a feature fills its own folder and is already connected.
- **How far it scales.** Simulated with S = 1, M = 2, L = 4 units of work: 2 workers are busy 100 % of the time, 4 workers 96 %, 6 workers 92 %, 8 workers 88 %. Beyond about 12 the longest chain decides (38 of 343 units), not the number of agents. The narrow spot is FND-02 to FND-04; meanwhile the experiments, the check command, the Android skeleton and the mockups can run.

## tri facts, tested with 0.1.0 on 2026-12-24

Rows marked **0.1.1** are fixed in that version (pull request 2 in `tri-orchestrator`, open on 2026-12-24, not installed yet). What the table says also works with 0.1.1, so keep to it until every machine has it.

| Behaviour | What to do |
|---|---|
| Two overlapping claims: exactly one wins (6 agents racing, 1 winner). Different paths all succeed | Nothing, this is the point |
| **0.1.1** · A **feature** claim blocks its **own tasks** when their paths overlap (exit 5) | Claim features **without** `--resources` |
| `--depends-on` is stored but **not enforced** | Use `plan.py claim`; it refuses while a dependency is open |
| A task released as merged can be claimed again | `plan.py claim` refuses finished tasks |
| **0.1.1** · Only the **last** `--resources` flag counts | Pass all paths after one flag. tri's own `tri-feature` workflow repeats the flag, so it locks only the last path; do not use it with more than one |
| **0.1.1** · SHA-256 repository on a machine without `init.defaultObjectFormat=sha256`: claims fail with a misleading "network error" (exit 7) | `plan.py` sets `GIT_DEFAULT_HASH=sha256`. For raw `tri` commands export it yourself |
| Lock tokens are plain text on `tri/state` | Keep the repository private, or treat locks as advisory |
| **0.1.1** · `tri update` and `tri init --update` rewrite `.github/workflows/tri-validate.yml`: automatic runs on `main, master` with `actions/checkout@v4`, which cannot fetch a SHA-256 repository. We want hand-started runs only | Restore our version with `git checkout -- .github/workflows/tri-validate.yml` |
| **0.1.1** · Called from a Git hook in a linked worktree, tri changes the main repository: `core.bare` becomes true, and Git refuses to work there | Never call tri from a hook. Repair: `git config core.bare false` |
| Tokens are shown once, at claim | `plan.py` saves them in `.tri/.local/claims/` (git-ignored) |

Exit codes: 0 ok · 3 configuration · 4 wrong files changed · 5 already taken · 6 wrong token · 7 remote unreachable. Never treat 7 as success.

## Starting a worker

**OMP** (the owner's default worker). Write the brief first, launch in a separate call:

```bash
omp -p --model opencode-go/deepseek-v4.1-flash --auto-approve --session-dir D:/Files/Projects/Aurestia/.omp/sessions/AUD-01 \
  --cwd D:/Files/Projects/au-wt/AUD-01 --max-time 90m @D:/Files/Projects/au-wt/briefs/AUD-01.md "Implement AUD-01" \
  < /dev/null > E:/Files/Projects/AutoCortex/.superpowers/sdd/logs/aurestia-AUD-01-A.log 2>&1
```

Run it in the background, always with `< /dev/null`. Check after about a minute that the log says "Working...". Add a row to [OMP_SESSIONS](OMP_SESSIONS.md) at launch and update it at the end. Resume with `--continue` and the same `--session-dir`.

**T3 Code.** `delegate_task` with `isolation: "worktree"`, base `critical`, the brief as the task, and the provider and model mapped to the card's `role` in `.tri/agents.json`. Set T3's "Worktree location" to `D:/Files/Projects/au-wt`: the default is on C:, which is full.

## Finishing a task

1. `plan.py verify <ID>` passes.
2. Run the card's **Verify** commands yourself, then `python tools/check.py` (from FND-05 on). Never trust pasted output.
3. Search the added lines for the red flags listed in [COMMON](COMMON.md#rules).
4. Read the public API, migrations and the tests. `review = "deep"`: start a fresh reviewer (Claude, effort xhigh) with the card, the contracts and the diff.
5. Problems go back to the same worker as a short list. Small ones you fix yourself on the task branch.
6. `gate = "owner"`: show the owner the result and wait for a yes. Then `done <ID> --approved-by <name>`.
7. In the main checkout: `git merge --no-ff task/<ID> -m "merge(<ID>): <title>"`. If `critical` moved since the branch started, run the card's tests again after merging.
8. `plan.py done <ID>`, remove the worktree, delete the branch, check `df -h`. Add the worker's proposed decisions and resolved `[verify]` marks to the plan.
9. Every fifth merge: full test suite.
10. Push: `git push origin critical`. The owner allowed this for every merge (ADR-23), so other machines see the new code. Never force, never push task branches. Workers never push.

## Special tasks

### Changing a contract

`CCR-<n>`: the one task type that may touch `crates/au-contracts/` after FND-03. Additive only, owner approves, merged before anything that needs it.

```powershell
tri claim --kind task --id CCR-1 --owner <you> --env <machine> --resources crates/au-contracts/src/audio.rs plan/contracts/03-audio.md
```

### Adding a dependency

`DEP-<n>`: claim `Cargo.toml`, `Cargo.lock` and the crate's `Cargo.toml`, add it, run `cargo deny check`, merge within minutes, release. Workers never add dependencies inside a feature task.

### Stuck or abandoned work

- Worker died: resume its session. Not resumable: `plan.py drop <ID> --reason "<why>"`, keep the branch, claim again later.
- Someone else holds the lock and is gone: only the owner decides. `tri transfer … --approved-by <owner>`. Never edit `tri/state` by hand.

### After FND-02

`commands` in `.tri/config.json` holds only the plan check, because there is no workspace yet. When FND-02 is merged, the controller sets build and lint there (the file is protected, so no worker can). Tests stay per card.

## Leading a lane

One controller can own a whole feature and hand out its cards. The claim has no paths:

```powershell
tri claim --kind feature --id F-AUD --owner <you> --env <machine>
```

## This PC

- Free on 2026-12-24 after a clean-up: C: 9 GB, **D: 38 GB**, E: 8 GB. Everything Aurestia builds goes to one target directory on D, next to the checkout (`../au-target`). FND-02 records its real size.
- Cargo, Gradle and Bun caches live on C: by default. `tools/enter.ps1` warns below 5 GB and prints the variables to move them (`CARGO_HOME`, `GRADLE_USER_HOME`).
- After every merge: `df -h /c /d /e`, then `cargo sweep --maxsize 6GB` on the shared target directory.
- Windows, browser and Android builds run here. Linux, macOS and release builds run in GitHub Actions, started by hand ([quality](quality.md#checks-before-a-merge)).
