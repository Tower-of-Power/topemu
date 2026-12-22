---
system: md
component: "MD VDP plane size"
question: "How do illegal plane-size codes alias, including horizontal code 10?"
impact: low
impact_note: the six legal sizes are specified
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0105 — Plane-size aliases: revision confirmation and extended modes

- System: `md`
- Component: MD VDP plane size
- Impact: **high** — reference 364 records 13 normal-play stops (12 USA, 1 Aftermarket)
- Status: narrowed, 2026-12-07; all 16 static Mode-5 / 64 KiB combinations
  now have adopted expectations in the spec (`crates/top-vdp/src/lib.rs`).

## Question

Does the published all-combination result hold on each VDP revision? What
happens for prohibited codes in 128 KiB mode, unused R10 bits 7–6/3–2, or a
size change during a name-fetch pair? Those cases are not settled by the
static Mode-5 / 64 KiB table. No named-hardware exact sweep was found.

## Why it matters

The old renderer stops at the first prohibited-size name fetch, even during
normal play. reference 364 contains the affected hashes and stop ticks, but no raw
R10 or writer PC. A prohibited programming value does not imply the hardware
stops rendering. Replaying those hashes is an implementation validation task;
this research did not run game data or identify their effective values.

## What the references say

- **Genesis Software Manual**, printed p. 16, §13 SCROLL SIZE; **Sega Technical
  Overview 1.00**, §4 SCROLL SIZE: `00`/`01`/`11` mean 32/64/128 cells,
  `10` is prohibited, A/B share the setting. Confidence: `official`.
- [**SpritesMind, Titan's Mega Drive tech docs**, page 2](https://gendev.spritesmind.net/forum/viewtopic.php?t=2604&start=15):
  TmEE, 2017-04-28 11:22, explicitly reports testing all combinations.
  The full table is in the spec. Horizontal `10` always gives 32×1;
  vertical `10` at width 32 uses rows `0..31,0..31,64..95,64..95`.
  Width 64/vertical `10` gives 64×32. Oversized cases truncate to 8 KiB.
  Confidence: `single-source`, because neither board/revision nor an exact
  test-program run log is named. Do not upgrade to `hw-measured` merely
  because the author says the combinations were tested.
- Same thread, Kabuto 2017-04-27 12:26: `$22` used in Overdrive 2 as
  32×1 (`single-source`). His 20:31 recollection about vertical `10`
  being 32 high is qualified by the later TmEE result at width 32.
  Mask of Destiny's 20:54 mask conjecture was expressly a hunch, not a
  measurement. His 2017-04-28 17:44 base-bit explanation fits the later table.
- The prior spec recorded different emulator masks (`single-source` each).
  This amendment did not reopen their source; the public test report now
  supplies the adopted behaviour independently of that comparison.

## How it could be settled

Write an original synthetic test that identifies each name entry with a
unique visual code, sweeps R10, and captures rows 0,31,32,63,64,95,96,127,128
and column edges 31/32,63/64,127/128. Use distinct data in adjacent 8 KiB
regions to distinguish base OR/mask from addition with a carry. Test both A
and B in H32/H40; record console, board, chip marking, program hash and raster
capture. Start with MD1 and MD2, then Genesis 3 and a fitted-128-KiB machine.
For the extended cases vary unused bits and the write's relation to fetch
slots separately. Do not use any emulator's output as the hardware oracle.
No test ROM has been executed in this research task.

## Current implementation choice

Both scroll planes use the 16 documented masks and strides for static Mode 5
with 64 KiB VRAM, including in strict mode. The name-fetch tests exercise
the published address vectors in both display widths and cell heights.
Unused R10 bits and prohibited 128 KiB sizes still stop at name fetch with
U-0105. Named-hardware revision confirmation and mid-fetch changes remain open.

All 13 plane-size hashes in reference 364 advanced two fields past their original
normal-pass stop in the focused replay. Their sweep class at that horizon
changed from `device_stop` to `hypotheses`.
