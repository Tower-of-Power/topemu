---
system: md
component: "SVP VDP-DMA source"
question: "What does the first DMA beat from SVP ROM/DRAM deliver, and does the delayed word persist across transfers and windows?"
impact: medium
impact_note: four models disagree on the first word
---
# U-0195 — SVP VDP-DMA source pipeline (first-beat delay)

- System: `md`
- Component: SVP gate array / VDP DMA source
- Impact: **medium** — retail software compensates with source + 2; the first destination word and edge cases differ between models
- Filed by: review R45 (opus-5.5), 2026-11-30, from the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) proposals
- Source keys: as in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When the VDP DMAs from SVP ROM or DRAM, what does the first destination word receive, and does a delayed-word latch persist across transfers? Does the delay apply to the ROM, linear DRAM, mirror and cell windows alike? What happens on a one-word transfer, a source wrap, or back-to-back and interrupted transfers?

## Why it matters

Four models give four different first-beat results. One-beat latency is the spec's baseline, but its initial-latch value and boundaries are guesses.

## What the references say

- **N §4** (`single-source`) — the game always programs source + 2, for ROM too.
- **A** ares@1875ec6 board 56–77,114–129 — swaps in a word latch on every cart read during DMA. The latch is zeroed only at power.
- **G** Genesis Plus GX@2499cd3 `vdp_ctrl.c`:886–896 — skips the first destination write and shortens the length by one for sources below `$400000`.
- **P** PicoDrive@91a378c `svp.c`:95–114 and **F** `SVP.vhd`:275–291 — rewind the source by one word (P for ROM and DRAM, F for DRAM only).

## How it could be settled

Fill the source with unique synthetic words and the VRAM destination with sentinels. Run DMAs of length 1 and 3 from ROM, linear DRAM, a mirror and both cell windows, back to back, then read VRAM back. A logic-analyser capture of the source beats separates latch timing from source rewind. Needs real SVP hardware.

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- One delayed-word latch, zero at power, persistent across transfers and warm reset. It is shared by ROM, linear DRAM and its mirrors, and only full-word VDP source reads advance it. Cell windows are excluded unless `dma_cells` is set. Test: `u0195_dma_stream_is_previous_word_with_persistent_shared_latch`.
