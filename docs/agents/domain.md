# Domain Docs

How the engineering skills use this repo's domain documentation.

## Before exploring

- **`GLOSSARY.md`** at the repo root: the project's words.
- **`docs/DECISIONS.md`**: the decision log, rows `D1`, `D2`, ... Don't read it whole (600 KB); look rows up:
  - `tools/decisions.py crates/murmur-tls`: titles of the decisions cited under a path
  - `tools/decisions.py webhook key`: titles of the rows with all these words
  - `tools/decisions.py D45`: the row, and which later rows changed it. "Changed by" is read from prose, so it is a hint: open the newer row.

Where a skill says ADR, it means a row here. There is no `docs/adr/`: a new hard-to-reverse decision is a new row with the next free number.

## Use the glossary's vocabulary

When your output names a domain concept (in an issue title, a refactor proposal, a hypothesis, a test name), use the term as defined in `GLOSSARY.md`. Don't drift to synonyms the glossary explicitly avoids.

If the concept you need isn't in the glossary yet, that's a signal: either you're inventing language the project doesn't use (reconsider) or there's a real gap (note it for `/domain-modeling`).

## Flag conflicts with a decision

If your output contradicts a decision, say so instead of silently overriding it:

> _Contradicts D123 (one Android build), but worth reopening because…_
