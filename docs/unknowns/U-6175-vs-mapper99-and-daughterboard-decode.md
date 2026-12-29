---
system: arcade
component: "Vs. Mapper 99 Gumshoe PRG switch and daughterboard RAM"
question: "How does Vs. Gumshoe $4016.2 PRG banking align with OUT2 latching, and do all Vs. daughterboards expose the 2 KiB onboard $6000-$7FFF RAM identically?"
impact: medium
impact_note: "Vs. Gumshoe bank switch timing and $6000-$7FFF RAM visibility on mapper daughterboards"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6175 — Vs. Mapper 99 Gumshoe PRG switch and daughterboard $6000–$7FFF decode

## Question

1. On *Vs. Gumshoe* (Mapper 99 with 40 KiB PRG-ROM), does toggling `$4016`
   bit 2 (`OUT2`) switch the `$8000–$9FFF` PRG bank at the `RP2A03` `OUT2`
   get-to-put latch edge (matching CHR bank switching), and does a write to
   `$4016` while executing code inside `$8000–$9FFF` switch cleanly between
   consecutive instruction fetches?
2. When a third-party mapper daughterboard (`Sunsoft-3`, `VRC1`/Mapper 151,
   `Namco 108`/Mapper 206, `MMC1`, `MMC3`) plugs into the Vs. mainboard, does
   the mainboard's 2 KiB `$6000–$7FFF` RAM remain mirrored 4× unconditionally,
   or do any daughterboards disable/replace it with 8 KiB PRG-RAM?

## Why it matters

*Vs. Gumshoe* is the sole 40 KiB PRG Mapper 99 title and can execute bank
switches tightly coupled to NMI/IRQ handlers. Meanwhile, TopEmu's retail
`Sunsoft-3` (`crates/top-cart/src/nes/tier2/sunsoft3.rs:78`) leaves
`$6000–$7FFF` open bus on Famicom cartridges, whereas Vs. motherboards supply
onboard 2 KiB RAM there.

## What the references say

NESdev (`N4`), MAME (`M1`), and Mesen2 (`E1`) agree (`consensus`) that
*Vs. Gumshoe* switches `$8000–$9FFF` via `$4016.2` and that Vs. mainboards map
2 KiB RAM across `$6000–$7FFF`. Exact sub-cycle `OUT2` switch timing during
instruction fetch and daughterboard `/CE` interaction with onboard `$6000` RAM
are not hardware-measured (`single-source`).

## How it could be settled

Inspect the *Vs. Gumshoe* EPROM jumper wiring and Vs. daughterboard pinouts
(`S1`), and verify `OUT2` propagation delay on a logic analyser against `M2`.

## Current implementation choice

No driver yet. Plan updates *Vs. Gumshoe*'s `$8000–$9FFF` bank on the same
`RP2A03` `OUT2` latch edge as CHR banking, and exposes the 2 KiB mirrored
mainboard RAM at `$6000–$7FFF` underneath Vs. daughterboards unless a board
explicitly overrides `$6000–$7FFF`.
