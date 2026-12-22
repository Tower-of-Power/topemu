---
system: md
component: "MD VDP sprite cache"
question: "What does an odd-address write in 64 KiB mode do to the sprite cache? (Netlist: unswapped port word, 2026-12-22; three cores differ; console pending.)"
impact: low
impact_note: "not the 128 KiB address-bit rule"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0109 — Sprite cache versus an odd byte write in 64 KiB mode

- System: `md`
- Component: MD VDP sprite cache
- Impact: **low** — Kabuto left it as a TODO; it is not the 128 KiB address-bit rule
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

In 64 KiB VRAM mode, what does a byte write at an odd VRAM address do to the sprite-attribute cache? This is not the 128 KiB rule that a word write ignores address bit 0.

## Why it matters

The two rules read as if they contradict if they are collapsed into one sentence. A sprite table updated with byte writes, which some drivers do, will show a stale or a split cache entry on one of them. The 128 KiB fetch schedule itself is [U-0002](U-0002-md-vdp-slot-schedule-all-modes.md).

## What the references say

- **crates/top-vdp/src/lib.rs, new unknowns item 11** — "Kabuto left this as a TODO. It is not the 128 KiB rule that a word write ignores address bit 0." Confidence: `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md** — "`$05` (sprite table) correctly decodes A16 into the cache compare in 64 KiB mode, but the Sprite cache paragraph then says odd-address behaviour is open (Kabuto TODO) while the 128 KiB paragraph asserts bit 0 is ignored for CPU/DMA writes. Both can be true (address-pin vs cache-compare)." The review asked for the two to stay separate. It did not measure the odd byte.

- **Nuked-MD static, 2026-12-22 (issue #188; `crates/top-vdp/src/lib.rs` reference 22)** — read from the netlist, not simulated. A 68000 word write raises both cache strobes. The cache address compare and index leave out address bit 0. The high half takes the high data byte and the low half takes the low data byte from its own latch, before the byte swap that the 64 KiB VRAM path applies. So an odd-address word is stored swapped in VRAM and unswapped in the cache. Confidence: die analysis by static trace.
- **BlastEm, ares, Genesis Plus GX (same pass, reference 23)** — all three update the cache with the bytes as VRAM holds them, that is, swapped. None cites a measurement. This **contradicts** the netlist.
- **Fill and copy** — the same trace suggests that a fill step loads the whole last FIFO word into the cache, and that a copy step leaves its low half without a defined source. The copy result may be an artefact of the model. Neither is adopted. Confidence: `unknown`.

## How it could be settled

A self-measuring ROM in 64 KiB mode: byte-write each byte of a sprite-table entry at an odd address, then force the sprite onto the next line and record whether the cached Y, size, link, and X match the byte that was written. Store the cache-visible fields by their effect on a one-sprite line (or by a debug-register read on a board where [U-0003](U-0003-md-vdp-debug-register-per-revision.md) says that read works). Do not apply the 128 KiB "ignore bit 0" rule as the expected result.

Discriminating case, SAT at `$F000`, one visible sprite, 64 KiB mode, auto-increment 2:

1. Write Y `$0100` at `$F000` (even) and confirm the sprite's lines.
2. Write the word `$0001` at `$F001`. VRAM then holds `$0100` at `$F000`. If the cache follows VRAM (three cores), Y is still `$0100` and the sprite stays on screen line 128. If the cache takes the port word (netlist), Y is `$0001` and the sprite leaves the screen.
3. Read `$F000` back to confirm the VRAM half independently.
4. Repeat for the size/link word at `$F003`, with a value whose two bytes give different sizes and links.
5. Repeat step 2 with a fill of `$0001` and with a copy, at even and odd destinations. Record the two results separately from the word write.

Detect the sprite without a capture: put an opaque sprite and a second opaque sprite on the lines each hypothesis predicts and read the collision bit (status bit 5) per case. Store one byte per case in save RAM, on an MD1 and on an integrated ASIC.

## Current implementation choice

The cache takes the port word and ignores address bit 0, for 68000 and bus-DMA words in both VRAM modes. The die-derived model wins over the other cores by the rule in [CLEAN-ROOM.md](../process/CLEAN-ROOM.md). Fill and copy update the cache with the VRAM byte they write. [HACK-0006](../hacks/HACK-0006-odd-sprite-cache-write.md) is retired. This entry stays open for the console run.
