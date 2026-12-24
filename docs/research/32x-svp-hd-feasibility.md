<!-- SPDX-License-Identifier: MPL-2.0 -->
# Higher internal resolution for 32X and SVP 3D: feasibility

- **Date:** 2026-12-22
- **Tracking:** GitHub [#177](https://github.com/Tower-of-Power/topemu/issues/177). Policy: [ADR-0005](../adr/0005-presentation-enhancement-integrity.md) §8.
- **Status:** research note. No implementation.
- **Method:** the hardware specifications already in this repository, public hardware documents and project descriptions. No game code was read or traced for this note.

**Recommendation**

| Target | Generic HD | Per-title HD |
| --- | --- | --- |
| Mega CD graphics operations | GO, done in #177 | not needed |
| SVP (*Virtua Racing*) | not applicable: one official title | **Worth a time-boxed probe.** |
| 32X | **NO-GO** | Possible in principle, one renderer at a time. Do not start before the SVP probe. |
| 32X homebrew | no | Possible with an explicit marker, if a developer asks for it |

## Why the Mega CD case is different

The Mega CD chip receives the geometry. Each output row has a start point and a step, in fixed point with sub-texel precision, and the texture is in Word RAM. The operation can be evaluated at more points without knowing the game. The first sample of each dot is the native one, so every replacement can be checked against the machine.

The 32X and the SVP have no such command:

- The 32X video chip scans out a frame buffer that the two SH-2s write. Its only drawing help is a word fill with a start address, a length and a value (`crates/top-core/src/x32/video.rs`, `official`). A polygon exists only inside the game's own code and work RAM.
- The SVP is a programmable signal processor (`crates/top-svp/src/lib.rs`, `official` for the core). It runs a program from the cartridge and leaves finished pixels in its DRAM, which the 68000 side transfers to VRAM. The board can also present linear pixels as VDP patterns, but *Virtua Racing* is reported to use that only in its memory test [1] (`single-source`).

By the time either result reaches a video chip, it is pixels. The edges are gone, so nothing generic can recover them. Filtering the pixels is a shader's job, not internal resolution.

## What a per-title hook must supply

1. **Recognition.** A digest of the renderer code in the memory it runs from, not only of the ROM. The 32X can run code from cartridge, SDRAM or cache, and a game can replace it.
2. **Inputs.** Screen-space vertices or edge lists, colour or texture reference, and drawing order, read at a known instruction. The observer reads only and never changes a register, a cycle or memory.
3. **Sub-pixel position.** If the game rounds vertices to whole pixels before the hook, a finer raster gives cleaner edges but the same jitter. An earlier hook needs the transform stage too.
4. **A native check.** The same inputs drawn at scale 1 with the game's own fill rule must equal the game's pixels. Without it there is no safe fallback, and ADR-0005 §7.2 is not met.
5. **Everything else on the picture.** Overlays, text and 2D objects drawn by the CPU into the same buffer have to stay in front.

Point 4 is the expensive one. It requires a specification of that game's rasterizer in our own words, under [CLEAN-ROOM.md](../process/CLEAN-ROOM.md).

## SVP

Points in favour:

- One official title. SVP code in the US and European versions is reported to be identical [2] (`single-source`, read only as a search summary; the probe must check it).
- The path from SVP DRAM to the picture is the same kind of path as in the Mega CD: a DMA to VRAM, with the source set two bytes high to undo a late word [1]. The origin tracking and layer mux of `crates/top-enhance` could be reused for that half.
- The DSP model, its DRAM and its work RAM can all be observed in this repository.

Unknown, and enough to stop the work:

- Whether the DSP holds a list of polygons with their screen positions at any one point, or draws each one as it is transformed.
- Whether positions still have fraction bits there.
- The fill rule and any dithering.

**Proposed probe.** Trace DRAM writes for one replayed field, group them by the instruction that writes them, and find the inputs of that loop. Stop after the probe. GO only if the inputs of a polygon can be read at one instruction and a scale-1 redraw matches the field exactly.

## 32X

- There is no common renderer to target. Each engine needs its own five points above, and each one serves a few games.
- The work is split between two SH-2s with caches. One frame can be drawn by both, so the hook also has to order two streams.
- Packed, direct and run-length frame buffers each need their own replacement surface before the 32X priority mux. `top-enhance` has only the Mega Drive mux today.
- A public disassembly exists for the 32X *Virtua Racing* [3]. It is not used here. If a title is chosen, [CLEAN-ROOM.md](../process/CLEAN-ROOM.md) applies: anyone may read it to learn, the person who implements the hook included, and no code is copied from it.

Which titles draw polygons, and with what fill rules, was not surveyed. No list in this note should be read as complete.

## Homebrew markers

A program built for this feature could announce its polygons through an explicit marker, such as a documented structure in SDRAM. That needs a published format and at least one developer who wants it. No request exists, so no format is proposed.

## References

1. G. Ignotas (notaz), [SVP documentation](https://sources.debian.org/data/non-free/g/genesisplusgx/1.7.4%2Bgit20160410-1/core/cart_hw/svp/svpdoc.txt), sections on 68000-side memory and DMA. Reverse-engineered.
2. Tasco Deluxe, [SVP Reference Guide](https://www.segaretro.org/SVP_Reference_Guide_(2008-02-06)), 2008-02-06, as summarised by a search result. The guide states that it had no hardware tests.
3. [`matiaszanolli/sega-vr-disasm`](https://github.com/matiaszanolli/sega-vr-disasm). Existence and description only, from the repository metadata.
