# Contributing to TopEmu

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

## Release-build and scheduler-instantiation budget

The desktop binary builds with `lto = "fat"` and `codegen-units = 1`, so extra
monomorphizations of the generic scheduler and chip loops multiply whole-program
link time and memory directly. New MD debug observers and collectors must route
through the non-generic `SharedObserver` multiplexer in
`crates/top-session/src/debug/access_observer.rs` (`ADR-0004` #8) without
modifying `Play` or adding new generic `Observer` instantiations of
`System::run_stoppable` / `System::run_with_output`, and per-feature telemetry
work must stay out of the generic scheduler body. Any pull request touching
`crates/top-session/src/debug*` or adding a new `Observer`/`Hooks` path that
raises the MD scheduler instantiation count above baseline or increases
`cargo build --release -p top-app --bin topemu` wall time or peak RSS by more
than 10% must measure and report before/after `/usr/bin/time -v` wall time,
peak RSS, and scheduler symbol counts in its description.
