---
system: snes
component: "PAL boards / video timing"
question: "Did any retail PAL `SNSP-CPU-01` ship with PPU2 rev 1/2, and what is the dot layout of the 1368-clock PAL interlace odd-field scanline 311?"
impact: medium
impact_note: "PAL board-row completeness and PAL interlaced scanline timing."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1586 — PAL PPU2 revision population and interlace 1368-clock scanline 311 dot layout

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651 (D4)

## Question

Did any retail PAL `SNSP-CPU-01` motherboard ship with `S-PPU2` revision `1` or `2` (`2/1/1` or `2/1/2`) rather than `2/1/3`? On PAL boards in interlace mode (`$2133.0 = 1`), does odd-field (`$213F.7 = 1`) scanline `311` last `1368` master clocks, and if so, which dot(s) absorb the extra 4 master clocks?

## Why it matters

Determines whether additional PAL board rows beyond `2/1/3` are warranted under D4, and settles the scanline length divergence between Mesen2 and ares/bsnes for PAL interlaced video and H/V counter timing.

## What the references say

- ares (`ares/sfc/ppu/counter/inline.hpp:39-40,65-72`, pin `f14ca40`) and bsnes v115 restrict the `1360`-clock short scanline `240` to NTSC non-interlace odd fields and add a `1368`-clock scanline `311` on PAL interlace odd fields, explicitly noting that the dot-length distribution of the `1368`-clock line is unknown (`consensus` between ares and bsnes v115 on line length; `unknown` on dot layout).
- Mesen2 (`Core/SNES/SnesPpu.cpp:414,554-568`, pin `20ba206`) omits a region guard on the `1360`-clock scanline `240` check (shortening PAL non-interlace odd scanline `240` as well) and omits the PAL `1368`-clock interlace line (`single-source (Mesen2)`).
- Retail PAL board surveys confirm `2/1/3` on `SNSP-CPU-01`, `SNSP-CPU-02`, and `SNSP-CPU-1CHIP-01/02`, with no confirmed `1/1/1` or `2/1/1` PAL specimens.

## How it could be settled

Run a ca65 scanline-length and `$213C`/`$213D` dot-timing probe in non-interlace and interlace modes on a retail `SNSP-CPU-01` or `SNSP-CPU-02` console, and log `$4210`/`$213E`/`$213F` across early PAL units.

## Current implementation choice

List `2/1/3` PAL board rows only (`pal-3chip-213`, `pal-3chip-213-32040`, `pal-1chip-213`). Keep PAL non-interlace scanlines at `1364` master clocks (`312` lines/field) and record the Mesen2 vs ares/bsnes divergence on PAL line `240` and PAL interlace line `311` for S-SNES-PPU (#808) and the family ADR (#869).
