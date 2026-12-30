<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0063 — Video frame contract: views, interlace and unusual rasters

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation.
  Note of 2026-12-30 in §12.7: shared code and a table of rates in
  [ADR-0098](0098-guest-posted-frames-and-unusual-rates.md)
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3188, #3205, epic #3062; the gaps cd32 3, channelf 5, n64 G8,
  ngage 8, odyssey K4, odyssey2 5, pippin K10, psx KG5 and vb K1 to K3 in
  `docs/research/<system>/plan.md`; [ADR-0046](0046-virtual-boy-family.md) §4
  (Virtual Boy); [ADR-0040](0040-multi-machine-bench.md),
  [ADR-0042](0042-movie-container.md), [ADR-0044](0044-draw-list-enhancement-contract.md)
- Amends: [ADR-0005](0005-presentation-enhancement-integrity.md) §3.1, §5.3
  and §6; [ADR-0030](0030-pixelcode-and-source-id.md) (pixel layouts);
  accepts [ADR-0031](0031-wide-timebase-and-video-spans.md)

## Context

A canonical field (`top_bus::av::Field`) is a list of raster lines, each a list
of timed spans of codes. That already carries more than the issues assume. What
is missing is small:

| Need | On main | Missing |
| --- | --- | --- |
| Two eyes in one frame | one field per frame; `FieldWriter::append` joins spans of equal `raster` | views |
| Interlace | `Parity` on every field | one deinterlacer; today there are three (§4) |
| Mixed resolution, guest line count | each `Span` has its own `period`; a field has any number of lines | rules for the host picture |
| Direct colour | RGB888 for two sources | a classification for 12, 15 and 16 bits |
| Light without colour | nothing | a pixel layout |
| No dot clock, broken lines | `period` is any u64; `FieldCut` | rules only |
| PAL-M | `Ntsc`, `Pal`, `Secam` | one value |

*Failing scenario.* The Virtual Boy delivers row 0 of the left eye and then
row 0 of the right eye. Both have `raster` 0, so the writer treats the second as
a continuation of the first line. Sending the eyes as two fields instead makes
every consumer replace one picture with the other.

## Decision

### 1. ADR-0031 is accepted as written

| Part of ADR-0031 | On main |
| --- | --- |
| u64 clock period and phase | yes: `ClockDef` (`crates/top-time/src/lib.rs:484`) |
| u64 `Span`, `SourceSpan`, `FieldCut`, re-exported to the host | yes: `crates/top-bus/src/av.rs`, `crates/top-host-api/src/av.rs:131` |
| VID2, or VID3 when a start or period passes u32 | yes: `Field::digest`, with tests at the boundary |
| Strict VID2 writer for ADR-0017; NESV refuses wide spans | yes: `Field::write_vid2`, `write_nesv` |
| VID3 for a field of several sources with a select track | yes, since step 8 of §11: `muxed_video_digest` |
| Rebase policy for a 14.9-hour horizon | **no**; ADR-0031 leaves it to a board that needs it |

The one user of the muxed digest, the Atari 7800, never has a wide span, so its
digests are unchanged. ADR-0030 has the same formal status and is accepted
with the amendment of §6.

*Rejected:* a new span type for the new systems. No request needs one.

### 2. Views

**2.1 Where the index lives.** Beside the position in the producer's call, and
as the order of a *frame set* afterwards. Fields, lines and spans do not change.

```rust
// top-bus::av
pub struct ViewId(pub u8);            // ViewId::FIRST is 0
pub enum ViewSet { Single, StereoPair }   // StereoPair: 0 left, 1 right

trait FrameSink {
    /// A line segment of one view. A sink that knows no views keeps the first.
    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        if view == ViewId::FIRST { self.raster_span(origin, span, codes); }
    }
}

/// One `FieldWriter` per view. `Retain::Mark` is `[FieldPrefix; N]`.
pub struct ViewWriter<'a, const N: usize> { /* [FieldWriter<'a>; N] */ }

/// One frame: one info, one source, one field per view, in view order.
pub struct FrameSet<'a> { pub info: FieldInfo, pub source: SourceId, pub views: &'a [Field<'a>] }
```

1. A set has one `FieldInfo`: one frame number, one interval, one completeness.
   It is complete only if every view is. A dark view is delivered as dark rows,
   never left out.
2. A machine declares its `ViewSet`. It is constant for a composition.
3. `AvSink` and every wrapper that forwards calls by hand forward `view_span`.
   A stereo family's own sinks override it; the default would drop an eye.
4. Shutter glasses (`ShutterEye`) stay `Single`: those consoles show one picture
   per field and alternate the eyes. They share the composition code (2.4).

**2.2 One view costs nothing.** A single-view machine never calls `view_span`
and never builds a set. Proof required of the first pull request:

| Claim | Proof |
| --- | --- |
| Types unchanged | size assertions for `Span`, `SourceSpan`, `SourceLine`, `FieldInfo` and `FieldPrefix`, at today's values |
| Digests unchanged | the VID2 and VID3 tests of `top-bus` pass unedited; `FrameSet::digest` returns `None` for fewer than two views |
| Saved layouts unchanged | no file under `schemas/` and no identity test in the diff |

**2.3 What each consumer gets**

| Consumer | Two-view frame |
| --- | --- |
| Digest | a new stream, `VMV1` (below). `FrameDigests::vid2` holds its u64; the name stays |
| Movie (ADR-0042) | the anchor's `video:u64` holds that digest. No layout change. Views and composition are not recorded |
| Host API | one composed `FrameRef` in `VideoOut::Software`, as for any machine |
| Runtime mailbox, presenter, shaders, libretro | unchanged |
| Screenshot | the composed picture, as shown. Side by side keeps both eyes whole |
| Bench (ADR-0040) and compare view | each seat composes with its own options. A seat is still one picture |
| Rewind and paused session | the session keeps both views in memory, so that a changed option applies to a still picture. Never in a file |

```text
VMV1 := "VMV1" ‖ nviews:u8 ‖ for each view, ascending:
            view:u8 ‖ at:u64 ‖ the complete VID2 or VID3 stream of its field
at   := origin of the view's first line − FieldInfo.start, in reference ticks
```

`at` is there because VID2 holds span starts relative to their line. Without it
the digest would not show when each eye was lit.

**2.4 Composition** is final presentation (ADR-0005 §8): integer, before
scaling, in `top-session`. `video/anaglyph.rs`, which the Master System and the
NES already use, becomes `video/stereo.rs` and also takes a pair that arrives in
one frame.

| Key | Values | Default |
| --- | --- | --- |
| `vb.3d` | `left`, `right`, `side-by-side`, `anaglyph-red-blue`, `anaglyph-red-cyan`, `anaglyph-green-magenta` | `left` |
| `vb.swap_eyes` | `off`, `on` | `off` |
| `vb.tint` | `red`, `white` | `red` |

- The value names are the ones in use. `top_sms_3d`, `top_sms_glasses`,
  `top_sms_swap_eyes`, `top_sms_anaglyph_colour` and `nes.3d` keep their keys,
  values, defaults and output. A later stereo family uses `<family>.3d`.
- The options are in the family's session schema, live, and of class
  `FinalPresentation`. Text goes in `locales/<lang>/vb.ftl`.
- **Anaglyph composes light, not tinted colour.** Each eye's light drives its
  own lens colours and `vb.tint` is ignored. A red picture seen through a cyan
  lens would be black.
- Side by side doubles the width and the aspect, as `nes.3d` does.

*Rejected:*

| Alternative | Why not |
| --- | --- |
| View in `Span` | it would fit in padding, but every producer writes `Span` literals, and each consumer would have to separate views before it can use a line |
| View in `FieldInfo`, two fields per frame | two frame numbers or two fields with one number; mailbox, movie marks and digests all assume one per frame |
| One packed picture | the packed layout would stay in digests for ever (ADR-0046 §4.3) |
| A `VideoOut` variant with a pair of frames | every host, the mailbox and the libretro adapter would need stereo code to show one picture. A head-mounted output can add a pair later without a change here |

### 3. Column scan: rows, no direction

The Virtual Boy delivers **224 row spans per view**, as ADR-0046 §4.4 says.

1. Every row of an eye has the same `origin`: the end of that eye's window.
2. The row is one span of 384 codes with `start` 0 and `period` 1. The period is
   an index step, not a time: the row is a snapshot. A source that does this
   says so in its header, and no beam position is derived from its spans.
3. Column times are debugger events of the family, not evidence.

*Rejected:* a direction on `Span`. Every painter, digest and layer tool would
need a second case for one machine, and the brightness of a column is already
in the code of each dot.

### 4. Interlace

1. **The field is the unit.** One emulated field is one `Field`, one digest and
   one frame cut. Nothing canonical is woven.
2. **`Parity` is a place, not a counter.** `Even` holds the upper row of each
   pair (frame row 2r), `Odd` the lower (2r + 1). `Progressive` is 240p, and
   also a real 480-line progressive scan. A family whose register counts the
   other way maps it. The Mega Drive, SNES and PC-FX presenters already agree.
3. **A change while running** needs no event. The parity of the next field
   changes, the height of the host picture may change, `AvInfo::max_height`
   covers the woven height from launch, and `aspect` stays. Weave history is
   dropped at any change of parity mode, width, standard or frame number
   sequence, and after an unaligned or incomplete field.
4. **One deinterlacer**, `top_gfx::deinterlace`: `Bob`, `Weave`, `Single`. It is
   the code of `crates/top-libretro/src/ffi/video.rs`, moved. The desktop calls
   it in `FrameReceiver` after resolving a picture. A field lost in the mailbox
   breaks the sequence, so that picture is bobbed.
5. **One option**, `interlace`, defined in `top-gfx` as the dither option is.
   A session offers it in its schema, and a session that does not is passed
   through. New families offer it with `bob` as the default (ADR-0005 §5.3) and
   never weave by themselves.

   *Note, 2026-12-24 (step 6):* the key is `<family>.interlace`, first
   `tdo.interlace`. Saved options share one flat list of keys, so one key could
   not have a different default in each family. When the session has no use for
   the option, the desktop owns the row, as it does for the dither option.

| Family | Today | Under this ADR |
| --- | --- | --- |
| Mega Drive family, libretro | `md_interlace`: `bob` (default), `weave`, `single` | same key, values, default and bytes |
| Mega Drive family, desktop | the option exists but nothing reads it; the native field is shown | `bob` and `single` still show the native field, because bob only repeats its rows. `weave` starts to work |
| SNES | no option; the session fills a 448 or 478-row picture, two rows per line in 240p and alternate rows in interlace | same picture, now made by the shared code: `snes.interlace` offered, default `weave` |
| PC-FX | no option; the session weaves into 480 rows | unchanged, option not offered |
| 3DO | no option; each 240 or 288-row field shown alone | `tdo.interlace` offered, default `weave` (`single` before 2026-12-25, see the note) |

SNES and PC-FX may move to the shared code later, each in its own pull request
that shows which pictures change.

*Note, 2026-12-24 (#3664):* SNES has moved. Its session hands out a progressive
picture with doubled rows and an interlaced field with one row per line. One
picture changes: the first interlaced field after a progressive picture repeats
its own rows, where the session kept rows of the older picture.

*Note, 2026-12-25:* the 3DO default on the desktop is now `weave`. `single` was
only the picture of before step 6. CLIO blends the rows of one field with the
line above, so the two fields differ on a still screen, and with `single` or
`bob` it shakes at the field rate. Weave combs in motion.

The upper field of a family with an interlaced picture:

| Family | Upper field | How sure |
| --- | --- | --- |
| 3DO | the blended one, `F0` = 1. The canonical parity is the value of `F0` (0 `Even`, 1 `Odd`). The parity of the host picture is derived from it in `top-session` (`tdo/presentation.rs`): blended field `Even`, plain field `Odd` | Row order: `high`, US 5,481,275, Fig. 2. That the blended field is the one with `F0` = 1 rests on our measurement of four still screens, see [U-1043](../unknowns/U-1043-madam-video-raster.md) |

*Rejected:* a woven canonical frame (it would hold half of an older field and
halve the cut rate); a deinterlacer per family (three exist, with different
history rules); renaming `md_interlace` (it would lose saved choices).

### 5. Resolution, line count and the visible window

1. **Canonical.** Emit every raster line the source drives, with the period each
   part of the line really has. A line may mix periods. The number of lines is
   what the guest programmed, up to the family's `FIELD_MAX` (ADR-0005 §2.1).
2. **Host width.** If all visible spans of a field share one period, the width is
   the native dot count. Otherwise a cell is the greatest common divisor of
   the periods and starts present, and each dot covers whole cells. The width may
   change between fields. `AvInfo::max_width` bounds it; if the common cell
   would pass the bound, dots are sampled at cell centres, as `Surface` does.
3. **Host height** is the visible window. The window is a rectangle chosen by the
   family's session, documented there, from the standard and not from the
   guest's display registers. Lines or dots the guest did not drive are blank.
   The window may differ by console model and by video standard, **never by a
   guest register**. It only cuts the host picture: the full canonical field
   stays available to evidence screenshots and to the debugger.
4. **Rows of several scanlines** (Channel F, four) are emitted as that many
   lines. A write in the middle of a row is then shown where it happened. The
   native row count goes to `OwnedFrame::set_integer_lines`.

| Case | Result |
| --- | --- |
| cd32: 140, 70 and 35 ns dots | cell 35 ns in a mixed field, native width otherwise |
| psx: dot periods 10, 8, 7, 5, 4 clocks | one mode per field: native width; 10 and 8 mixed: cell of 2 clocks |
| channelf: 128 × 64 cells, 264 lines | all scanlines canonical; window and aspect in the session |
| pippin: 640 × 480 | `Progressive`, 480 lines. The television variant is a machine output setting that emits fields |
| ngage: 176 × 208 | `Progressive`, already upright |

*Rejected:* a repeat count on `SourceLine` (it changes VID2 to save a few
kilobytes); always the finest grid (2,560 dots per line for psx); a windowed
`Aperture` value (it is not hashed, so it would be a second, unchecked truth).

### 6. Pixel codes

`SourceId::uses_rgb888` becomes `SourceId::layout()`, an exhaustive match:

| Layout | Bits 0–23 | Blank | For |
| --- | --- | --- | --- |
| `Native` (every source of today except the two below) | the source's own code and flags; colour in 0–14 | bit 18 or source flag | 12-bit (ngage) in 0–11; 15-bit in 0–14 |
| `Rgb888` (`TdoClio`, `JagTom`) | R, G, B | bit 31 | 24-bit sources, and any source that can switch to 24 bits |
| `Light` (new) | amount of light, 0 is dark | bit 31 | one-colour sources |

Bits 24–30 stay the source tag.

1. **The code is what the source drives at its digital output**, not what
   memory holds. A source that has a 24-bit mode uses `Rgb888` in all modes and
   widens 15 bits as its hardware does; the family ADR gives that rule.
2. A 16-bit native code (565, or a colour space that is not RGB) does not fit
   beside the legacy flags. It takes a sample-only tag with its own decoder, as
   `JagTomNative` does.
3. **`Light` is a number in the source's unit.** The family ADR fixes the unit
   and the largest code. The largest code and the code that means full
   brightness are two different numbers, and the second belongs to the profile.
   Turning light into brightness is a versioned profile in the session, a line
   that saturates or a table, so a new measurement changes no digest.
4. **Bit 31 is the blank flag of `Light`.** A blank sample has bits 0 to 23 zero
   and means that the source drove no picture level at all, such as sync. It is
   shown as dark. A source with no blanking inside its delivered rows never sets
   the flag. For the Virtual Boy, dark is light 0 with bit 31 clear: an unlit
   pixel, a display that is off and a frame that is not shown are all code 0.

| Source | Unit | Values |
| --- | --- | --- |
| Virtual Boy | 5 ns lit in this frame | codes 0 to 10,240, proportional to time (ADR-0046 §4.1). The brightness profile saturates: v1 is `min(code, 128) / 128`, linear light, before the display transfer. The 128 is documented as approximate and the curve below it is unmeasured ([U-4126](../unknowns/U-4126-vb-brightness-to-light.md)) |
| Odyssey | level number, table | blank bit: sync; 1: background grey; 2: spot. The grey is unmeasured ([U-4250](../unknowns/U-4250-odyssey-video-levels.md)) |

*Rejected:* light written as grey RGB888 (10,240 steps do not fit in 8 bits); a
palette index with a fixed palette (wrong for Virtual Boy fades); expanding
every direct colour to 24 bits in the core (it hides the width the DAC had).

### 7. No dot clock, and fields that end inside a line

Nothing is added. The rules for `odyssey`:

1. A segment of constant level is one span with **one code** and `period` equal
   to its length in ticks. Edges can fall on any tick.
2. A field ends at the vertical edge, wherever that is in a line. The line is
   then two records, one in each field (ADR-0005 §2.1, rule 5). `aligned` is
   true, because the cut is the field edge. `start_cut` carries the offset.
3. The presenter places lines by raster number and does not draw the fraction
   of a line. `Parity` stays `Progressive`: the offset drifts and is not half a
   line.
4. The host width is a constant of the session. The common-divisor rule of §5 is
   for sources with dot clocks.

*Rejected:* a sample grid in the machine (it invents a resolution); fractional
line numbers (every line consumer pays for one optional profile,
[U-4243](../unknowns/U-4243-odyssey-vertical-lock.md)).

### 8. PAL-M

Append `VideoStandard::PalM`: 60 Hz scanning with PAL colour. It selects a
colour profile, a composite filter and a label. **It never selects a clock, a
line count or a console model**; the machine profile does. `VideoStandard` gains
`fields_per_second_class()` (`Hz60` for `Ntsc` and `PalM`, `Hz50` otherwise) for
code that asks "50 or 60" by comparing with `Pal`. Families that do not have the
variant refuse it at launch.

*Rejected:* a second field for the colour system. Four combinations exist and
one enum names them.

### 9. Left to other issues

| Issue | Keeps |
| --- | --- |
| #3230 | frames without a raster, repeats, several posts in a field, unusual rates: now §12 |
| #3258 | orientation, turning while running, panel icons |
| #3302 | a part with its own screen. It is a second surface with its own rate, not a view |
| #3321 | beam position and pointers, including the light-gun part of psx KG5 |
| #3175, #3167 | draw-list triangles, GPU rendering. The draw list describes surfaces and does not change here |

### 10. State and wire identity

| Item | Change | Rule |
| --- | --- | --- |
| Saved layouts, `schemas/*.lock`, epochs | none | output types have no state codec |
| `top_bus::av::SourceId` | `VbVip` appended. The `SourceId` in `crates/top-bus/src/lib.rs` is the observer's and does not change | next free number at merge; existing values fixed |
| `VideoStandard` | `PalM` appended | no numeric form. A family that saves a standard keeps its own bytes (Atari 2600: 0, 1, 2) |
| `ViewId`, `ViewSet`, `PixelLayout` | new | a view number and its eye never change |
| Digest streams | `VMV1` added | VID2, VID3, NESV and MLD1 are frozen. A change is a new tag |
| `HostEvent` wire, movie container | none | options travel in the existing event |
| Option keys | `vb.3d`, `vb.swap_eyes`, `vb.tint`, `<family>.interlace` | append-only; `md_interlace` stays |

### 11. Order of work

Each step is one pull request and leaves main green.

| # | Content | Crates built |
| --- | --- | --- |
| 1 | `ViewId`, `ViewSet`, `view_span`, `ViewWriter`, `FrameSet`, `VMV1`; ADR-0030 and ADR-0031 marked accepted | `top-bus`, `top-core` |
| 2 | `PixelLayout`, `Light`, `SourceId::VbVip` | `top-bus`, `top-core`, `top-session` |
| 3 | `video/stereo.rs`: pairs in one frame, light profiles; SMS and NES output unchanged | `top-session` |
| 4 | Virtual Boy joins the kernel and gets its session (its own family's work) | its machine crate, `top-systems`, `top-session`, `top-runtime` |
| 5 | Deinterlacer moved to `top-gfx` | `top-gfx`, `top-libretro` |
| 6 | Desktop uses it; `interlace` option; 3DO offers it | `top-gfx`, `top-session`, `top-runtime`, `top-app` |
| 7 | `VideoStandard::PalM` | `top-bus`, `top-core`, `top-content`, `top-session` |
| 8 | VID3 for muxed fields | `top-bus` |
| 9 | Common-cell width of §5 (`video::grid::CellGrid`). cd32 or psx, whichever has a session first, is its first user | `top-session` |

The Virtual Boy needs steps 1 to 3. Steps 5 to 9 are independent of them.

### 12. Posted frames, repeated pictures and the frame step (#3230)

*Accepted, 2026-12-24, by the architecture guardian under the owner's delegation.*
Today "field" means two things: what the machine shows, and what one `run_frame`
call runs. For a raster machine they are the same. For Zeebo, which has no raster,
and for a WonderSwan program that ends a frame after one line, they are not. This
section separates them.

- **Field**: a picture that the machine delivers (ADR-0005).
- **Frame step**: what one `run_frame` call runs. Frame advance, rewind, run-ahead,
  achievements and movies count frame steps. They already do; only the name is new.
  It is not a processor step, the kernel's `SingleStep` or a step of 12.7.

**12.1 Where a frame step ends.** It is a function of guest time and nothing else, never
of the display, the host's speed or an option.

1. **Raster machine:** at the end of a field, as today. A field that is short
   does not always end one. The end of a field ends the frame step only if the
   field's start and end are in different cells of length `G`:
   `start / G != end / G`, in integers.
   - `G` is the nominal field in ticks divided by two, rounded down. The nominal field
     is the constant that the family already gives: `fixed_vsync_field().ticks`, or its
     equal in the family's timing module.
   - Ticks count from the zero of the time that the machine's cuts carry. A reset that is
     a power cycle moves the cells only if it restarts that time; otherwise they go on.
   - A field of `G` or more always ends a frame step. So a family whose fields cannot
     be shorter, such as the Virtual Boy, does not write the test at all. A family
     on main keeps its frame steps as they are, also where a program can make short
     fields (Atari 2600), because the test would change how its movies and rewind count.
   - Shorter fields are joined until the first one that crosses a cell. There are
     never more than two frame steps in one nominal field, whatever the program does.
   - The test needs only the ends of two consecutive fields. A run that stops and
     resumes inside a frame step therefore ends it on the same tick. A family that uses
     the test can tell the start of the current field after a load.
2. **Machine without a raster:** at each edge of a fixed grid, whether the program
   posted or not. The family's ADR gives the grid. Zeebo's is 60000/1001 Hz.

*On the bench* (ADR-0040), two machines side by side advance by guest time and each
ends its own frame steps. Nothing in this section makes one side wait for a frame step of
the other, and a side that is held keeps its own count.

**12.2 Which picture a frame step shows: the last one.** In a posted grid it is the image
posted last before the edge; a post on the edge belongs to the next frame step (ADR-0062
§5.3). With joined fields it is the last field delivered. The others were delivered
and not shown. Which picture is shown changes no state and no digest.

**12.3 Digests.** `FrameDigests::vid2` of a frame step is the digest of the field it shows.
A frame step without a new post still delivers a whole canonical field, `complete` and
`aligned`, with the same rows and so the same digest. Nothing in `Field`, `FieldInfo`
or a digest says "repeat". A machine that delivers several fields in a frame step can
digest each one for its own tests.

**12.4 The mark of a repeat** is `VideoOut::Duplicate`, which exists. The runtime
already keeps the picture, counts the repeat (`duplicated_frames`) and gives it no
input latency. The rules for a session are new:

1. It may return `Duplicate` only when the picture is the same **by construction**:
   no post since the last picture it handed out. It never compares pixels.
2. "Handed out" means that a call with `video: true` returned it as `Software`. A
   prediction of run-ahead counts, because that is what the host holds.
3. After a power-on, reset, state load, rewind, or a change of an option or a
   debugger layer that changes the picture, the next picture is `Software`.
   *Corrected 2026-12-24 (step B):* the rollback of run-ahead is not such a load if the
   session keeps its note. But a post made in the discarded part counts as a post: the
   next picture is `Software`.
4. The picture that a rewind restores is whole, never a repeat.
5. A raster machine does not mark. The Virtual Boy scans its panel again when the
   program draws nothing, and that is a new field.
   *Corrected 2026-12-24 (step B):* it may mark a field that an option leaves out, or
   that has no known picture. A field that is shown is never marked.

The note of what was handed out is in the session. It is not saved.
The Master System session returns `Duplicate` in the two cases of the exception to
rule 5. *Step B, 2026-12-24:*

- *3D glasses set to one eye.* A field of the other eye repeats the last picture that the
  chosen eye saw, if that picture is of this timeline and at most four fields old.
  Otherwise the field is shown. So one field of the other eye can appear after a load.
- *The Game Gear LCD in 240-line mode*, whose picture is unknown
  ([U-0402](../unknowns/U-0402-sms-vdp-ntsc-240.md)). The first picture of a timeline is
  then a blank screen, and the next ones repeat it. This claims nothing about the LCD.

**12.5 Pacing.** The timer paces by the tick of each cut, so frame steps of unequal
length need nothing new. `AvInfo::fps` is the nominal rate of frame steps: 60000/1001 for Zeebo,
4000/53 for the WonderSwan. A family whose frame steps vary in length gives
`fixed_vsync_field`, as the Atari 2600 does. `CadenceWindow` then allows display sync
only after 16 frame steps of the nominal length. Its rules do not change. The WonderSwan
gives 162,816 ticks and a tolerance of 0. Zeebo's grid is exact and gives `None`.

*The WonderSwan at 75.47 Hz.* By reading, the timer path holds it. `Pacer` computes
each deadline from one anchor with exact integers, so no error adds up. A frame has
exactly 636 stereo samples at 48 kHz, and the audio ring takes the count each
frame step gives. A display matches only within 0.2 %; one at 75 Hz is 0.63 % away and stays on
the timer. The Lynx has a test at 200000/2667 Hz (74.99 Hz) with audio in step. The
WonderSwan half closes with the same test at 4000/53 Hz (step A).

**12.6 Scaled posts.** The canonical field of Zeebo stays 640 × 480. A post with a
source and a destination rectangle is scaled into it by one integer function of
`top-zeebo`, with the nearest sample. The rest of the display is black. No type of
the field contract changes. The filter and the colour of the rest are `choice`s.
Step F files their unknowns with numbers of the Zeebo range. The function and both
choices are part of the family's behaviour epoch from the first pull request that
writes them, so a measurement that contradicts one changes the epoch. A rectangle
that is empty or outside its surface still stops the machine with a diagnostic.
The state holds the last image and its rectangles.

*Rejected:*

- **A repeat flag in `FieldInfo`.** It would be a second mark beside `Duplicate`,
  wrong after a load, when the same field is new to the host.
- **One frame step for each short field.** 12,000 frame steps a second would each latch input,
  copy a picture and capture rewind, and ten minutes of rewind would last four seconds.
- **A fixed grid for raster machines.** A program with frames of 160 lines would get
  frame steps with no field and frame steps that end inside one.
- **`G` as the whole nominal field.** A program with frames of 158 lines would lose a
  picture about every two seconds.
- **Showing the last field of each host refresh.** The frame step would depend on the display,
  and a movie would not replay.
- **The two rectangles in the canonical field.** They would need a digest of their own,
  because VID2 does not cover them, for one family. The other side of this choice: the
  digest of a scaled picture depends on the filter chosen here.

**12.7 Order of work.** Each step is one pull request.

| Step | Content | Crates built | Waits for |
| --- | --- | --- | --- |
| A | Test: the timer at 4000/53 Hz on a 60, 75 and 144 Hz display, audio in step. No product code unless it fails | `top-runtime` | nothing |
| B | Rules of 12.4 in the documentation of `VideoOut::Duplicate`; a runtime test with a scripted session that repeats, across a load, a rewind and run-ahead | `top-host-api`, `top-runtime` | nothing |
| C | `top_bus::av::ends_frame_step(start, end, nominal)`, the test of 12.1, with its unit tests | `top-bus` | the WonderSwan session, its first caller |
| D | The WonderSwan session joins short fields | its family's work | C |
| E | The Zeebo session: grid, last post, repeats | its family's work | B |
| F | Scaled posts | `top-zeebo`, `top-machine-zeebo` | E |

*Note, 2026-12-30:* the grid of 12.1 and the note of 12.4 have shared code for step E,
`top_host_api::posted`, and 12.5 has a table of rates:
[ADR-0098](0098-guest-posted-frames-and-unusual-rates.md). No rule changes.

## Consequences

- Most requests of #3188 are answered by rules on existing types. New code is
  the view set, one pixel layout, one enum value and one shared deinterlacer.
- **Savestate identity:** none for existing families.
- **Determinism:** none. Composition and deinterlacing are integer code outside
  the machine.
- **Speed:** no call, branch or byte is added for a single-view machine. A
  stereo frame costs two small arenas.
- A sink that ignores views shows the left eye. That is right for a simple tool
  and wrong for evidence, so stereo digests come only from `FrameSet`.
- `FrameDigests::vid2` can hold a digest that is not VID2, as it already does
  for the NES and the Mega LD.

## Acceptance tests

1. The three proofs of §2.2.
2. Interleaved rows of two views give the same set as one view after the other.
   Swapping the eyes, or moving one eye's window, changes `VMV1`. A set with a
   missing or incomplete view has no digest. A golden value pins the stream.
3. A run stopped and resumed between and inside the two eyes gives the same
   `VMV1` as a straight run.
4. SMS and NES stereo pictures are byte-equal before and after step 3. Red/cyan
   of a light-only pair has light in both eyes with either tint. In the Virtual
   Boy profile codes 128 and 10,240 give full light, 64 gives half and 0 none.
5. The deinterlacer tests of `top-libretro` pass from `top-gfx` unedited. The
   sequence 240p, 480i, 240p never shows a row of the earlier mode.
6. Desktop pictures of a Mega Drive interlaced field are byte-equal for `bob`
   and `single` before and after step 6. SNES (until #3664) and PC-FX pictures are unchanged.
7. A field with periods 10 and 8 on different lines resolves with whole cells
   and no row wider than `max_width`.
8. A free-running odyssey field of 262.2 lines is `aligned`, and the two parts
   of the cut line add up to one line.
9. Every existing match on `VideoStandard` handles `PalM` explicitly, and an
   Atari 2600 state written before step 7 loads.

10. (§12) A frame per line for ten seconds gives at most 151 frame steps a second, no field
    is lost from the machine's own count, and the state equals that of a run that
    presents nothing. Stopping and resuming at any tick ends each frame step on the same tick.
11. (§12) Frame steps with zero, one and three posts show the right image. A repeat is
    `Duplicate`. The digest of a repeated frame step equals the one before it. The first
    picture after a load, a rewind and a reset is `Software`.
12. (§12) A movie recorded with run-ahead off replays with run-ahead on, over frame steps with
    and without posts, to the same digests.

## Unverified and open questions

- Nothing here was built or run. The tables of "today" come from reading main.
- **UNVERIFIED:** that shader presets draw a native field and a bobbed one alike
  on the desktop. §4 avoids the question by not bobbing there.
- **UNVERIFIED:** how psx, saturn, n64 and dc hardware widens 15 bits to its DAC.
  Each family ADR answers it before its first digest is recorded.
- **UNVERIFIED:** which register value means the upper field on cd32, psx,
  saturn, n64, dc and cdi.
- Whether `bob` is the best default for new families. Weave is sharper for
  still 480i screens and combs in motion. One constant, no evidence affected.
- **UNVERIFIED (§12):** nothing in §12 was built or run. What it says about the timer
  comes from reading `pacing.rs` and the Lynx test.
- §12: how the panel of a WonderSwan looks with a very short frame ([U-4364](../unknowns/U-4364-wswan-line-counter-and-frame-length.md)).
  The rule shows the last picture and makes no claim about the hardware.
