## Agent skills

### Issue tracker

Issues and specs are tracked in GitHub Issues (`nimaqalizadeh/TinyCaptions` via `gh`). See `docs/agents/issue-tracker.md`.

### Triage labels

Uses the default five-label triage vocabulary (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context repo (`GLOSSARY.md` and `docs/adr/` at the repo root). See `docs/agents/domain.md`.

### Checks, review & worktrees

- Run `just check` for the full guardrail (clippy `-D warnings`, frontend build/typecheck, Vitest, Cargo tests).
- Consult `CODING_STANDARDS.md` during code review.
- Create isolated worktrees with `just worktree <branch> <dir> [base]` so `node_modules` and bundled models are symlinked automatically.
