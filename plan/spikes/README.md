# Spike reports

A spike answers one question with numbers. Its code is throwaway and lives in `spikes/<ID>/`, a standalone Cargo workspace that never joins the main one.

Each report is `plan/spikes/<ID>.md`:

- **Question** and **answer** (one line each).
- **Measured**: a table of what was measured, the target, the result, the machine.
- **Decision**: which ADR it confirms or replaces.
- **For the next task**: exact crate versions, flags, gotchas, code worth copying.
