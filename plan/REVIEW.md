# Reviewing a card

For all four agents, the builder too. Review **alone** first: do not look for other reviews, and do not take the builder's word for anything. Read the code and run it.

## Look at

| | Ask |
|---|---|
| The card | Is every line of it done, and nothing else? |
| Right | Edge cases, empty and broken input, failures halfway, old data, what worked before |
| Well built | Fits [architecture](architecture.md) and [contracts](contracts/README.md). Small, readable, nothing twice, no layer nobody needs |
| Fast enough | Time, memory, queries and network with 50 000 songs. [Budgets](quality.md#budgets) |
| Safe | Input is checked, secrets stay secret, no races, deadlocks or leaks, survives a crash in the middle |
| Fits together | The cards that will call this, the browser and Android builds, dependencies, settings |
| Proven | Do the tests fail without the change? What is not tested? |
| Honest | Docs say what the code does. Commits follow [COMMON](COMMON.md#commits) |

## How

- `git switch --detach task/<ID>` in your own worktree, then `git diff develop...HEAD`. Run the card's Verify commands.
- Try to break it. A finding with a failing test or a source line is worth ten guesses. Throwaway tests stay out of the branch.
- Change nothing on the branch. The builder fixes.

## Report

For each finding: how bad it is (**blocker**, **should fix**, **minor**), `file:line`, which input makes what go wrong, how you know, and what you propose. No findings: say what you tried.

End with what you did not check, and one line: `APPROVED <commit>` or `NOT APPROVED <commit>`.

- Any open blocker or "should fix" means not approved.
- In the discussion, defend a finding with evidence or withdraw it. Do not approve because the others did, and do not drop a point because you are alone with it.
