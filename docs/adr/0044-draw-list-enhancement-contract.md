<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0044 — The draw list: how an enhanced renderer sees what the machine drew

- Status: Accepted, with the 2026-12-23 and 2026-12-26 amendments below (list version 3)
- Date: 2026-12-23
- Deciders: owner, delegated to the architecture guardian, who set the
  direction of §2 when it launched this work; accepted under the code-rush
  rule of 2026-12-23 (no review before merge, one check afterwards)
- Inputs: [ADR-0004](0004-cpu-core-form.md) §8 (execution policies),
  [ADR-0005](0005-presentation-enhancement-integrity.md) §7, §8 and §10,
  [ADR-0042](0042-movie-container.md) (option value classes),
  [ADR-0043](0043-graphics-packs-and-content-overlays.md) §7.2 (`Tapped`),
  [ADR-0026](0026-3do-family.md), [ADR-0035](0035-atari-jaguar-family.md)
- Issues: #175 (enhancement layer and policy), #907 (3DO, higher internal CEL
  resolution), #809 (Jaguar, true-colour Gouraud and higher internal
  resolution)
- Amends: ADR-0004 §8 (one more subscription on the execution-policy
  parameter; no new kind of type parameter), ADR-0005 §7 (the layer tap is
  for tile systems; this is its sibling for systems that draw primitives
  into a framebuffer)

## Amendment (2026-12-26) — list version 3, bitmap spans

This resolves the scaled-bitmap question in #809 under rule 12. A shrinking
object can step over a source texel without storing its code anywhere. A
quad coloured by a store cannot describe that texel. The existing
`DRAW_LIST` subscription now also carries two line-compositor records and
a field boundary in `crates/top-bus/src/av/draw.rs`. The 3DO producer and the
meaning of its records are unchanged.

22. A line target identifies one physical bank. `Background` gives its
    uniform initial code. `Bitmap` carries a span of up to 16 source codes,
    an opacity mask, position, scale and row advance. Resolve indexed
    transparency before palette lookup. Repeat spans in object order.
    `Dot` still reports only an accepted store. A quad-only consumer drops
    a target when it sees a line-compositor record.
23. The Jaguar samples the bank at the handoff to display. The scan is a
    candidate for the visible prefix. Check it against the actual 16-bit
    codes retained by the canonical raster. A later write invalidates a
    range even when it stores the same code. A second segment, a missing
    clear, a lost prefix or an unsupported object keeps the line native.
24. The CPU compositor independently checks each object's first sample
    before horizontal reflection. This preserves the native phase even
    when the enhanced tile reverses its columns. Compare the composition
    of those samples with the stored and displayed words. A disagreement
    or a full arena discards the enhanced field. Rule 20 applies to all
    extra samples.
    The host-only vertical phase is documented in
    `crates/top-enhance/src/jag.rs` and U-3821.
25. `Tapped` has both `OBSERVED` and `STEPPED` clear. It preserves the
    selected Jaguar schedule, including inline Play passes. An active
    timing debugger or profiler gets the native picture. `FieldEnd` splits
    the record stream at Tom's raster boundary so Play can retain the next
    field's prefix when a publication cut spans both. A zero-dot scan
    consumes a pass without displaying it.

The Jaguar producer, compositor and session are in
`crates/top-core/src/jag/draw.rs`, `crates/top-enhance/src/jag.rs` and
`crates/top-session/src/jag/presentation/objects.rs`. Cost and software
coverage are **UNVERIFIED**. Transform blits still require the survey in
U-3820.

## Amendment (2026-12-23) — list version 2: the scanned line

The first producer showed what §4 left open: rule 13 compares a sample with
"the code the display reads", and a session has no such code. The 3DO field
it receives holds colours after the display's colour table, not framebuffer
words. Version 2 of the list closes that in the kernel, so that what remains
for a family is session code only.

17. `Observer::scan(Scan, &[u8])` reports each raster line the display read
    from guest memory: the line, the address of its first dot, the number of
    dots, and the codes themselves as the machine read them. It belongs to
    the same subscription, `DRAW_LIST`. The 3DO board emits it where the
    display list captures a row (`crates/top-machine-tdo/src/machine.rs`).
18. The codes of a `Scan` are the native samples of rule 13. They are taken
    when the display reads the row, so a dot the guest redraws later in the
    field is compared with what was shown, not with what memory holds
    afterwards.
19. **Finding the dot.** The family's session code turns the address of a
    `Scan` into a surface and a dot with the family's own addressing rule
    (`Canvas::surfaces` lists the surfaces the canvas holds). For the 3DO:
    a word holds two dots of two consecutive lines, so with `d = address −
    surface`, the dot is `(d / 4) mod width` and the line is `2 × ((d / 4) /
    width) + ((d / 2) mod 2)`.
20. **Finding the colour.** A session does not repeat the display's colour
    path. On each line, every native dot pairs a code (from the `Scan`) with
    the colour the machine showed for it (from the canonical field). A
    sample is painted in the colour that its code has on the same line. A
    code with no such witness, or with two different colours on the line
    (a colour table that changes inside the line, or a mode that mixes
    neighbouring dots), is not painted: the native colour of the dot is
    used. No colour is computed that the machine did not show.
21. `DrawList` keeps the scanned lines until the painter has used them.
    `Canvas::resolve` folds and drops the draw records only.

**State of the first implementation** (code rush of 2026-12-23, nothing
compiled when it merged):

| piece | state |
|---|---|
| contract, list, `Observer::draw` and `Observer::scan` | merged |
| software rasterizer and rewindable list (`top-enhance`) | merged, unit tests owed a run |
| 3DO producer: CEL writes and scanned lines | merged, machine-equality test owed a run |
| 3DO option, `Tapped` arm of the session and painter (rules 19 and 20) | not written; #907 |
| `Clear` from SPORT and CPU writes on the 3DO | not written |
| Jaguar producer | not written; #809 |

## Context

ADR-0005 §8 names "HD ASIC rendering" as informed presentation and §7 gives
tile systems a layer tap. A framebuffer system has no layers: the 3DO CEL
engine and the Jaguar blitter and object processor write dots into guest
memory, and the display reads that memory later. "A framebuffer carries no
tile or polygon identity and none is inferred" (ADR-0005 §7.1).

What the code has today:

- One enhancement of this kind exists, the Mega CD graphics operation at a
  higher resolution. The core hands each operation to the presentation
  observer through `Observer::mcd_stamp`, gated by the constant
  `Observer::MCD_STAMPS` (`crates/top-bus/src/lib.rs`,
  `crates/top-core/src/mcd/graphics.rs`). The session runs the field under
  `Tapped` (`crates/top-core/src/exec.rs`), `top-enhance` keeps a rewindable
  journal and renders, and the session paints the result over an enlarged
  copy of the native surface (`crates/top-session/src/hd.rs`).
- That hook is one method with a Mega CD type. A second family that wants
  the same thing has two bad choices: add its own method and its own record
  type to the kernel trait, then its own renderer plumbing, or copy the part
  of its run loop that reaches the drawing chip and run it twice.

*Failing scenario.* The 3DO work of #907 needs every textured quad the CEL
engine projects. The engine is resumable per bus beat and shares the bus
with the CPU (`crates/top-madam/src/cel.rs`,
`crates/top-machine-tdo/src/machine.rs`). A session that wanted the quads
without a kernel hook would have to re-walk the CCB list from RAM after the
field, when the guest has already overwritten part of it, or step a second
machine. Both guess, and the second doubles the cost.

## Decision

### 1. Authority

1. The machine is the only authority. It computes the same state, to the
   bit, whether or not anybody listens. The enhanced picture is a second,
   presentation-only output. Nothing computed from it returns to the
   machine.
2. Savestates, movies, netplay and every hash and digest do not contain the
   draw list or the enhanced picture. After a state load or any change of
   timeline the enhanced picture is dropped and the native picture is shown
   until the guest draws again.
3. The enhanced renderer lives outside `top-core`: in `top-enhance`, which
   may not depend on `top-core` (`tools/arch_lint.py`). It receives values.

### 2. The contract: one subscription on the kernel observer

4. `top_bus::Observer` gains a subscription, in the form the trait already
   uses:

   ```rust
   const DRAW_LIST: bool = false;
   fn draw(&mut self, _record: av::draw::DrawRecord) {}
   ```

   A producer guards every record with
   `if X::Obs::DRAW_LIST && let Some(obs) = exec.exec.observer()`, the guard
   `MCD_STAMPS` uses. With the constant false the branch and everything it
   reads fold away. `Play` carries `Silent`, so `Play` has no draw-list code.
5. A session that shows an enhanced picture runs the displayed field under
   `Tapped` with one presentation observer per composition (ADR-0043 §7.2
   counts the instantiations). Hidden frames (run-ahead, rollback) run
   `Play`.
6. The observer must be rewindable (`top_core::Rewind`): a discarded pass
   truncates the list to its mark. A list is therefore append-only.
7. A producer builds records from values it already computed or from a
   passive read of its chip. It never writes machine state, never changes
   the order or the time of a bus beat, and reads memory only through
   readers that stamp nothing.

### 3. The list

8. The list is defined in `top_bus::av::draw`, version
   `DRAW_LIST_VERSION = 1` (2 since the amendment above). Records are plain `Copy` integers with no
   reference to machine types, so the same list can feed a software
   rasterizer or a GPU one (Metal first). Version 1 has four records:

   | record | meaning |
   |---|---|
   | `Target` | the surface the following records draw into: a producer-chosen id, its size in dots, the inclusive clip, and the number of fractional bits of quad coordinates |
   | `Quad` | one flat-coloured quadrilateral the machine projected: four corners in surface dots with fractional bits, and two flags (`flat`, `spread`) |
   | `Dot` | one dot the machine stored through the current quad: its position and the code stored |
   | `Clear` | a rectangle of the surface was written by something the list does not describe; a renderer forgets what it knew there |

9. **The native sample is the top-left sample of a dot.** A renderer at
   scale *n* keeps *n*×*n* samples per native dot. Sample (0, 0) is written
   only by a `Dot` record and always holds the code the machine stored. The
   other samples are the enhancement.
10. `Quad.flat` says the stored code does not depend on what was in the
    surface before (no read-modify-write). `Quad.spread` says the renderer
    may also fill samples of dots the machine did not write, when they lie
    inside the quad: the producer sets it only for a flat quad with no
    winding or point rule that could cull part of it. Without `spread`, a
    renderer touches only the samples of dots that have a `Dot` record.
11. A code is the value in the surface's own format (for the 3DO the 16-bit
    framebuffer word). The list carries no host colour. The family's
    presentation code turns codes into colours the way it does for the
    native picture, so a display-time colour table applies to both.
12. Version 1 has no texture record and no shading record. A quad is one
    source texel or one flat span. Gouraud interpolation at true colour
    (#809) needs per-corner colour and is version 2; adding a record kind
    or a field bumps `DRAW_LIST_VERSION`. The list is host data and is
    never stored, so a bump has no compatibility cost.

### 4. Showing it

13. **Verification before display.** A dot of the enhanced picture is shown
    only if its sample (0, 0) equals the code the display reads from the
    native surface at that dot. Otherwise the native dot is shown enlarged.
    This is the rule of ADR-0005 §7.2 for a framebuffer: memory the CPU
    wrote, a surface that was copied or flashed, and a state that was
    loaded all fall back without guessing.
14. The enhanced picture never has more dots of information than the guest
    supplied. A texel has a sharper edge, not more detail.

### 5. Options and integrity

15. Every enhancement is an option of the family, off by default, of the
    informed-presentation class (ADR-0005 §8.1). In code that is
    `OptionDescriptor::enhancement =
    Some(EnhancementClass::InformedPresentation)` in `top-host-api` today,
    and value class 5 of the option schema of ADR-0042 when that schema
    lands. The integrity gate of ADR-0005 §10 locks it to its default under
    a claim. At its default it shows the native picture and is not listed.
16. The option changes at a frame cut and takes effect for the next whole
    field (ADR-0005 §7.3). It never needs a restart.

### 6. Where the code lives

| piece | crate |
|---|---|
| `DrawRecord`, `DRAW_LIST_VERSION`, the `Observer` subscription | `top-bus` |
| the tap in each producer | the family's board in `top-core`, plus at most a passive accessor in the chip crate |
| the rewindable list and the software rasterizer | `top-enhance` |
| the option, the `Tapped` arm and the painter | the family's session module in `top-session` |
| a GPU rasterizer, later | a video backend crate, fed the same list |

The first producer is the 3DO CEL engine, tapped at the one place the board
commits a CEL beat (`TdoMachine::commit_cel_beat`). The Jaguar follows with
the same four records from the blitter's inner loop.

## Consequences

- A new family costs one tap and no kernel change. The Mega CD hook stays
  as it is; it may move to the list later.
- **Savestate identity:** none. No `Pod`, chunk or lock row changes.
- **Determinism:** none inside `top-core`. The rasterizer is integer only.
- **Speed:** nothing under `Play`. Under `Tapped` the cost per CEL dot is
  one passive read of the chip and up to two records; unmeasured (U-3691).
- **Limit of the first producer.** The board-level tap sees a quad when it
  writes a dot. A texel smaller than a dot that covers no top-left sample
  is not in the list, so a minified CEL gains edges but not the texels the
  machine skipped (U-3692).

## Alternatives considered

- **A second generic parameter (`DrawSink`) on the run loop.** It is a
  fourth kind of type parameter (ADR-0004 §8 allows three) and doubles the
  instantiations of every composition that draws. The observer already is
  the execution-policy parameter and already reaches these call sites.
- **A per-family hook and record type on `Observer`**, as `mcd_stamp` is.
  It works once. With five framebuffer families it puts five families'
  types in the kernel trait and gives a GPU backend five lists to
  understand.
- **A second look at the machine: replay the field, or re-read guest
  memory after it.** The guest overwrites its draw commands within the
  field, and a replay costs a second machine run. Nothing guarantees the
  second look sees what the first run drew.
- **Rendering at a higher resolution inside the machine**, with the big
  framebuffer in machine state. It makes the enhancement part of every
  state and hash, and a read-back of the framebuffer by the guest would
  then depend on the option.
- **A buffer inside the chip, always filled.** Not free under `Play`, and
  host data would sit beside serialized state.
- **Carrying textures and blend equations in version 1.** The 3DO pixel
  processor is specific enough that a neutral description of it is a
  design of its own. Version 1 carries results (codes) and geometry, which
  is enough for edges at sub-dot precision.

## Acceptance tests

1. Machine hash equal with the draw list on and off, on a field that draws
   CELs (`crates/top-machine-tdo/src/cel_tests.rs`).
2. The list of that field is not empty and every `Dot` matches a pixel
   write the machine made.
3. Rasterizer unit tests in `top-enhance`: sample (0, 0) equals the `Dot`
   code; a quad without `spread` touches no dot without a `Dot` record;
   `Clear` forgets; a verification mismatch yields the native dot.
4. The option is `InformedPresentation`, off by default and locked by the
   integrity gate (session test).

## Unverified and open questions

- **UNVERIFIED:** nothing in this ADR's first implementation was compiled
  or run when it merged (code rush of 2026-12-23). The ledger of that run
  lists the commands that check it.
- Frame cost of the 3DO list under `Tapped`:
  [U-3691](../unknowns/U-3691-tdo-draw-list-cost.md).
- Texels that write no dot are not in the list:
  [U-3692](../unknowns/U-3692-tdo-draw-list-subdot-texels.md).
- Whether the Jaguar object processor's scaled bitmaps fit `Quad` or need a
  span record is decided by the thread that takes #809.
