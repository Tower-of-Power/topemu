<!-- SPDX-License-Identifier: MPL-2.0 -->
# Higher internal resolution for 32X and SVP 3D: feasibility

- **Date:** 2026-12-22, SVP measurement 2026-12-28
- **Tracking:** [#177](https://github.com/Tower-of-Power/topemu/issues/177) and [#1935](https://github.com/Tower-of-Power/topemu/issues/1935). Policy: [ADR-0005](../adr/0005-presentation-enhancement-integrity.md) §§7–8.
- **Status:** research note. No implementation.
- **Method:** the original comparison used hardware specifications and public project descriptions. The SVP follow-up uses the [one-field test](svp-hd-rasterizer.md#one-field-to-decide).

**Recommendation**

| Target | Generic HD | Per-title HD |
| --- | --- | --- |
| Mega CD graphics operations | GO, done in #177 | not needed |
| SVP (*Virtua Racing*) | not applicable: one official title | **NO-GO** in the [driving-field probe](#svp). |
| 32X | **NO-GO** | Defer. The SVP probe did not qualify a renderer. |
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

**No-Go for SVP HD.** In US field 2202, the DSP made 11,204 raster
stores. Data RAM supplied 9,242 packed words and the upper half of the
accumulator supplied 1,962. The probe found no instruction at which
it could read a complete projected polygon, its
colour and its place in draw order. That is the first missing input.
The experiment stops there. An earlier stage might still have the geometry.

This completes the time-boxed probe in [#1935](https://github.com/Tower-of-Power/topemu/issues/1935).
The second item applies only on Go. Do not open a 32X per-title issue.
Keep native output. Revisit only with evidence for a specific earlier
instruction and an independent 1× redraw that matches a whole field.

### What was measured

The private headless replay used temporary instrumentation on model
revision `eae16f76333a` [4]. The probe was removed after measurement.
The counts are `single-source` emulator observations of one field.
They establish neither hardware timing nor behaviour in other scenes.

| Replay identity | Value |
| --- | --- |
| US cartridge SHA-1, run | `ff969ae53120cc4e7cb1a8a7e47458f2eb8a2165` |
| European cartridge SHA-1, comparison only | `2c3812f8a010571e51269a33a989598787d27c2d` |
| Aligned field, zero-based | 2202, MD ticks `[5916159252, 5918847372)` |
| State hash at opening → closing cut | `2469e5484e0e058f` → `1d5d691ef0867b99` |
| Native video / audio digest | `68d4dec5190bcfea` / `9f1654e5bb77c3ae` |
| SHA-256 of the fetched set | `9b0b334c6e5a845ee7f71be0eae1d5ad97d0c9be289bf77173494b1923868785` |

The run used the race inputs in [5] from power-on on the early NTSC
board, hardware DSP clock, [cartridge boot](../hacks/HACK-0010-svp-cartridge-boot.md)
and no TMSS. Field 2201 primed the instruction history. Among fields
2202–2213 with B and Left held, the probe chose the most raster stores,
then the most total stores, then the earliest field. This selects writing
activity. The probe did not establish which page was visible. The
control run restored the checkpoint at the start of field 2201 and ran
through the selected field with ordinary DSP batching and no tracing.

**Recognition.** The single-edge DSP path recorded 279,170 opcode fetches.
The digest covers 2,561 distinct (word PC, word value) pairs, sorted and
encoded as two big-endian 16-bit integers each, including extensions and
excluding speculative reads. All 1,143 fetched cartridge words in
`$0400–$FBFF` matched Europe at the same offsets. The report of an
alternate European revision with different code [1, §1] [2, preface]
remains a `single-source` lead.
The check covers only this pair of images and these locations. It does
not verify European execution, IRAM uploads or a stable renderer signature.

### Where the stores came from

The probe retained the successful opcode fetch PC across extensions and
retries. At each granted DRAM store it recorded the tick, word index,
port, mode, source operand class, input, previous word and merged result.
It recomputed the IRAM hash on the first store after each IRAM change.

**89 writer PCs produced 97 groups** by PC, executing IRAM image, port,
mode and source. Eight PCs
served in both raster modes. The table combines sites with the same
inputs. PCs are hexadecimal DSP word addresses. A and B label whole IRAM
images by XXH64 with seed zero at the store, `741f5ab4b8cb01ae` and
`1b0901a78f8f9551`. AH is the upper 16 bits of the accumulator.

| Code and writer PCs | Port / mode | Data input | Stores | Changed word | Partial mask |
| --- | --- | --- | ---: | ---: | ---: |
| A · 0039–0077 | PM4 / 4000 | Data RAM | 9,110 | 9,110 | 0 |
| A · 0070–0077 | PM4 / 4400 | Data RAM | 132 | 132 | 132 |
| A · 002B, 0082, 0092, 0095 | PM4 / 4400 | AH | 1,962 | 1,347 | 1,130 |
| B · 0112, 0118, 014D, 0153 | PM1 / 0800 | AH | 18 | 18 | 0 |
| B · 011C, 0157 | PM0 / 0800 | AH | 9 | 9 | 0 |
| B · 011E–0125, 0159–015E | PM0 / 0800 | Data RAM | 68 | 68 | 0 |
| A · 0388 | PM0 / 0800 | Immediate zero | 181 | 181 | 0 |
| Cartridge · 2791 | PM4 / 0000 | Immediate zero | 1 | 1 | 0 |
| **Total** | | | **11,481** | **10,866** | **1,262** |

**Destination inputs.** Four of the 11 setup groups account for every
raster store. A burst starts at the first store, after programming any
write descriptor or when changing write port. Counts are separate from
the writer table. A matching count alone cannot pair two sites.

| PM4 descriptor setup PC | Mode | Stores | Bursts | Address input recovered |
| --- | --- | ---: | ---: | --- |
| 002E | 4000 | 9,110 | 518 | Unknown |
| 002E | 4400 | 132 | 33 | Unknown |
| 007A | 4400 | 615 | 615 | Unknown |
| 000D | 4400 | 1,347 | 981 | AH at 000B |

The probe tracked the last explicit address write to the programmable
memory control register (PMC). An intervening port access updates PMC
and clears that attribution [4]. For 9,857 raster stores the descriptor
setup PC was known but the instruction supplying the address was not.

**Geometry and precision.** The 63 consecutive full-word sites ran from
79 times at 0039 to 518 at 0077, with nondecreasing counts. This is
consistent with entering a sequence of stores at different points to
emit variable lengths. It gives no primitive boundary. Even at 000B the
identified input supplies a memory address. The trace did not resolve
vertices, edge slopes, clipping, fractional positions, or whether the DSP
streams transforms or keeps a list. A store sequence cannot distinguish
two subpixel edges with identical native coverage
([worked example](svp-hd-rasterizer.md#where-to-observe)).

**Masks and dithering.** Mode 4000 walks pattern rows in pairs, stepping
+1 from even words and +31 from odd words. Mode 4400 also preserves
destination nibbles where the input is zero [5]. A partial mask replaces
one to three nibbles. Of 2,094 masked stores, 547 preserved the entire
word by mask. Across both modes, 2,003 inputs alternated two different
nibbles, consistent with the dithering lead in [1, §2.2.7]. Neither
screen-space phase nor an edge inclusion rule follows from those counts.
The 182 immediate zero writes are clear candidates only. Their purpose
and any HUD drawn by the DSP remain unclassified.

**Native check.** Replaying from the checkpoint without the probe matched
both cut times, both state hashes and both native digests. All 45,924
nibble decisions agreed with the independently evaluated merge rule using
the observed source and previous word. That test starts after scan
conversion. Recognised polygons and independently redrawn pixels were
both zero. No 1× polygon comparison was possible, so a mismatch count
and first divergent pixel are unavailable. The Go criteria were not met.

### What reached the VDP

There were no host DRAM stores, 1,299 linear DRAM DMA source beats and
no ROM or cell-window DMA beats. Only **15** distinct stores were the
latest write to a word when sampled by DMA in this field, all at PC
0082. On each qualified beat the probe counted the previous latch origin
as delivered, then tagged the next latch with the latest same-field
writer at the sampled address, if known. The opening latch and prior
contents had unknown origins. This yielded 15 deliveries from same-field
writes. These counts do not measure displayed pixels or prove a page swap.

The [cell aliases](svp-hd-rasterizer.md#what-survives-a-write) reorder
reads independently of PM raster stepping. On the 68000 bus, an ordinary
CPU read samples the current word. The VDP takes bus ownership for DMA.
For qualified ROM and linear DRAM reads the model delivers the previous
latched word and retains the current one across transfers [5, 6]. The
reported two-byte source adjustment [1, §4] cannot identify the first
word. The VDP advances its low 16 source bits in word units and queues
the delivered value separately from the later VRAM byte commits [6].

**Overlays.** A verified replacement would need origins across field cuts,
the DMA latch, FIFO, VRAM edits and actual pattern fetches. The existing
Mega CD tracker assumes Word RAM and permits two CPU repairs [7]. Zero
host writes to SVP DRAM cannot rule out text, sprites or CPU edits in
VRAM. No layer recomposition was established here. Under ADR-0005 §§7–8
any ambiguous field stays native. No observer or enhancement ships.

## 32X

- There is no common renderer to target. Each engine needs its own five points above, and each one serves a few games.
- The work is split between two SH-2s with caches. One frame can be drawn by both, so the hook also has to order two streams.
- Packed, direct and run-length frame buffers each need their own replacement surface before the 32X priority mux. `top-enhance` has only the Mega Drive mux today.
- A public disassembly exists for the 32X *Virtua Racing* [3]. It is not used here. If a title is chosen, [CLEAN-ROOM.md](../process/CLEAN-ROOM.md) applies: anyone may read it to learn, the person who implements the hook included, and no code is copied from it.

Which titles draw polygons, and with what fill rules, was not surveyed. No list in this note should be read as complete.

## Homebrew markers

A program built for this feature could announce its polygons through an explicit marker, such as a documented structure in SDRAM. That needs a published format and at least one developer who wants it. No request exists, so no format is proposed.

## References

1. G. Ignotas (notaz), [SVP documentation](https://notaz.gp2x.de/docs/svpdoc.txt), revision 2014-09-23, §§1, 2.2.7, 3 and 4. Reverse-engineered.
2. Tasco Deluxe, *SVP Reference Guide (annotated)*, 2007-02-11, preface, lines 34–43. Software analysis only. The introduction to [1] identifies this edition. SHA-256 of the archived text consulted here is `4f7e1d623ba598bfe52253b5847d381783031981988c498dd3a08ed89bac5cbd`. See also the [later revision](https://www.segaretro.org/SVP_Reference_Guide_(2008-02-06)).
3. [`matiaszanolli/sega-vr-disasm`](https://github.com/matiaszanolli/sega-vr-disasm). Existence and description only, from the repository metadata.
4. Observation points at `eae16f76333a`. Single-edge execution, opcode and extension fetches, speculative reads and retries in `crates/top-svp/src/dsp.rs:458-480,696-753,757-778,874-883`. Host writes, delayed DMA response, PMC programming, granted stores and cursor updates in `crates/top-svp/src/board.rs:78-135,257-266,341-416`.
5. Model at `eae16f76333a`, `crates/top-svp/src/lib.rs:19-33,318-330,354-371,668-686`, `crates/top-svp/src/board.rs:37-57,71-135,306-332,355-416,439-465`. Hardware qualifications in U-0192 through U-0195.
6. Same revision, `crates/top-md/src/lib.rs:2-17`, `crates/top-core/src/md/chips/slot.rs:185-216`, `crates/top-core/src/md/chips.rs:1300-1328,1449-1467,1815-1837,2119-2161`, `crates/top-vdp/src/ports.rs:1443-1476,1519-1542`.
7. Same revision, `crates/top-enhance/src/vram.rs:12-16,54-138`, `crates/top-enhance/src/journal.rs:93-165`, `crates/top-enhance/src/compose.rs:161-203,236-289`.
