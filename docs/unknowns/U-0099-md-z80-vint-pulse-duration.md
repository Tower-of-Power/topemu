---
system: md
component: "Z80 interrupt timing"
question: "How long does the VDP hold the Z80 interrupt line: ~171.5 T, ~176 T, or Exodus's span?"
impact: medium
impact_note: "re-entry of a handler that returns inside the pulse"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0099 — How long the VDP holds the Z80 interrupt line

- System: `md`
- Component: Z80 interrupt timing
- Impact: **medium** — re-entry of a handler that returns inside the pulse, and tight VINT-timed code
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How long is the Z80 interrupt line held low (or high, whichever the board uses for assert) around vertical blank? The candidates on record are about 171.5 T-states, about 175.5–176.7 T-states, and Exodus's structural span from the F-flag point to the next V-counter increment. Whether a VDP register can suppress the line at all is [U-0096](U-0096-md-z80-int-masked-by-crates/top-vdp/src/lib.rs).

## Why it matters

The line is level-sensitive and there is no acknowledge cycle. A handler that returns with interrupts enabled before the line negates is re-entered in the same frame. A one-scanline figure (228 T, 3420 master clocks) was in an earlier draft, matched none of the assert/clear points, and is withdrawn. The difference between 171.5 T and 176 T is a few T-states, which is the whole margin of a short handler.

## What the references say

- **crates/top-z80/src/lib.rs §15.1, claim B-08, §20 D-13** — BlastEm uses a fixed pulse commented as a measured value, "~171.5 Z80 clocks" (`1935a96:genesis.c:33`, applied at `genesis.c:458,463`), which is 2,573 master clocks. Confidence: `hw-measured` as reported by that one source. The capture is not published with the code, so it is a single-source measurement.
- **Same sections** — Genesis Plus GX asserts at `vint_cycle` = 770 master clocks (H32) or 788 (H40) into the line (`2499cd3:core/vdp_ctrl.c:57-58`, `core/system.c:492-510`) and clears at end of line (`system.c:513-520`), which derives to about 175.5–176.7 T (2,632–2,650 master clocks). Confidence: `single-source`, derived from a VDP timing model, not a direct measurement of the pin.
- **Same sections** — Exodus asserts at the VDP F-flag set point and negates at the next V-counter increment (`08f388f:Devices/315-5313/S315-5313_Ports.cpp:458-484`). Confidence: `single-source`. No numeric master-clock span is published.
- **crates/top-z80/src/lib.rs §15.1** — The Sega sound manual's OCR reads "16ms period and 64ms length". The period matches a frame. The length matches neither candidate (about 48–49 µs for 171–177 T) and is not used. The withdrawn 228 T figure had no source.
- **docs/research/reviews/spec-z80-review-opus.md** — The review is what withdrew 228 T and required the two remaining candidates to be recorded with confidences. It did not measure the pin.

## How it could be settled

Test E-3: a Z80 IM 1 handler timestamps entry and exit against a free-running counter loop; a second run in IM 0; a third in IM 2 with an I-page. The entry-to-entry gap inside one frame, if the handler returns immediately, is the pulse length. A logic-analyser capture of the interrupt pin, published next to the ROM result, is the better instrument and is worth doing on the same board.

## Current implementation choice

`System<Md>` (step 3j, prior discussion) asserts the line on the dot that sets the
VDP's vertical-interrupt flag, the one that brings H to 1 on the first
blank line, and negates it at the next V-counter increment (H = `$10A` in
H32, `$14A` in H40). That is Exodus's structural span. It lasts 265 H32
dots or 329 H40 dots, which is 2,650 or 2,632 master clocks: the same
176.7 T and 175.5 T as the Genesis Plus GX shape below. No VDP register
masks the line ([U-0096](U-0096-md-z80-int-masked-by-crates/top-vdp/src/lib.rs)). No hack is
registered: the choice is the spec interim, and E-3 can still move it to
171.5 T (`crates/top-vdp/src/lib.rs`, `z80_vint_edge` and `z80_vint_end`;
`crates/top-core/src/md/chips.rs`, `Dots::ticked`).

Spec interim (`crates/top-z80/src/lib.rs` §15.1): Genesis Plus GX's shape. Assert with the vertical-blank flag at `vint_cycle`, deassert at the end of that line, about 176 T. Record BlastEm's 171.5 T as the value E-3 has to arbitrate. Do not use 228 T.
