# Rules for coding agents

Follow [CONTRIBUTING.md](CONTRIBUTING.md). In addition:

- Keep the GitHub Project status current for each issue you take on. Link the
  issue to the thread and move it to **In progress** when work starts. Move it
  to **In review** when the pull request is ready for review. Add
  `Closes #<number>` to the pull request that completes the issue so GitHub
  closes it on merge. Verify the status after each update and confirm **Done**
  if you handle the merge.
- Clean room: never copy or transliterate code from another emulator. Research
  produces specs in our own words with citations and a confidence level;
  implementation works from the spec and tests. See
  [docs/process/CLEAN-ROOM.md](docs/process/CLEAN-ROOM.md).
- Hardware specs live in the source that implements them, in the module
  header (`//!`): overview, register map, numbered quirks, known unknowns
  and references. Keep source `file:line` citations in the reference list.
- Hacks are allowed only when registered in
  [docs/process/HACKS.md](docs/process/HACKS.md).
- Model first, fast second ([docs/VISION.md](docs/VISION.md)). Anything that
  trades the exact model for speed, high-level emulation included, is a fast
  path and follows [docs/process/FAST-PATHS.md](docs/process/FAST-PATHS.md):
  derived from the model, guarded, tested against it, never keyed by title.
- When the behaviour is not known, record an unknown
  ([docs/unknowns/README.md](docs/unknowns/README.md)) instead of guessing:
  add only its `U-NNNN-<slug>.md` file, with the metadata header, numbered
  inside your plan's range. Never edit or regenerate the generated
  `docs/unknowns/INDEX.md`.
- Determinism: no wall-clock time, randomness or thread timing inside
  `top-core`.
- No ROM, BIOS, disc image, extracted asset or memory dump in commits, issues
  or pull requests. Refer to media by hash.
- Savestate identity is append-only. Bump the chunk version or epoch, append
  layouts to `schemas/<family>.lock` (a new shared chip gets its own
  `schemas/<crate>.lock`),
  and refresh `crates/top-systems/tests/standalone_ids/<family>.rs` for families
  whose identity tests already live there. Other families keep using
  `crates/top-core/tests/standalone_ids.rs`.
- The gate of a pull request is its own checks on GitHub Actions, green on the
  merge with `main`: [docs/process/MERGE-GATE.md](docs/process/MERGE-GATE.md).
  Before you push, run `cargo fmt --all -- --check` and the focused tests that
  help you. Do not build the workspace or `top-app` on a shared machine for the
  gate. A test that needs external media skips there: run it where the media is.
- New debugger methods and commands for one family go in
  `crates/top-host-api/src/debug/family/<fam>.rs`, not on `Probe` or
  `WorkspaceCommand` (see `CONTRIBUTING.md`, "Family debugger extensions").
- Keep build output and scratch files out of the repository tree.
- Write everything in English. The single exception is `locales/<lang>/`,
  which holds product text in that language (ADR-0023); everything else stays
  English. If you find nothing, say so and list what you inspected.
- Strings specific to one system family go in `locales/<lang>/<family>.ftl`
  (slug as in `schemas/<family>.lock`; no registration needed). The surface
  files (`shell.ftl`, `options.ftl`, ...) are for cross-system text only. After
  editing strings, run `tools/i18n/sync.py lock` and `tools/i18n/sync.py lint`
  (ADR-0023 §3).
