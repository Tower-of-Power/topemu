<!-- SPDX-License-Identifier: MPL-2.0 -->
# Can Virtua Racing draw at higher resolution on the SVP?

**No-go for implementation on present evidence.** The SVP can step through
packed pixels and preserve selected nibbles. Neither operation tells us where
a polygon edge crossed a pixel. A per-title observer could supply that
information if the game still has it at a recognisable instruction. The
presentation path can then draw a second picture without changing Exact.

The [field 2202 experiment](32x-svp-hd-feasibility.md#svp) completed
[#1935](https://github.com/Tower-of-Power/topemu/issues/1935) with a
**No-Go**. The probe identified packed data inputs and descriptor setup
PCs for all 11,204 raster stores. It traced the address back to its
source instruction for only 1,347 of them. No complete polygon input
was identified for an independent redraw. The conditional 32X follow-up
does not apply.

The source review below uses `7e1f158d52ec`. The earlier retail traces
in `crates/top-svp/src/lib.rs:309-336` checked IROM access and compared
field digests across boot paths. The later one-field experiment measured
DRAM writes by writer PC separately.

## What survives a write

The SSP1601 executes cartridge software. It has two 256-word data banks,
1,024 words of writable program RAM (IRAM) and a separate programmable
memory port (PM) address space. A program can calculate edges in registers
or RAM and emit spans one word at a time. The board exposes no polygon
command, vertex format, viewport or frame boundary. Even the host mailbox
holds just one word and two notification flags. See
`crates/top-svp/src/lib.rs:19-33,146-157,337-344` (`official` DSP resources,
`hw-measured` capacities, `consensus` normal PM mapping and mailbox).

| View | Address in the current model |
| --- | --- |
| DSP | PM words `$180000–$18FFFF` select 65,536 shared words (128 KiB), indexed by the low 16 bits. |
| 68000 | Byte addresses `$300000–$31FFFF` and three mirrors through `$37FFFF`. Word `w` starts at `$300000 + 2w`, high byte first. Host stores can change individual lanes. |
| Cell reads | `$390000–$39FFFF` and `$3A0000–$3AFFFF` permute the first 32,768 words of the same DRAM. Neither adds storage. |

These are model facts (`crates/top-svp/src/board.rs:37-57,76-94,345-381`).
The cell mapping is `single-source` and host byte wiring is open
(`crates/top-svp/src/lib.rs:159-174,177-184,345-351`, U-0193).

**Two different coordinate systems matter.** For a normal 8×8 Mega Drive
pattern, a row is two words of four 4-bit indices each. For local coordinates
`0 ≤ x,y < 8` before flips, the word is `2y + floor(x/4)` relative to the
pattern and the nibble shift is `12 − 4(x mod 4)`. This accounts for all
16 words (32 bytes). The fetch reader undoes VRAM byte ordering. Screen
position, flips, palette and priority come from the VDP at fetch and display
time (`crates/top-enhance/src/journal.rs:19-33,143-165`,
`crates/top-enhance/src/compose.rs:29-57,177-203`).

Two address walks illustrate why a DRAM offset alone cannot locate a dot
on screen.

* **PM raster writes.** Bit 14 selects raster stepping. Forward steps are
  +1 from even words and +31 from odd words. Reverse steps are −31 from
  even and −1 from odd. From an even base `b`, forward word number `k`
  lands at `b + 32 floor(k/2) + (k mod 2)` for `k ≥ 0` while in range. Each
  eight-pixel group starts **two patterns** farther on if these are pattern
  rows. Bit 10 independently preserves the old nibble wherever the source
  nibble is zero. With it clear, a zero is written too. See
  `crates/top-svp/src/board.rs:305-322,367-405,429-455` and synthetic cases
  `crates/top-svp/src/spec_rows.rs:1480-1493,1531-1555` (`hw-measured`
  merge, model precedence and wrap subject to U-0192).
* **Cell reads.** Decompose the window word offset within a block as
  `2(Hc + r) + h`, with `0 ≤ c < 64`, `0 ≤ r < H` and `h = 0 or 1`.
  The DRAM offset is `128r + 2c + h` within the same block of `128H`
  words. Use `H = 32` at `$390000` and `H = 16` at `$3A0000`.
  At four pixels per word that is a 512-pixel
  source pitch. This is a property of the aliases. The [reported use](32x-svp-hd-feasibility.md#why-the-mega-cd-case-is-different)
  is a memory test. Neither walk establishes the racing scene's buffer
  base, pitch, dimensions, page order or subpixel precision.

## Where to observe

| Candidate | What it buys | What it loses |
| --- | --- | --- |
| PM stores or DMA words | Exact evidence of which packed values reached memory once grants, merges and host writes are accounted for. | Even a perfect run of spans cannot recover fractional edges, draw boundaries or hidden surfaces. |
| One instruction before scan conversion | Potentially captures projected vertices or edge equations, clip, colour and draw order together. Avoids repeating the transform. | Requires recognition of the executing renderer, including IRAM rewrites. Already rounded positions retain native motion jitter. A streamed transform may never expose the whole primitive here. |
| Earlier transform inputs | May retain more precision. | Requires a second specification of projection, clipping and rounding. Outside the one-field probe. |

For example, consider a right edge with coverage `x < edge`. At integer
sample positions, edges at 10¼ and 10¾ give identical writes. At 2× they
disagree at 10½. A software rasterizer needs an independent source of geometry
even if its 1× output looks perfect.

The current grant callback carries time, resource, direction, word and
**unmerged** data. A denied request can recur. Internal IRAM fetches bypass
that callback, and the PC advances before execution. Inferring the writer
from the last ROM fetch or the PC at the end of a batch would misattribute
writes (`crates/top-core/src/md/chips.rs:1300-1328`,
`crates/top-svp/src/lib.rs:691-729`, `crates/top-svp/src/dsp.rs:537-565,606-642,875-882`,
`crates/top-svp/src/board.rs:351-378`). The observer needs the opcode's
fetch PC carried through retries and the committed effect exactly once.

## If the probe succeeds

1. **Observe only.** Offer an off-by-default informed presentation option
   at a field cut. Refuse it under Hardcore, Ranked and Verify. The Mega CD
   session already uses `Tapped`. The cartridge session still runs `Play`
   for normal output (`crates/top-session/src/system.rs:434-452,621-655`).
   Share the planned MD presentation observer under
   [ADR-0043](../adr/0043-graphics-packs-and-content-overlays.md) §7.2
   and its build budget. Keep bounded, rewindable records in the session.
   Keep recognition outside the chip. Pass values only to `top-enhance`.
   Leave Play, DSP execution, arbitration, DMA, interrupts and native output
   unchanged. The pipeline, PM cursors, RAM and DMA latch stay in the
   existing save. Discard derived data on load, rollback or any gap in
   observation. Show native until provenance is complete again
   ([ADR-0005](../adr/0005-presentation-enhancement-integrity.md) §§7–10,
   `crates/top-svp/src/state.rs:142-168,187-196`,
   `crates/top-session/src/hd.rs:2-8,27-55,79-109`).
2. **Redraw separately.** First predict native coverage from the captured
   inputs with the measured integer rounding, edge inclusion, clipping,
   overlap, dithering and merge rules. Only then sample at
   `(x + i/S, y + j/S)` in native dot units for `0 ≤ i,j < S`, `S = 2 or 4`,
   anchored at the native sample. Cost grows as `S²` per covered dot.
   [ADR-0044](../adr/0044-draw-list-enhancement-contract.md) supplies a
   possible transport for compatible flat quads. Its `Canvas` uses half-open
   even-odd coverage and copies sample (0,0) from stored dots. That sample
   cannot validate an independent redraw. Use those rules only if verified
   (`crates/top-enhance/src/lib.rs:65-79`,
   `crates/top-enhance/src/draw.rs:11-24,224-244,503-518`).
3. **Follow what was displayed.** Associate each verified cell version
   with its source words as sampled. On a qualified DMA beat the VDP gets
   the previous latched word, even across transfers. ROM and linear DRAM
   share this latch. Cell reads bypass it by default. Advance an origin
   alongside the actual latch and check the delivered value. Never infer
   the first word from the programmed address alone
   (`crates/top-svp/src/board.rs:111-126`,
   `crates/top-svp/src/lib.rs:354-371,668-686`, U-0195).
4. **Composite at the layer.** Reuse the FIFO, fetch and palette journal
   and repeat the MD priority and shadow/highlight mux on finer indices.
   The existing tracker assumes a 256 KiB Mega CD Word RAM range and allows
   two CPU repairs. SVP needs its own source mapping and evidence for any
   repair. Require all 16 words in place from one verified version. Leave
   ambiguous copies, partial edits and unrecognised HUD writes native.
   Preserve occluding sprites and text. A lost record, overflow or native
   recomposition mismatch rejects the field. Paint only a host copy
   (`crates/top-enhance/src/journal.rs:93-140`,
   `crates/top-enhance/src/vram.rs:12-16,71-87,107-159`,
   `crates/top-enhance/src/compose.rs:161-175,236-289`).

## One field to decide

* Replay the US race sequence identified by SHA-1 and inputs in
  `crates/top-svp/src/lib.rs:318-330`. Choose one driving field with visible
  polygon updates. Record the field index, boot profile, opening state hash
  and cut ticks. Retain the opening buffer and in-flight origins privately.
* Group committed DSP writes by opcode PC and digest of the code executing
  there. Record tick and order, PM mode, word, old value, source and result.
  Separate clears, host edits and HUD from polygon writes. Look back from
  each span loop for a single instruction where all inputs for one polygon
  are readable. Verify each revision independently.
* Replay those inputs into a private 1× buffer in order. Compare predicted
  nibbles at each observed transfer and the recomposed field code for code.
  Report coverage, mismatch count and first divergence. Require identical
  state hash and native video and audio digests with observation on and off.
  Publish only identities, counts and findings.

**Go only if** that one instruction supplies the polygon inputs and the
independent redraw explains the entire field with zero differences. A
field with no recognised draws cannot pass. Otherwise stop and report
the first missing input or mismatch.

## Why 32X waits

Each engine would need the same proof plus ordering of both SH-2s' writes
and recognition of code as executed through their caches. Autofill supplies
only a repeated word. The display selects one of two 65,536-word pages,
uses its first 256 words as line pointers and expands 320 dots per active
line from packed indices, direct BGR555 with a through bit, or indexed
runs. A hook must follow page swaps, reused rows, fills and overlays, then
respect MD transparency and the PRI/through decision at scanout. The MD
tile compositor alone cannot do this. See the [earlier comparison](32x-svp-hd-feasibility.md#32x)
and `crates/top-core/src/x32/video.rs:144-155,177-204,226-247`
(`official` formats and mux, fill length and swap timing caveats there).
Keep generic 32X HD out of scope. Even a successful SVP probe would justify
evaluating just one named 32X renderer or an explicit homebrew marker.
