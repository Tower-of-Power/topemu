# Contributing to Tower of Power

Write issues, pull requests, code comments and documentation in English.
Follow the [clean-room policy](docs/process/CLEAN-ROOM.md). Research may use
existing emulators as evidence. Explain the hardware behaviour in your own
words, cite sources and state confidence. Implement from the spec and tests
without consulting reference source code. Keep research and implementation
separate for the component. Never copy or transliterate reference code.

Keep ROMs, BIOS files, disc images, extracted assets, dumps and other game data
out of commits, issues and pull requests. Identify external test media by hash.
Project-authored test ROM source and synthetic fixtures belong in the repository.

Before opening a pull request, run `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets -- -D warnings`, and the focused Cargo
tests for your changes. Include the commands and results in the pull request.
