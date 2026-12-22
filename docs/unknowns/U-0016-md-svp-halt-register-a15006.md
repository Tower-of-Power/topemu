---
system: md
component: "SVP (SSP1601)"
question: "What does the SVP halt/control register at $A15006 do on real SSP1601 silicon: halt, restart, or status behaviour?"
impact: medium
impact_note: "SVP is in M2 scope (official library)"
---
# U-0016 — SVP halt register $A15006 semantics

- System: `md`
- Component: SVP (SSP1601)
- Impact: **medium** — SVP is in M2 scope (official library)
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does the SVP halt/control register at $A15006 do on real SSP1601 silicon: halt, restart, or status behaviour?

## Why it matters

SVP (Virtua Racing) is explicitly in scope. Detection is settled (silicon 'SV' at $1C8), but the halt register is unimplemented in ares and its hardware semantics are not specified, which blocks correct SVP power management and homebrew SVP use.

## What the references say

- **docs/research/emulator-census.md, §3.2 item 7** — Genesis Plus GX matches silicon detection ('SV' at $1C8, `hw-measured`/`consensus`); ares leaves $A15006 unimplemented (archived project notes `sega-mega-drive-svp.md:126-128`).
- **docs/research/emulator-census.md, §2.4/§2.1** — svpdev die decap and internal ROM disassembly are the silicon evidence base; ares SSP1601 core exists but halt behaviour is the gap.
- **SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs), verified in review R45 (2026-11-30)** — N §3 says retail software writes `$000A` before DRAM DMA and `$0000` afterwards ("possibly halts", `single-source`). jgenesis@c00da91 `svp.rs`:425–435 halts only on exactly `$000A`. MegaDrive_MiSTer@1b3f21f `SVP.vhd`:251–256 halts when the low nibble is `$A`. ares, PicoDrive and MAME ignore the write. svpdev Timings ties the SS pin to `$A15008`, not `$A15006`, as a conjecture. Readback, driven lanes and resume timing have no source. Related: [U-0196](U-0196-md-svp-reset-interrupts.md) (`$A15008`, SS).

## How it could be settled

Document route first: svpdev internal-ROM disassembly and SSP1601 datasheet for the halt path. Then a self-measuring SVP test ROM on a real Virtua Racing cartridge board (E1.7): exercise $A15006 writes, record DSP halt/restart timing in save RAM via the 68K side. Note: needs SVP cartridge hardware, not just a console.

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- Halt: a host word write of exactly `$000A` to `$A15006` stops the DSP at its next edge with the pipeline kept; any other value releases it (J). `Halt::LowNibble` (F) and `Halt::Ignore` (A/P/M) are options. Reads drive no lanes. RESET clears the halt latch. Test: `u0016_halt_register_models`.
