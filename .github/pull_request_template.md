## What this changes

Closes #

<!-- Every pull request has to close an issue — CI checks it. Open one first if it doesn't exist
     yet, so the discussion happens before the work. Then one or two sentences here. -->

## Why

<!-- What problem it solves. Skip if it's obvious from the title. -->

## Checks

- [ ] `pnpm lint`, `pnpm typecheck` and `pnpm test` pass
- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass
- [ ] Schema change? A new migration in `crates/thoda-store/migrations/` — never an edit to one that shipped
- [ ] Changed a Rust command or event? `app/bindings.ts` is regenerated and committed
- [ ] Touches how mail HTML is rendered, credentials, or the updater? Say so here — those get a closer read

## AI assistance

See [CONTRIBUTING.md](../CONTRIBUTING.md#ai-assistance). Disclosure is not held against you: it tells
the reviewer where to look hardest.

- [ ] No AI tool was used
- [ ] An AI tool was used — which one, and roughly how much of the change:

<!-- e.g. "an AI assistant wrote the first draft of the threading change, I rewrote the tests" -->
