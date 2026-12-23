<!-- SPDX-License-Identifier: MPL-2.0 -->
# 3DO presentation enhancements: feasibility and design

- **Date:** 2026-12-23
- **Tracking:** GitHub [#907](https://github.com/Tower-of-Power/topemu/issues/907). Policy: [ADR-0005](../adr/0005-presentation-enhancement-integrity.md).
- **Status:** design note. No implementation. The work itself waits for the family demo and the speed work.
- **Method:** the hardware specifications and code in this repository. No commercial software was run, read or traced. Nothing here is measured.

**Recommendation**

| Enhancement | Verdict |
| --- | --- |
| CEL drawing at 2× internal resolution | **Worth doing.** CPU renderer first |
| CEL drawing at 4× | Worth doing only on a GPU renderer |
| True-colour CEL shading | Worth doing only for software that darkens or blends textured CELs, and only inside the renderer above |
| Texture filtering | Not worth its own work |
| Widescreen | **Not possible** as presentation |
| Software that draws with the CPU | **Not worth doing.** The picture stays native |

## Why the CEL engine is a good source

A CEL control block (CCB) carries an origin, a horizontal step, a vertical step and a change of the horizontal step per row, all with fraction bits: 16 for the origin and the vertical step, 20 for the horizontal terms (`crates/top-madam/src/lib.rs`, note 9, `official`). The engine turns each source sample into a small quad with those numbers. The shape of a CEL therefore reaches the chip before it is rounded to pixels. This is the property that the Mega CD graphics chip has and the 32X does not ([32X and SVP study](32x-svp-hd-feasibility.md)).

The same drawing rule can run on a finer grid. Our scan converter asks whether the point `(x, y)` lies inside the quad, with half-open edges. With every coordinate multiplied by `S`, sub-sample `(0, 0)` of a pixel asks the same question about the same point. That sub-sample, called the **anchor** below, must equal the native pixel.

One detail prevents this from being automatic. The native edge crossing is truncated to 20 fraction bits before it is rounded up. The same division on scaled coordinates can truncate differently for a crossing that lies almost exactly on a pixel. The renderer uses the native crossing for the anchor column and still checks the result.

## 1. What to capture

| Record | Point in the pipeline | Data |
| --- | --- | --- |
| CEL start | After the CCB, preamble and palette words are committed, before the first sample (`commit_ccb_fetch`) | Latched flags, `PRE0`, `PRE1`, both `PIXC` halves, the 32 palette entries, `CCOBCTL0`, `REGCTL0` to `REGCTL3`, and the origin and steps in force. Inherited values are included, because a CCB can omit them |
| Register write during a CEL | At commit | Register and value. Software can change `CCOBCTL0`, `PIXC`, `REGCTL0` to `REGCTL3`, the palette and the geometry while a CEL is drawn |
| Source sample | Where the engine has decoded a sample (`process_decoded_sample`) | Raw 16-bit sample, its source address, column and row. This hides the packed, unpacked and `LRFORM` formats from the renderer |
| Frame buffer read | When a read for `PIXC` commits (`commit_fb_read`) | Address and the value read |
| Control result | Where the engine decides | Row skipped or CEL ended by super-clipping, wrong winding, fault, stop or range error |
| Other memory writes | At commit | CPU and DMA stores, as address ranges |
| VRAM page operations | At each step | Page load into the serial register, page store with its 32-bit mask, colour fill with its colour and mask, and serial register reset (`crates/top-madam/src/sport.rs`) |
| Displayed row | When the display list fetches a row (`capture_vdl_rows`) | Row addresses, width and parity, blanking, the CLUT and display control in force for the current and the previous row, and the dither noise state |

Control results come from the machine and are never computed again. For example, `TWD` ends a CEL on the winding of its first region that draws a native pixel. A finer grid can draw a sub-sample in an earlier region and decide differently.

**Size.** The Exact engine spends at least one 25 MHz tick on each source sample, so one 60 Hz field holds at most about 417,000 samples, or 0.8 MiB of raw values. The Fast CEL option can double that. The arena has a fixed size. On overflow the field is marked incomplete and shown native (ADR-0005 §7.2).

**Cost when off.** It must be zero, and the code already has the shape for it. The 3DO run loop takes a `Tap` type parameter with empty default methods (`crates/top-machine-tdo/src/debug.rs`). An ordinary run uses the unit type, and the calls compile to nothing. The capture is one more `Tap`, selected at a field cut. Three conditions apply:

- Each record is built behind its own constant of the tap, so that the arguments are not computed either. The existing `ENABLED` constant is the wrong one: it leaves the fast run loop and turns on CPU observation. A CEL capture alone must stay on the fast loop.
- The capture needs a separate compiled copy of the loop. ADR-0004 §8 limits those copies. The session already chooses between taps for guest faults and system-call traces, and multiplying the combinations is not acceptable. The proposal is one capture copy without the other two. A run that needs fault or system-call traces shows the native picture.
- The off path is checked against a build without the hooks, as ADR-0005 gate L requires.

The approved Play schedule (ADR-0026, P1) draws a whole list when it starts. That makes capture simpler, since no CPU write can fall between two samples of a list. The capture must work in both profiles and must never select one.

## 2. Enhancements

### Higher internal resolution

The renderer keeps a **shadow surface**: for a 16-bit location in RAM, an `S × S` tile of finer pixels and the native value that the tile belongs to. It replays the captured CELs in order and writes tiles. When a row is displayed, a pixel uses its tile if the tile is valid. Otherwise it uses the native pixel.

A tile is valid only while both of these hold:

1. No other writer touched the location since the tile was drawn.
2. The anchor equals the 16-bit value the machine holds there.

The second test is not enough by itself. It proves that the anchor is right and says nothing about the other sub-samples. A CPU clear that writes black over a black pixel would pass it and leave a stale fringe from an earlier edge. Every rule below therefore rests on a record of what happened, and the anchor test is only a second check.

A CEL can also cover part of a tile. An invalid tile has no usable content, so a partial write must not make it valid. A tile becomes valid only when all `S × S` sub-samples are defined: by a full write, or by a known flat value that fills the tile first. Two flat values are known without guessing: a colour fill of the page, and a value the machine read from that same location just before the write. MADAM has separate base addresses and widths for frame buffer reads and writes. A value read from another address says nothing about the pixel being written, so it never fills the destination tile. An edge drawn over a cleared page is then enhanced on both sides.

| What breaks it | How it is detected | Result |
| --- | --- | --- |
| The CPU draws or edits pixels | Write record on the location | Native for those pixels. The rest of the picture stays enhanced |
| Video or image data arrives by DMA | Write record | Native |
| A blend or shadow reads the destination | Frame buffer read record | The blend input is the tile at the read address, if that tile is valid and its anchor equals the value read. Otherwise the input is the read value for all sub-samples. The tile at the write address follows the full-tile rule above |
| A blend covers finer sub-samples of a pixel but not its anchor | No read record, because the machine never read that pixel | Use the tile at the read address if it is valid. Otherwise invalidate the destination tile |
| Registers change during a CEL | Register write record | The rest of that CEL is not enhanced, and the tiles it covers become invalid |
| A CEL uses the frame buffer as its source | Source address falls on valid tiles | First version: the native sample as one flat texel. Later: the source quad is split into the finer pixels |
| A page is copied through the serial register | Page records | The renderer keeps a tile copy of the serial register, taken at the load and dropped at its reset. On the store, a halfword with a full mask takes that tile, one with an empty mask keeps its own, and any partial mask invalidates |
| A page is filled with a colour | Page record | Full mask: a flat tile of that colour. Empty mask: unchanged. Partial mask: invalid |
| Software reads the frame buffer with the CPU | Not a problem | The machine reads its own native memory. A result written back is a CPU write |
| Point-fill CELs (`MARIA`) | Flag in the CEL start record | One pixel fills its whole tile. Scaling the points would leave holes |
| Anchor differs from the native pixel | Comparison | Native pixel, and a counter for diagnosis |
| A state is loaded or the timeline changes | Session event | All tiles are dropped. The picture is native until software draws again |

A failed test affects only its own pixel, so it does not force the whole field to native. The field check remains: the display filter run over the anchors must give the canonical field code for code. If it does not, the whole field is shown native (ADR-0005 §7.2).

**The display filter.** CLIO already produces two dots per pixel on each axis by interpolation, controlled by position bits that the CEL engine writes (`crates/top-clio/src/vdlp.rs`). A dot whose pixel has a valid tile takes a finer sample instead of the interpolated one. Every other dot keeps its canonical colour. Where the finer samples sit relative to the position bits is a presentation choice, recorded as [U-3826](../unknowns/U-3826-tdo-enhanced-sample-placement.md). Two samples per pixel match the 640-dot output of a 320-pixel row, so 2× gives 640 × 480 on NTSC.

**What the player gains.** Straight edges of rotated and perspective CELs, steadier motion of slow or distant objects, and more visible texels when a large texture is drawn small. Texels drawn large get cleaner borders and no new detail. Two adjacent CELs whose corners the software rounded to whole pixels keep that rounding.

**Cost.** At 2× each native pixel becomes four pixel operations and a tile of 16 bytes at 32 bits per sample. Covering all of the 1 MiB VRAM takes 8 MiB, and 4× takes 32 MiB. CEL drawing into DRAM adds to that, so tiles are allocated by page. The CPU cost has not been measured. It competes with a core whose speed is still the priority, which is why this work comes after the speed work.

### True-colour shading

`PIXC` multiplies a five-bit component by 1 to 8, divides it by 2 to 16 and drops the fraction (`lib.rs`, note 7). A component multiplied by 1/4 keeps 8 of its 32 levels, and at 1/16 only two. The finer renderer can keep the fraction, and blended layers then stop losing a bit each time.

- The benefit is limited to software that darkens or blends textured CELs. The shade is constant over a CEL, or chosen per texel, so there is no smooth ramp to repair. Undarkened CELs do not change.
- A normal frame buffer value goes through a palette of 32 entries per channel before it is shown. A fraction lies between two entries, and the renderer interpolates between them.
- Three cases keep the native colour, and the native anchor value cannot reveal any of them. A value whose three components are zero shows the background colour, keyed or not. A pixel on the bypass path does not use the palette at all. Palette entries that are not in rising order have no meaning between them.
- `PXOR`, wrap-around arithmetic and position bits taken from the blue channel depend on exact low bits. Those CELs keep native arithmetic.
- The anchor keeps a native 16-bit value beside the finer colour. The validity test uses that value.

It is not worth a separate feature. It needs the whole shadow surface, and once that exists the addition is small.

### Other results of the same capture

- **Texture filtering** is possible because each quad knows its neighbours. It blurs pixel art and causes halos at transparent texels. No work is proposed.
- **Texture replacement** has a natural key, the CEL source and its palette. It belongs to the pack format and is outside this issue.
- **Widescreen** needs the software to project and cull for a wider view. The capture cannot add objects that were never submitted. A change to the software is content or machine-altering under ADR-0005 §8.1.
- **CPU-drawn 3D and full-motion video** never pass through the CEL engine as geometry. The renderer has nothing to work with. How much released software this covers is not known: [U-3825](../unknowns/U-3825-tdo-cel-drawing-survey.md).

## 3. Renderer split

The machine always runs the exact interpreter and always produces the native field. A finer renderer only reads the draw list, so no GPU result can reach guest memory.

Metal is the first GPU target. It is not the first step. ADR-0005 §8.3 puts the first compositor on the CPU because its output can be checked by digest, and that reason still holds. The CPU renderer at 2× is both a usable feature and the reference for the Metal one.

| Part | Shared with later 3D consoles | Specific to the 3DO |
| --- | --- | --- |
| Draw list | Bounded arena, field boundaries, rewind by truncation, overflow flag | Record contents |
| Shadow surface | Address to tile, write invalidation, the full-tile rule, anchor test, page allocation, copy | Frame buffer order, where even and odd rows share a word, and the VRAM serial register |
| Acceptance | Per-pixel and per-field fallback, counters | Which filter must reproduce the field |
| Metal target | Off-screen target, ordered compute or raster passes, hand-over to the presenter | Quad coverage rule and `PIXC` arithmetic as shaders |
| Session | Option, integrity suspension, drop on timeline change | Display list geometry |

The [Jaguar note](jag-presentation-enhancements.md) uses the same shared parts. Consoles whose 3D chip draws quads by walking the source texture are close to the CEL case. A console with a triangle rasterizer and a depth buffer reuses the left column and nothing else.

Two points make the Metal renderer harder than drawing triangles. Each source sample is its own quad with a specified coverage rule, which the GPU's own triangle rule does not guarantee. Later CELs can also read what earlier ones wrote at the same pixel, so order matters. A compute pass in integer arithmetic, with work divided into screen tiles, answers both. This is a design hypothesis, and the prototype pull request exists to test it.

## 4. Integrity

The option is **informed presentation**: it reads draw commands, so ADR-0005 §8.1 puts it in that class whatever its name. It is off by default.

| Concern | Rule | ADR-0005 |
| --- | --- | --- |
| Guest computation | The capture receives values and has no way to write. State hash and both digests are equal with it on and off | §7.2, §8.3 |
| Digests | `VID2` and `AUD1` cover the canonical field. Enhanced output has no digest that is compared | §6 |
| Savestates | Shadow tiles and records are host data and are never serialized. A state from an enhanced session is an ordinary state | §7.2, §8.1 |
| Rewind and state load | A tap is invalid across a timeline change, so everything is dropped | §7.2 |
| Repeated and predicted passes | Records belong to the pass that made them. A discarded pass is truncated | §5.4 |
| Movies and netplay | The option is listed and is not part of compatibility. The same input replays with the native picture | §8.1, §10.5 |
| `Hardcore`, `Ranked` | Informed presentation is refused in an epoch | §10.3 |
| `Verify` | Refused by the same row. Verification compares canonical digests and has no use for it | §10.1, §10.3 |

The shadow surface lasts for several fields, unlike the picture of one field. A run-ahead driver that shows a predicted field would need a copy of it. The first version shows the native picture for predicted fields.

ADR-0026 calls a guest-visible change of CEL resolution machine-altering. This design has none.

One known problem must be settled first. Issue [#2167](https://github.com/Tower-of-Power/topemu/issues/2167) reports that one saved CPU field, and so the state hash, can depend on how the host ran the machine to a cut. The guest is not affected. The capture's state-hash test has to run on a path without that difference, or after the fix.

## 5. Cut list

Sizes are estimates in changed lines, tests included. Each pull request can be reviewed alone, and the feature is not visible until the fifth.

| # | Pull request | Size | Stop condition |
| --- | --- | --- | --- |
| 1 | `top-bus::av` CEL draw records and the 3DO capture tap, with equality tests on synthetic CEL lists | 700–1,000 | Off path differs from a build without hooks, or a digest changes with it on |
| 2 | Usage counters over a set of recorded runs, to answer U-3825 | 200–300 | CEL pixels turn out to be a small part of the displayed picture |
| 3 | Shared shadow surface and draw list in `top-enhance` | 600–900 | — |
| 4 | CPU CEL renderer: coverage, decoding and `PIXC` at scale `S`, with a scale-1 test against the native engine on synthetic lists | 1,200–1,800 | Scale-1 output does not match |
| 5 | Session and option: displayed rows, 2× output, fallback, integrity suspension | 600–900 | Measured cost breaks real time on the reference machine |
| 6 | Tiles as CEL source, and page copies through the serial register | 400–600 | — |
| 7 | True-colour `PIXC` | 300–500 | No visible gain on the class named above |
| 8 | Metal off-screen target and hand-over (ADR-0005 A5, ADR-0006 §3.1) | 800–1,200 | Needs the ADR amendment first |
| 9 | Metal CEL renderer at 2× and 4×, checked against the CPU renderer | 1,500–2,500 | Ordered compute is slower than the CPU renderer at 2× |

Pull requests 1 and 2 are the cheap test of the idea. Stop there if the counters are poor. Items 8 and 9 are not needed for a useful feature.

## What the shared contract needs

`top-enhance` today is written for the Mega CD: its journal, compositor and patches name MD layers. The 3DO needs these additions, and the Jaguar uses the same ones:

1. Draw records in `top-bus::av`, one module per family, as `md_layers` does for the MD. A chip crate cannot name a type from `top-enhance`.
2. A shadow surface keyed by guest address, independent of any console.
3. A finished enhanced frame as the renderer's output. `Patch` describes a dot of a 320-dot MD line.
4. A decision under ADR-0004 §8 about one extra compiled loop for the capture.
5. For the GPU step only, an off-screen target and a way for our own GPU frame to reach the presenter. `FramePacket::Hardware` currently means a hosted core's frame.

## References

1. [MADAM specification](../../crates/top-madam/src/lib.rs), notes 4 to 10, and [CEL engine](../../crates/top-madam/src/cel.rs).
2. [CLIO display processor](../../crates/top-clio/src/vdlp.rs), quirks 1 to 4, and [VRAM page transfers](../../crates/top-madam/src/sport.rs).
3. [ADR-0026](../adr/0026-3do-family.md), Play rule P1 and the #907 row.
4. Open hardware questions that limit exactness: [U-1031](../unknowns/U-1031-madam-pixc.md), [U-1032](../unknowns/U-1032-madam-cel-coverage.md), [U-1041](../unknowns/U-1041-madam-interpolation.md). The renderer follows the machine model on each, so a correction there must reach both.
