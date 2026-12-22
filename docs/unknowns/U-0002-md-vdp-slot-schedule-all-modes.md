---
system: md
component: "MD VDP slots"
question: "What is the complete prose access-slot schedule of the 315-5313 VDP for H32/H40 switching mid-line, display disable mid-line, 128 KB VRAM mode, and..."
impact: high
impact_note: "every mid-line raster effect depends on it"
---
# U-0002 — Complete VDP access-slot schedule for every mode and edge case

- System: `md`
- Component: MD VDP slots
- Impact: **high** — every mid-line raster effect depends on it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What is the complete prose access-slot schedule of the 315-5313 VDP for H32/H40 switching mid-line, display disable mid-line, 128 KB VRAM mode, and Mode 4?

## Why it matters

Titan Overdrive / Overdrive 2 class raster effects, direct-colour DMA, and any homebrew doing mid-line register or palette changes are defined by these slots. Emulators that approximate slots fail exactly here.

## What the references say

- **docs/research/docs-census.md, §12** — exists only as Kabuto hardware notes (partial, `hw-measured`), SpritesMind threads, SEGAChips gate traces and Nuked-MD code; no complete written spec (`partial`).
- **docs/research/emulator-census.md, §3.2 item 9** — Nuked-MD and BlastEm model slot-level VRAM access, FIFO stalls and CRAM-dot positions; jgenesis overscan CRAM dots still desync (`jgenesis reference 681`), Genesis Plus GX omits 68K bus refresh delays (`reference 407`), clownmdemu/MAME/PicoDrive are scanline-based (`hw-measured` vs approximations).
- **docs/research/test-rom-census.md, §2.1** — Nemesis VDP FIFO Testing is the ground-truth suite; direct-colour DMA has only hardware captures, no packaged golden (`hw-measured` via captures).
- **crates/top-vdp/src/lib.rs, Mode 4, and docs/research/reviews/spec-vdp-review-muse.md** (added 2026-11-29) — Kabuto's Mode 4 slot string is explicitly incomplete (runs marked unknown). The review left Mode 4 beyond that sketch as this entry. Two additions the sketch does not cover: whether a DMA armed before the Mode 4 switch still runs (Kabuto did not test; `unknown`), and the mid-line `$0C` toggle and display-off sprite-loss cases the review checked only for consistency. The inactive-line sixth refresh is a separate count, [U-0114](U-0114-md-vdp-inactive-line-sixth-refresh.md). FIFO pop delay and DMA preload are [U-0102](U-0102-md-vdp-fifo-and-dma-startup-delay.md).
- **crates/top-vdp/src/lib.rs, "Which lines use which column" row 4** (added 2026-11-30) — The first line of vertical blank is neither the full active schedule nor the full inactive schedule: Kabuto measured only four pattern fetches on the line after the last active line, before the prefetch for line 511 resets the sprite index. Its slot list is `unknown`, and its DMA budget is not the 18-slot active budget. No core's inactive map is claimed for this line specifically. Confidence: the four-fetch observation is `hw-measured` (Kabuto); the full slot list is `unknown`.
- **Nuked-MD sim, 2026-11-30 (VDP-Q; `crates/top-vdp/src/lib.rs` § Slot schedule, *Where the schedule switches*)** — **settles the first-line-of-blank row and the `0x1FE`/`0x1FF` transition for NTSC V28, H40 and H32, on the die model.** The active/inactive choice changes at internal H `0x14F` (H40) or `0x10F` (H32), which is slot 179 or 147. So the last active row keeps the active column through slot 178 (146), including the four sprite-pattern fetches at slots 175–178 (143–146) that Kabuto counted, and turns inactive from there. The `0x1FE` row is inactive through slot 178 (146) and active from 179 (147), and runs the line-511 burst with stale phase-2 data. The same trace confirms the six/five inactive refreshes and gives the H32 external-slot X column, which differs from Kabuto's H32 string at E14 ([U-0301](U-0301-md-vdp-h32-burst-external-slot.md)). `hw-measured` by die analysis; console confirmation is [U-0303](U-0303-md-vdp-die-model-console-confirmation.md). Still open here: mid-line H32/H40 and display-enable changes, 128 KiB fetches, Mode 4, V30/PAL first-blank rows (not simulated, expected to be the same).

## How it could be settled

Self-measuring ROM (E1.7): for each mode/edge case, issue timed VDP accesses at swept slot offsets, record FIFO/DMA/status outcomes via the HV counter into save RAM. Cross-check against Nemesis VDP FIFO Testing on console and against Nuked-MD gate traces. Mode 4 adds a run that arms a DMA, switches mode, and records whether the DMA finished. The first line of vertical blank adds a run that sweeps accesses across that line and records which slots accept them, separately from the deep-blank lines. Owner action: archive the fragile SpritesMind slot-timing threads listed in docs-census §8 before link rot.

## Current implementation choice

Stable Mode 5 uses the VDP-Q slot tables (`crates/top-vdp/src/slots.rs`), including the first blank line and line-511 prefetch. The PBC profile uses the measured active-line blocks with the phase, blank refreshes and schedule switch listed under *Slot schedule* in `crates/top-vdp/src/ports/pbc.rs`, which replaced [HACK-0012](../hacks/HACK-0012-md-pbc-mode4-slot-phase.md). Console confirmation of the parts that rest on the die model is in [U-0503](U-0503-pbc-bus-timing.md).

Native word-port software uses the Mode 4 slot schedule, counters and port rules of `crates/top-vdp/src/mode4.rs` (section *Native 68000 session*), including when R12 retains H40. That model replaced [HACK-0013](../hacks/HACK-0013-native-md-mode4-timing.md). The order of the active-line blocks has a Genesis capture (`hw-measured`). The absolute phase, the V step and the way a queued write or running DMA crosses the switch are `single-source` readings of a die netlist. No console trace covers a native mode switch. Sweep both M5 edges at marked HV positions, fill CRAM with separately identifiable bits before switching, and compare the RGB and bus traces with and without queued transfers. Track the measurement in reference 514.
