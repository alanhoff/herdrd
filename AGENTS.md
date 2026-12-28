# AEL only

Use AEL (Agentic Engineering Language) exclusively for all software planning,
engineering reasoning, decisions, and specifications in this repository.

- Start from the relevant entities in `.ael/` and describe planned changes in
  AEL before implementation.
- Record requirements, constraints, architecture, and behavior as typed AEL
  entities. Capture decisions with their rationale, assumptions, tradeoffs,
  and rejected alternatives.
- Do not maintain separate plans, design documents, decision records, or
  specifications. Outside AEL, reference entity IDs instead of duplicating them.

## Scoped tests

- Run only the tests for the behavior you changed, not the full suite. Prefer
  one exact case; don't repeat coverage or run overlapping labs.
- Rust: `cargo test --locked <test-name>`. Chromium:
  `npm --prefix e2e test -- --grep 'peer PTY'` or
  `npm --prefix e2e test -- files.spec.ts:<line>`. Use `--list` to see the
  selection. With no selector, the browser command runs only smoke cases.
- Test on the current development host only. Cross-OS builds and test
  matrices belong in CI/CD. Stop the lab and remove its temporary files.
