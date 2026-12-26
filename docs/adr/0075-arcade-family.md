<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0075 — Arcade family and board drivers

- Status: Accepted, 2026-12-26, by the architecture guardian under the owner's delegation
- Date: 2026-12-26
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [family declarations](0064-family-declaration.md), [controls](0065-controls-pointers-and-vibration.md), [content](0066-content-identity-and-media-list.md), [save media](0070-save-media.md), [Game.com](0052-gamecom-family.md), [clean-room policy](../process/CLEAN-ROOM.md)

## Context

A cabinet can share processors with other boards while having its own clock,
wiring, controls, screen rotation and ROM layout. A game can share most of
its ROMs with another release. Neither distinction calls for another system
in the library. Existing MAME libraries must work in place as drivers arrive.

## Decision

### 1. Registration and layers

One declaration at each layer of ADR-0064 gives the player **Arcade** in the
menu, library, pickers and settings. The variants are `Family::Arcade` and
`System::Arcade`, the mark is `ARC`, and the saved key and slug are `arcade`.
Family text belongs in `locales/<lang>/arcade.ftl`. Only arcade cabinets belong here. A home
derivative such as the CPS Changer
has its own console entry and can share hardware and the registry-driven
loader. A game selects a board by a stable driver key. A clone is another game on a driver.

- `crates/top-arcade` (family) owns the kernel-free set declarations,
  dependency resolution, region assembly, cabinet, DIP, video and NVRAM data.
- `crates/top-machine-arcade` (machine) selects a driver once for each run
  interval by matching the closed `ArcadeMachine` enum. It owns the kernel
  composition and state adapters. The facade exports it as `top_systems::arcade`.
- Add a small or medium board in `crates/top-machine-arcade/src/drivers/<board>.rs`,
  register its games in `drivers/mod.rs` and add a board ID and dispatch arm.
  A large hardware family can live in `crates/top-arcade-<board>` (family).
  The machine joins the two family crates. Neither needs an edge to the other.
  Reuse chip crates such as `top-m68000`, `top-z80`, `top-6502` and
  `top-ym2151`. No per-chip trait object is needed on the run path.

### 2. Time and state

Append `DomainId::Arcade = 28` in `crates/top-time/src/lib.rs`. One edge
is a tick on the selected driver's rational grid. A shared tag permits
the codecs to record it. Times on different cabinets have no ordering.
A driver owns its clock ratios, screen geometry and behaviour epoch.
Changing the timing of one board bumps only that board's epoch.

Machine tag `ARCD` identifies the assembly. At path `[0,0,0,0]`, `ARC0`
binds the numeric board ID, tick and DIP bank. At `[1,0,0,0]` the selected
driver owns its state, initially `ARCT` for `test_board` (ID 1). Reserve
higher first bytes for that board's chip instances in path order. Only
active instances belong to a machine. Each new driver takes unique four-byte
tags, for example prefixes `AC1` or `AC2` plus a unit byte, or `AS16`.
Append each layout and version to `schemas/arcade.lock`. Shared chip tags
remain in `schemas/shared.lock`. Extend the standalone identity witnesses in
`crates/top-systems/tests/standalone_ids/arcade.rs`.

The fingerprint binds machine, board, epoch, clock, resource table, DIP
selection and assembled content digest. Battery contents are mutable state.
A different archive arrangement of identical regions has the same identity.

### 3. Media contract

Use MAME file and naming conventions as an interoperability target. Keep
only declarations and hashes for real sets. Never commit media, extracted
assets or dumps. Use synthetic data for tests. The host resolves these forms
without conversion, using ZIP, 7z or a directory named for the set.

- A merged parent can hold clone members in subfolders or alongside the
  parent. Default to the parent. Select a clone with `arcade_set`.
- A split clone can draw from its own container and the parent's. Resolve
  required BIOS and device containers alongside the game or in the configured
  firmware folder. A non-merged set can supply everything itself.
- Resolve dependencies before dependents. Replace inherited loads at the
  same region, base and lane as a unit, including continuations. Match exact
  length, SHA-1 and CRC32 across member names. Keep the expected filename for
  diagnostics. Missing optional members and undumped parts leave erased
  bytes. Known bad dumps still require the declared hashes. Keys and factory
  NVRAM are regions. A sample-set name reserves a future sound pack under
  `samples/<set>.zip`.

A defaulted whole-set hook on `FamilyRuntime` gives a family the original
source before a host selects a single archive member. The default declines
the source, preserving cartridge detection. A recognized set returns ordinary
`Content` with stable roles and hashes for its verified members. A recognized
but incomplete set returns a typed error. Library scans also recognize the
set before listing individual members. This keeps `Medium::Bytes` and
`Launch::Family` as the existing handoff to `prepare`.

An explicit Arcade launch of a Neo Geo MAME set uses the existing Neo Geo
importer, session and runtime in MVS mode with cabinet firmware and controls.
The ordinary Neo Geo entry retains its own detection, board settings and saves.
Neither Arcade core crate acquires a Neo Geo dependency. The Arcade entry
uses an MV-1F with the fixed RTC seed and a separate cabinet and card under
`saves/arcade/mvs/`. It loads a verified MVS BIOS, SM1, S-FIX and zoom
table from `neogeo.zip` beside the game or in the BIOS folder. Stock BIOS
images take priority in catalogue order. The existing Neo Geo importer
determines which sets can run. Arcade MVS games share that cabinet and
card. JAMMA buttons 1–4 drive its four action lines. Buttons 5–6 and
Tilt have no equivalent in the MVS session and are ignored.

For each declared disk search the ROM root in order, first
`<set>/<name>.chd`, then `<parent>/<name>.chd` for a clone, then
`<name>.chd`. Check the CHD header SHA-1 with the host reader used in
`crates/top-content/src/disc/chd.rs`. This checks the declared identity,
without auditing every hunk. The in-memory importer in
`crates/top-disc/src/chd.rs` currently handles uncompressed GD-ROMs.
Extend it for disk-bearing boards when needed. A first HDD board will need
HDD metadata and a per-game writable `.dif` overlay under ADR-0070. Open
original CHDs read-only, even for a writable declaration.

### 4. First milestone and limits

The project-defined `test_board` needs no external ROM. It emits 48,000
stereo samples per second on a 48,000 Hz grid, a 500 Hz square wave and
one 320 × 224 upright picture per 800 samples. There is no blanking.
Two players move markers over bars. A single DIP bank selects test mode
and coinage. A 256-byte battery stores coin counters across reset. The
specification in `crates/top-machine-arcade/src/drivers/test_board.rs`
defines the controls. This device makes no claims about physical hardware.

To run the synthetic board, write the exact ASCII line
`TopEmu Arcade test_board` followed by one LF to a file ending in `.arc`.
Open it directly, inside a ZIP or 7z archive, or in a folder named
`test_board`. Its bytes are the primary medium in each case.

New hardware drivers,
sample playback, disk I/O and commercial library compatibility remain
**UNVERIFIED**. Each hardware driver needs its own cited specification and
tests under the clean-room policy.
