---
system: md
component: "SVP reset / interrupts"
question: "What survives a reset, what triggers INT0/INT2, are raw EXT0 bits 12:10 interrupt enables, and what does `$A15008` do?"
impact: low
impact_note: "retail unused; medium for homebrew"
---
# U-0196 — SVP reset state, interrupts and `$A15008`

- System: `md`
- Component: SVP (SSP1601 + gate array)
- Impact: **low** for retail (interrupts unused), **medium** for homebrew that enables INT0–INT2
- Filed by: review R45 (opus-5.5), 2026-11-30, from the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) proposals
- Source keys: as in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What state survives a cold power-on and a warm reset (RAM, stack, port latches, PM descriptors)? What triggers INT0 and INT2, and on which edge is INT1 sampled? What are the interrupt priority, entry latency and stack behaviour? Are raw EXT0 write bits 12:10 per-interrupt enables? Can the host gate interrupts? What does `$A15008` do, and does it relate to the SS pin? Why does the SVP reportedly reset itself under continuous interrupts?

## Why it matters

HB recovers the boot path, but not the reset or interrupt hardware. The IROM writes header bits 12:10 into raw EXT0, which T says may be interrupt enables, so homebrew headers could change interrupt behaviour.

## What the references say

- **HB** svpdev Internal-ROM (`hw-measured` recovered code) — RESET vector `$FFFC` → `$FC08`. INT0–INT2 vector through IRAM `$03FA/$03FC/$03FE`. Boot writes `$E000 | (header word & $1C00)` to raw EXT0.
- **HI** svpdev Interrupts (`hw-measured` observations) — INT1 is synchronous with cartridge HSYNC (B14). INT2 is timing-related, maybe the 68000 clock (B19). IE clears on acceptance. The SVP "resets itself after a few seconds" of continuous interrupts.
- **T RG A.08.1** (final 2008, `single-source`) — raw r_8 writes form an external control register. Bits 12:10 are interrupt enables (unconfirmed).
- **N §3** — `$A15008`: software writes 0, 1, 0, "possibly causes an interrupt". **HT** — suggests SS is tied to `$A15008`.
- **S p. 3** (`official`) — RESB, SS (asynchronous single step) and INT0–INT2 pins.
- **A** ares@1875ec6 `instructions.cpp`:5–14, `ssp1601.cpp`:30–43 — routes reset through the interrupt path with IE forced on at power. Maps HBLANK to INT1.

## How it could be settled

Install distinct IRAM handlers for INT0–INT2 that log a counter and the ST/stack state to DRAM. Vary the header word at `$1CA` bits 12:10. Exercise `$A15008` writes and capture the INT pins and SS with a logic analyser. Compare cold power-on against /VRES reset. Needs real SVP hardware.

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- Reset: RESET vectors through `$FFFC` whatever IE says. Warm reset keeps RAM, IRAM, DRAM, mailbox, PM descriptors and the DMA latch, and clears IE, pending requests and halt. `retain_on_reset = false` zeros everything. Test: `u0196_reset_ignores_ie_and_warm_reset_retains_ram_and_latches`.
- Interrupts: taken at an instruction boundary with IE set, lowest-numbered pending line first. Entry takes one DSP clock, clears IE, pushes the return PC and loads the vector word at `$FFFD + n`. Test: `u0196_interrupt_vectors_ie_gate_and_lowest_line_first`.
- A raw EXT0 write replaces the status latch. Bits 12:10 are stored but not used as interrupt enables. `$A15008` has no effect. Test: `u0196_raw_ext0_write_replaces_status_latch`.
