# Contributing to TopEmu

Write issues, pull requests, code comments and documentation in English.
Follow the [clean-room policy](docs/process/CLEAN-ROOM.md). Any source may be
read to learn, existing emulators included, and whoever reads it may also
implement the component. Explain the hardware behaviour in your own words, cite
sources and state confidence, then implement from the spec and tests. Never
copy or transliterate reference code.

[Why TopEmu exists](docs/VISION.md) says what the project is for. Two policies
follow from it. A workaround for a mechanism we do not understand yet is a
[registered hack](docs/process/HACKS.md). Anything that trades the exact model
for speed is a [fast path](docs/process/FAST-PATHS.md), written after the model
and checked against it.

Keep ROMs, BIOS files, disc images, extracted assets, dumps and other game data
out of commits, issues and pull requests. Identify external test media by hash.
Project-authored test ROM source and synthetic fixtures belong in the repository.

Before you push, run `cargo fmt --all -- --check` and the focused Cargo tests
that help you. GitHub Actions then checks the pull request: formatting, lints,
Clippy and all tests on Linux. It merges when those checks are green on its
merge with `main`. [The merge gate](docs/process/MERGE-GATE.md) says what runs,
what a change to text skips and what to do with a failing test. Include in the
pull request the result of any test you ran that the checks cannot run, such as
one that needs external media.

## Architecture decisions

A change to a contract that several crates or families rely on needs an
architecture decision record. See [docs/adr/README.md](docs/adr/README.md) for
when to write one, its statuses and numbering, and how to amend an accepted
one. Start from [the template](docs/adr/TEMPLATE.md).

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

## Registering family, chip, library and os crates

A new folder under `crates/` or `apps/` with a `Cargo.toml` is a workspace
member as soon as it exists. Do not add it to `members` in the root
`Cargo.toml`. Commit the `Cargo.lock` entry that Cargo writes for it. A crate
that must stay out of the workspace, for example because it does not compile
yet, goes into the sorted `exclude` list there and leaves the list when it
joins. Only a crate under `tools/` needs its own line in `members`. A folder
under `crates/` or `apps/` with no `Cargo.toml` makes every Cargo command fail:
remove what an old branch left behind.

At the end of the new crate's `Cargo.toml`, add `[package.metadata.top-arch]`
with `layer = "family"`, `layer = "chip"`, `layer = "library"` or
`layer = "os"`. The optional `deps` list names
allowed workspace edges beyond the foundation. A family may name only
foundation crates, libraries, chip crates and `top-audio`, and never
`top-core`, `top-session`, `top-runtime`, `top-ui`, `top-host-api` or
another family in `deps`. Use the optional `foundation` list if the family needs fewer
than the default four foundation crates. Chips, libraries and os crates may name
only foundation crates and libraries in `deps`.

A library is shared, pure code below the chips: data formats, parsers,
decoders, arithmetic. It owns no clock or time domain, implements no bus,
takes no observer or tap, and names no chip, family or machine. It may define
plain state types that a chip embeds in its own saved state. A chip that uses
one lists it: `deps = ["top-disc"]`. A chip never depends on another chip,
even one it physically contains: the family composes the two, or the shared
part moves into a library.

`top-families` is the exception: it holds names and other data about systems,
and no behaviour. It depends on no workspace crate. No crate of the core layer (a
chip, library, family, os or machine crate) depends on it, except `top-cart`. A new console adds one file under
`crates/top-families/src/family/`. The header of that crate says what the file
holds.

An os crate is a re-implemented operating environment, such as BREW on the
Zeebo. It is part of the core, so every core-layer source rule applies to it. It
never names a chip, a family or a machine: what it needs from the hardware is a
set of traits that it defines and the machine implements. A chip, a library and
a family never name an os crate. A machine may. An os crate may name another os
crate only when its own declaration lists it, with the key a family uses:
`contains = ["top-<os>"]`. The list takes only other os crates and cannot form a
cycle.

Lint rows that are not a layer declaration (a `dyn` site, a debugger observer,
an island cell, the edges of a crate outside these layers) go in
`tools/arch_lint.d/<family>.toml` or `tools/arch_lint.d/<crate>.toml`, never in
`tools/arch_lint.py`. The header of that script lists the tables.

A family crate may also carry `contains = ["top-<family>"]`, which allows an
edge to another family crate. It states physical containment: the console has
that family's hardware inside it, as the Atari 7800 has the Atari 2600's. It
is not a way to share convenient code, and containment cannot form a cycle.
Adding an entry needs the architecture guardian's agreement in the pull request.

CD media types (`CdMedia`, `FrameSource`, `MediaFault`, disc layout, sector
evidence, Mode 1 error correction and ISO 9660 discovery) live in `top-disc`,
a library crate. Chip, family and machine crates name it directly; `top-core`
re-exports the same types.

## Machine assemblies and consumer imports

A `top-machine-<family>` crate declares `layer = "machine"` under
`[package.metadata.top-arch]`. Use `deps` to name the kernel (`top-core`)
and any hardware dependencies beyond the default foundation. Machines may
name library, chip, family and os crates, and `top-audio`.

Every crate above the machine layer (session, runtime, UI, app, content,
front-ends and tools) depends on the assembly facade `top-systems`, never on
`top-core` directly. Use the Cargo dependency alias below, also for
dev-dependencies (from `apps/` and `tools/` the path is
`../../crates/top-systems`). The key preserves Rust imports such as `top_core::System` and
feature references such as `top-core/identify`. A new `top-core` feature that a
consumer enables needs a forwarding line in `crates/top-systems/Cargo.toml`.
`tools/arch_lint.py` rejects a direct `top-core` edge.

```toml
top-core = { package = "top-systems", path = "../top-systems" }
```

## Adding a console to the desktop

A console that the desktop starts is a set of files with one name, `<slug>.rs`.
Build scripts collect them, so there is no list of modules to edit
([ADR-0064](docs/adr/0064-family-declaration.md) §7):

- `crates/top-families/src/family/<slug>.rs`: its names and other data.
  Its key also goes in `crates/top-families/database-systems.txt`, after the
  [games repository](https://github.com/Tower-of-Power/games) publishes an empty
  file for it.
- `crates/top-runtime/src/family/<slug>.rs`: `pub static RUNTIME: &dyn
  FamilyRuntime`, with its ports, saves, options, firmware search and start. The
  `RuntimeSession` of its session is in the same file.
- `apps/top-app/src/family/<slug>.rs`: `pub(crate) static DESKTOP: &dyn
  FamilyDesktop`, only if the console has settings pages, a line about its medium,
  slots or failure texts of its own.

A new console starts through `FamilyRuntime::prepare`, and answers `true` in
`FamilyRuntime::starts`. The desktop holds it as `Launch::Family`. Do not add a
variant to `Launch`, a file to `apps/top-app/src/launch/`, or an arm to
`headless.rs`, `load_error.rs` or `shading.rs` for it. If the traits lack
something it needs, add a method with a default to the trait. A failure goes up
as a `StartError`, and a missing image as `FirmwareFault::Missing` with its slot:
no text of `top-runtime` has a path of the player's.

`top-run`, `compat-sweep` and `top-bench` then run it with `--family <key>` and
`--bios-dir <folder>`. Its start is tested in `crates/top-runtime` and not in the
desktop.

`cargo fmt` does not see the collected files. Format them with
`rustfmt --edition 2024 <file>`; `tools/arch_lint.py` checks them.

## Family debugger extensions

Debugger methods and commands that belong to one system family, or to one chip
that several families share, go in that family's file,
`crates/top-host-api/src/debug/family/<fam>.rs`: methods on its extension trait
(`JagProbeExt`), commands in its command enum (`JagCommand`). Do not add them to
`Probe` or `WorkspaceCommand`. A session implements the trait and returns
`Some(self)` from its two accessors (`jag_ext`, `jag_ext_mut`); commands are sent
as `WorkspaceCommand::Family(FamilyCommand::Jag(..))`. Every current family is
already registered in `debug/family.rs`, so new work does not edit that table.

Extension methods have no default body unless the capability really varies
between that family's sessions. Shared capabilities (CPU, trace, CDL, search,
profiler) stay on `Probe`. The per-family methods already on `Probe` migrate
later, one family per pull request.

## Host events

A new `HostEventKind` variant takes the next free tag in
`crates/top-host-api/src/wire.rs` and a golden row in its tests; the crate does
not compile without the tag. Tags and their fields are append-only.

## Const conversions and masked indexing in chip crates

Keep the workspace lint levels and the Rust 1.85 MSRV. On the pinned
1.98.1 toolchain, Clippy accepts both examples below without attributes.
A minimal `no_std` check with `cast_lossless` and `missing_panics_doc` denied
flagged a non-const `u32 as u64` and a public function calling `unwrap()`,
but left the const widening and plain masked index alone.

```rust
const fn ticks(count: u32) -> u64 {
    count as u64 // From is unavailable in const functions on Rust 1.85.
}

const RAM_LEN: usize = 512;
const MASK: usize = RAM_LEN - 1;
const _: () = assert!(RAM_LEN.is_power_of_two());

pub fn read(ram: &[u8; RAM_LEN], address: usize) -> u8 {
    ram[address & MASK]
}
```

Prefer `From` outside const code. Keep the mask and array length tied
together, and test the last element and the first wrapped address. Document
real panic conditions in a `# Panics` section. For new code, reproduce a
warning under Cargo Clippy before adding an exception. If a proof still
escapes Clippy, put `#[expect(clippy::lint_name, reason = "...")]` on the
smallest item and state the proof. A stale expectation fails the warnings
gate. Revisit existing exceptions as their code changes.
