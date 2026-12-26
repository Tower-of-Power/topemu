<!-- SPDX-License-Identifier: MPL-2.0 -->
# Jaguar presentation enhancements: feasibility and design

- **Date:** 2026-12-23
- **Tracking:** GitHub [#809](https://github.com/Tower-of-Power/topemu/issues/809). Policy: [ADR-0005](../adr/0005-presentation-enhancement-integrity.md).
- **Status:** the original design is below. The 2026-12-26 [ADR-0044 amendment](../adr/0044-draw-list-enhancement-contract.md) implements the Object Processor path at 2× and 4×. The software survey and any blitter work remain open.
- **Method:** the hardware specifications and code in this repository. No commercial software was run, read or traced. The colour figures were computed from the table in `crates/top-tom/src/colour.rs`. No performance was measured.

**Implementation notes (2026-12-26)**

The live option `jag_object_resolution` defaults to `off`. The current
`Tapped` policy keeps both observation flags clear, which resolves the
schedule concern below. Each display-start handoff identifies a physical
line buffer. The tap decodes source spans from passive DRAM at the bitmap
latch and records only native stores that actually committed. It falls
back for non-DRAM sources, more than 32,768 source texels per object line,
and ambiguous palette or raster changes. The field limits are 262,144
records, 2,048 scans and 16,777,216 output pixels. A Play cut past the
field boundary retains only the next field's own prefix. Only a colour
witnessed on the same line can replace a native sample.

The synthetic scenes exercise both schedules and contain scaled objects.
They cannot establish use in released software. No recorded software
survey was available in the repository. U-3820 remains open, including
the decision on multi-row transform blits. Frame cost and release assembly
parity are **UNVERIFIED**.

**Recommendation**

| Enhancement | Verdict |
| --- | --- |
| True-colour Gouraud shading | **Not worth doing.** It changes an 8-bit output channel by at most one step |
| Higher resolution for scaled objects | Worth doing only for software that scales sprites with the Object Processor |
| Higher resolution for rotated and scaled blits | Worth doing only for software that rotates or scales a whole image with one blitter command. Survey first |
| Higher resolution for 3D polygons | **Do not do this** |
| Widescreen | **Not possible** as presentation |
| Texture filtering | Not worth its own work |

The 3DO is the better first target. See the [3DO note](tdo-presentation-enhancements.md).

## Why Jaguar 3D is different

The blitter draws rows. A command has one inner count, reloaded for every row, and one constant step between rows (`crates/top-tom/src/blitter.rs`, notes 5 and 6). It can therefore draw a rectangle or a parallelogram and cannot draw a triangle. Software that wants a triangle has to issue a separate command for each row, or for each part with a constant width.

By then the edges are gone. The GPU program has rounded each row to a whole starting pixel and a whole length, and the command holds only those. Two commands on neighbouring rows are not marked as parts of the same polygon. Joining them would be a guess, and ADR-0005 does not allow a guess to replace the picture. The polygon exists only in the GPU program, as it exists only in SH-2 code on the 32X ([32X and SVP study](32x-svp-hd-feasibility.md)). That study's list of what a per-title hook must supply applies here without change.

Pixels that the GPU, DSP or 68000 store directly have no command at all.

## 1. What to capture

**Object Processor**, once for each object on each output line:

| Record | Point in the pipeline | Data |
| --- | --- | --- |
| Object line | After the header, attribute and scale phrases, before the first image phrase (`crates/top-tom/src/op.rs`) | The three phrases as latched, the line number and the line buffer in use |
| Image | Same point | The current source row, and the rows up to the next line's row. The Object Processor skips rows when it shrinks, so the capture copies them from memory without a bus access, within the object's remaining height |
| Pass end | When the list stops, suspends or loses the line buffer | The last object and the last pixel position committed |
| Palette | At the start of a pass and on each change | The 256 colour entries |
| Background | When a display segment ends | Whether the clear is enabled, and its colour |
| Line buffer writes by others | At commit | Range |

**Blitter**, once for each command:

| Record | Point in the pipeline | Data |
| --- | --- | --- |
| Command start | When the engine latches its registers | The complete register set |
| Source image | Same point | The source rows the command covers, copied from memory |
| Colour stores | At commit, after masks and comparisons | Address and data |
| Command end | At completion | Finished, stopped or aborted |

All other stores to main memory are recorded as ranges, so that the renderer knows when its copy of a pixel is out of date.

**Cost when off.** It must be zero. On this console the obvious hook is wrong. An observed or stepped run always takes the Exact schedule, even when the session selected Play (`crates/top-core/src/jag/machine.rs`, `Composition::run`). An ordinary observer would therefore change the timing of a Play session, and with it what the game computes. That breaks the first rule of ADR-0005.

The capture must be a separate draw sink: a type parameter that reaches the Exact step, the inline blit (`play_burst`) and the inline object line (`play_line`). The unit type compiles to nothing. This is the `LayerSink` form of ADR-0005 §7.3, and it needs one more compiled copy of each loop. ADR-0004 §8 limits those copies, so the decision comes before the code. The off path is checked against a build without the hooks (gate L).

In Play, an inline blit applies all its writes at launch, so the source cannot change in the middle. In Exact another processor can write the source while the command runs. A comparison with the native pixels would miss a change to a source pixel that only the finer samples use. The write ranges recorded between the start and the end of the command decide it instead.

## 2. Enhancements

### True-colour Gouraud: no

The premise is that the 16-bit path loses shading precision. In CRY mode it loses almost none that a player can see. A CRY pixel holds four bits each of two chroma coordinates and a full **eight bits of intensity** (`op.rs`, notes 8 and 10). Gouraud shading changes the intensity, and the 16 fraction bits it drops lie below those eight.

Each output channel is a coefficient of at most 255 times the intensity, divided by 256. One intensity step therefore moves a channel by zero or one. Keeping the dropped fraction moves it by at most one as well. Evaluating all 256 chroma values at all 256 intensities, with the fraction at 0, 1/4, 1/2, 3/4 and 255/256, gives a maximum difference of 1 out of 255.

The other parts of the path do not change this:

- Visible colour bands come from the four-bit chroma coordinates. They are constant along a shaded run, so the capture has no finer value to use.
- Source shading adds a whole number to the intensity. There is no fraction to keep.
- In RGB16 mode the same adder changes the low byte of the pixel, which mixes blue and green. It is not a colour ramp in that mode.

This would be worth another look only if the presenter gains a surface with more than eight bits per channel. The colour table is itself unconfirmed ([U-2840](../unknowns/U-2840-jag-tom-colour-coefficients.md)), and correcting it would change the picture more than this feature could.

### Scaled objects

The Object Processor scales a bitmap in steps of 1/32 as it writes the line buffer. The scale and the phase are in the object, so the same line can be evaluated at `S` points per pixel and on `S` rows.

- **Gain.** A shrunk sprite shows source pixels that the machine skips. An enlarged one gets borders at finer positions and no new detail. Positions are whole pixels, so motion is not smoother.
- **Horizontal.** The phase starts at zero and the source index is the whole part of the position. The first sub-sample is the native one.
- **Vertical.** The object keeps a remainder that decides when to step to the next row. The model defines it once per output line and says nothing about positions between lines. A simple subdivision would move the picture by part of a line, even at a scale of one. Objects at a vertical scale of one hold the native row. The phase for the others is [U-3821](../unknowns/U-3821-jag-op-scaled-row-phase.md).
- **Composition.** The renderer keeps a line buffer that is `S` times wider and has `S` rows. It replays all objects of the line in list order, including unscaled ones, with transparency and the read-modify-write mode.

| What breaks it | How it is detected | Result |
| --- | --- | --- |
| Another processor writes the line buffer | Write record | Native for those pixels |
| The pass ends before the list does | Pass end record | The replay stops at the same object and position. Without that record, a finer sample past the stop could be shown beside a transparent native pixel |
| The background clear is off | Background record | The line starts from pixels drawn earlier in the same buffer. First version: native line |
| 24-bit objects, zero scale, malformed objects | Object fields | Native line ([U-2837](../unknowns/U-2837-jag-op-scaling-edges.md)) |
| Two display segments in one line | Raster registers | Native line |
| First sub-sample differs from the native pixel | Comparison | Native pixel |

This part needs no memory of earlier fields. With the background clear on, its state lasts for one line, which makes it the smallest and safest Jaguar enhancement.

### Rotated and scaled blits

One command can walk a source image with a 16.16 step while it fills a rectangle row by row. The source position of row `r` and column `c` is exactly

`start + c × increment + r × (count × increment + row step)`

in modular 16.16 arithmetic. This holds when the destination advances **pixel by pixel**. In phrase mode the source advances once per phrase, so the formula does not apply. Points between columns and between rows follow from the same formula. The Mega CD renderer has to interpolate between unrelated row vectors. This one does not.

The first version accepts a command only if all of these are true:

- The source read is enabled (`SRCEN`). Without it, a plain copy writes the constant source register and never reads the image.
- The source is A1, the only address generator with a fractional step, and its unit Y step is off. The destination is therefore A2.
- The destination is a 16-bit window that advances by exactly one pixel and returns to the same column on the next row. Its wrap mask (`A2_FLAGS` bit 15) is off.
- The command has more than one row and a non-zero inner count.
- There is no extra source read at the start of a row (`SRCENX`). It moves the source by one step before the first pixel.
- Clipping (`CLIP_A1`) is off.
- The output is a plain source copy, with or without the transparent-colour comparison. That comparison tests the source, so `CMPDST` is off.
- There is no depth test, no bit expansion, no collision stop and no read of the destination.
- Background write (`BKGWREN`) is off. With it, a pixel that fails the colour comparison is overwritten and not left alone.
- The source and destination ranges do not overlap, and no other writer touches the source before the command ends.

The result goes to the same shadow surface as in the 3DO design: a tile of finer pixels for a 16-bit location in memory, valid while no one else wrote the location and the first sub-sample equals the native value. A transparent blit can cover part of a tile, and the shared rule applies: a partial write never makes an invalid tile valid. An unscaled 16-bit object that shows the location reads the tile, with its columns reversed for a reflected object. A pixel-for-pixel copy blit moves tiles from one buffer to another, again only with the wrap mask off. Everything else invalidates them.

| What breaks it | How it is detected | Result |
| --- | --- | --- |
| Software reads the frame buffer | Not a problem | The machine reads its own native memory. A result written back is recorded as a write |
| The GPU, DSP or 68000 draws pixels | Write record | Native for those pixels |
| The image is rotated with one command per row | One-row command | Not accepted, native |
| Depth test or destination blend | Command bits | Not accepted, native |
| The source changes during the command | Write record on the source range, or overlap with the destination | The command's tiles are invalidated |

How many programs use one command for a whole rotated image is not known. It decides whether this is worth building: [U-3820](../unknowns/U-3820-jag-multi-row-transform-blits.md).

### Not proposed

- **3D polygons.** The texture along one row could be sampled more finely, but the left and right ends and the row itself would stay native. The visible steps are at the edges. The work gives little and costs a full shadow surface.
- **Widescreen**, which issue #809 also names. The game decides what to project and what to discard. The capture cannot add what was not drawn. A change to the game is content or machine-altering under ADR-0005 §8.1.
- **Texture filtering.** It is possible for scaled objects and accepted blits. It blurs drawn art and makes halos at transparent pixels.

## 3. Renderer split

The machine always runs its exact pixel rules and always produces the native field. A finer renderer reads records and writes only host pixels.

| Part | Shared with later 3D consoles | Specific to the Jaguar |
| --- | --- | --- |
| Draw list | Bounded arena, field boundaries, rewind by truncation, overflow flag | Object and blit records |
| Shadow surface | Address to tile, write invalidation, the full-tile rule, first-sample test, copies | Window widths, pitch and phrase order |
| Metal target | Off-screen target and hand-over to the presenter | Nothing planned |
| Session | Option, integrity suspension, drop on timeline change | Raster to line-buffer mapping |

Metal is the first GPU target for the project, as a presentation-only renderer. **The Jaguar does not need it.** Scaled objects are one line of 2D work, and the accepted blits are rectangles. A CPU renderer covers both, and its output can be checked by digest (ADR-0005 §8.3). If the shared Metal target exists by then for another console, blits can move to it.

## 4. Integrity

Both accepted enhancements are **informed presentation**, because they read draw commands (ADR-0005 §8.1). They are off by default.

| Concern | Rule | ADR-0005 |
| --- | --- | --- |
| Guest computation | The sink receives values and cannot write. State hash and both digests are equal with it on and off, in Exact and in Play | §7.2, §8.3 |
| Execution profile | The capture never selects or changes the profile, because that would change the state hash | §7.2, §8.3 |
| Digests | `VID2` and `AUD1` cover the canonical field only | §6 |
| Savestates | Records and tiles are host data and are never serialized | §7.2, §8.1 |
| Rewind and state load | A tap is invalid across a timeline change, so everything is dropped. The picture is native until software draws again | §7.2 |
| Repeated and predicted passes | Records belong to the pass that made them | §5.4 |
| Movies and netplay | The option is listed and is not part of compatibility | §8.1, §10.5 |
| `Hardcore`, `Ranked`, `Verify` | Informed presentation is refused in an epoch | §10.3 |

The field check of ADR-0005 §7.2 applies on top of the per-pixel tests. The first sub-samples of a replayed line must reproduce the canonical line. In a reflected tile, the first sub-sample is the one that was first before the reflection. If they do not, the field is shown native.

## 5. Cut list

Sizes are estimates in changed lines, tests included.

| # | Pull request | Size | Stop condition |
| --- | --- | --- | --- |
| 1 | Survey with the existing blit log and object views: count scaled objects and accepted blits (U-3820) | 150–300 | Neither class appears in enough software. Close #809 |
| 2 | Draw sink through the Exact and Play loops, with object records and equality tests in both profiles | 600–900 | Off path differs from a build without hooks |
| 3 | Object line renderer at 2× and 4×, with a scale-1 test | 700–1,000 | U-3821 leaves no phase that looks right |
| 4 | Session and option: line mapping, output, fallback, integrity suspension | 400–700 | Measured cost breaks real time |
| 5 | Blit records and write ranges | 400–600 | Only if the survey supports it |
| 6 | Blit renderer on the shared shadow surface, with copies | 700–1,000 | Only if the survey supports it, and after the 3DO work has built the surface |

There is no pull request for true-colour Gouraud, polygons or widescreen. Items 1 to 4 make a complete small feature.

## What the shared contract needs

The full list is in the [3DO note](tdo-presentation-enhancements.md#what-the-shared-contract-needs). The Jaguar adds one requirement: **a capture must be independent of observation.** `Observer` cannot carry it, because observing a Play run changes its schedule.

## References

1. [Object Processor, line buffer and colour](../../crates/top-tom/src/op.rs), notes 1 to 4, 8 and 10.
2. [Blitter](../../crates/top-tom/src/blitter.rs), notes 4 to 9.
3. [Jaguar Play schedule](../../crates/top-core/src/jag/play/mod.rs), rules 3 and 4, and [ADR-0035](../adr/0035-atari-jaguar-family.md).
4. [Colour conversion](../../crates/top-tom/src/colour.rs).
