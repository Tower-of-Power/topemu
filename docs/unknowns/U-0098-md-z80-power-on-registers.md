---
system: md
component: "Z80 power-on state"
question: "What do Z80 registers other than AF and SP contain at power-on?"
impact: low
impact_note: "the 68000 holds the Z80 in reset across startup"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0098 — Z80 power-on register values beyond AF and SP

- System: `md`
- Component: Z80 power-on state
- Impact: **low** — the 68000 holds the Z80 in reset across startup; record only
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

After power-on, and distinct from the RESET pin, `AF` and `SP` are `$FFFF`. What do the other Z80 registers contain, and do they depend on the die and on how long power was off?

## Why it matters

Mega Drive software does not observe a bare power-on Z80: the 68000 holds it in reset, loads its RAM, and releases it, and sound drivers set their own `SP`. The values are still part of the power-on contract. Leaving them as an accident of whichever core was copied first hides an arbitrary choice. Work RAM, VRAM, and the sprite table at power-on are [U-0010](U-0010-md-power-on-undefined-state.md), not this entry.

## What the references say

- **crates/top-z80/src/state.rs §1.2, claim A-02, §20 D-11** — Sean Young §2.4, reporting Matt's hardware research: `AF` and `SP` power up as `$FFFF`, and every other register is undefined (chip and power-off time). Confidence: `hw-measured` for `AF`/`SP`. The rest is `unknown`.
- **Same section** — ares `Z80::power()` (`1875ec6:ares/component/processor/z80/z80.cpp:20-41`) sets `AF` and `SP` to `$FFFF` and the other registers to 0. jgenesis fills every byte register with `$FF`. Genesis Plus GX (MAME lineage) leaves most registers untouched at reset and zeros the context at init. Confidence: those are core choices, not measurements.

## How it could be settled

No cartridge ROM can see the Z80's registers at the moment power becomes valid, because the 68000 has not released RESET yet and the Z80 has not executed anything that could store them. Settlement is a socketed-CPU rig: power the chip, release its reset without a program load, and read the register file out. Until that exists, the choice stays explicitly arbitrary.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-z80/src/lib.rs` §1.2): `AF=$FFFF`, `SP=$FFFF`, all other registers `$0000`. An implementation may instead fill the others with `$FF` bytes if it does so consistently and documents the choice. The reset-pin state, not this fill, is what Mega Drive software observes.
