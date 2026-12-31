# AGENTS.md

- `apps/murmur-windows`: Tauri 2 app, its own cargo workspace. `cd apps/murmur-windows && cargo test`; its UI: `npm --prefix ui test`.
- `apps/murmur-android`: Kotlin app. `cd apps/murmur-android && ./gradlew testDebugUnitTest` (`ANDROID_HOME` set).
- `crates/`: the Rust core, router and server both apps share. `cargo test -p <crate>`; flags for the whole workspace: `PROJECT_CONTEXT.md`, How to verify.
- Decisions: `tools/decisions.py D45`, `… <word>` or `… <path>` finds the rows of `docs/DECISIONS.md` and what changed them. Don't read that file whole (600 KB).
- Words: `GLOSSARY.md`. Rules for code, docs and UI copy: `CODING_STANDARDS.md`.

## Agent skills

### Issue tracker

Work items live as tasks in the TickTick list "Murmur", reached through the TickTick MCP tools; code and PRs stay on GitHub. Copy argument shapes from `docs/agents/issue-tracker.md` §Call shapes before any TickTick write: casing and wrapping differ per tool.

### Triage labels

The five default triage roles plus `bug` / `enhancement`, as TickTick tags of the same names. See `docs/agents/triage-labels.md`.

### Domain docs

One `GLOSSARY.md`; decisions are rows of `docs/DECISIONS.md` (no ADR files). See `docs/agents/domain.md`.
