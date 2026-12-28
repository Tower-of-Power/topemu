<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0005 — Presentation, enhancement and integrity

- Status: **ACCEPTED** (revision 2), accepted on 2026-11-30 by the
  orchestrator under the owner's delegation, including the three product
  decisions of the review (soft-patched content eligible under its own
  content identity; registered hacks at their registry default eligible;
  final-image shaders allowed in the integrity mode, packs/HD/FMV/audio
  replacement refused in v1). Proposed amendments A1–A5 to accepted ADRs
  are tracked in reference 122. Revision 2. Revision 1 was reviewed in
  `adr-0005-review-fable.md`
  (accept with changes); this revision applies that review. §16 is the
  disposition.
  [ADR-0031](0031-wide-timebase-and-video-spans.md) proposes 64-bit
  span timing and the VID3 extension to §6.
- Date: 2026-11-30
- Decider: project owner or delegated orchestrator
- Authors: gpt-6.2-astra (revision 1), fable-5.2 (review and revision 2)
- Inputs: Vision, roadmap,
  stack boundaries,
  [scheduler](0002-timebase-and-scheduling.md), [state](0003-state-model.md),
  [CPU composition](0004-cpu-core-form.md),
  [frontend contract](0006-frontend-core-contract-and-video-backends.md),
  Fable §4,
  Astra, Enhancement seams,
  [hack policy](../process/HACKS.md),
  owner decisions Q13, Q19, Q22.
- Evidence tags, as in ADR-0006: `[V]` checked for this revision against a
  primary source, `[R]` recalled and not checked. Hardware facts are not
  restated here: they are cited to the chip spec that carries their
  confidence level.

## 0. Decision in brief

1. **A field is an interval, and the interval ends at a cut chosen in
   advance.** The next frame cut is a pure function of the state at the
   current one: the time the video timing generator reaches its field edge
   if no register changes, capped. One run per frame, to that target. The
   field is everything emitted between two cuts, so a frame cut never has
   video in progress (§2).
2. **The canonical picture is digital.** Each video source emits the codes
   its DAC receives, on its own dot grid, unoccluded. A 32X composition adds
   a select track that says which source the output passed. Colour (the
   XRGB8888 surface a host receives) is a deterministic projection through
   a versioned DAC profile, and is not what the digest covers (§3).
3. **Canonical audio is one integer stream**: signed 16-bit stereo on a
   fixed 48,000 Hz grid anchored at power-on. The mixer is a device, its
   history is machine state, and the board audio profile is therefore
   machine identity (§4).
4. **The core owns no host resource and makes no per-pixel call.** The
   session lends storage for a run; sinks are called a few times per
   frame; a backend that stalls can only lose host output (§5).
5. **Video and audio digests are separate from the state hash**, cover the
   canonical products of one field, and are compared only for confirmed
   frames (§6).
6. **The layer tap records fetches, not pixels**, from the real pixel
   pipeline, and only under `Inspect`. `Play` contains no tap code. A field
   that fails its own 1× recomposition check is presented native (§7).
7. **Five classes, not two.** Content and configuration are not
   enhancements. Machine-altering features change the model.
   Presentation is split into *final* (reads only the finished picture
   and mix) and *informed* (reads layers, stems or probes) (§8).
8. **Presentation cannot reach the machine, structurally.** `top-enhance`
   receives values; the v1 HD compositor runs on the CPU and produces an
   ordinary software frame, so no backend call is added (§8.3).
9. **One observation path**: the `Mux` of ADR-0004, with read-only peeks at
   cuts. Writes are host events through the gate (§9).
10. **One integrity mode, one gate, three claims.** The mode is machine
    purity from a cold boot. `Hardcore`, `Ranked` and `Verify` are claims
    on it; the two with a human at the controls add pace and input rules.
    The mode runs `Play` only (§10).
11. **What the mode admits is decided by class**: content under its own
    identity, configuration, registry-default hacks and final
    presentation are admitted; machine-altering features and informed
    presentation are refused in v1 (§10.3).
12. **Nothing here is measured.** Seven gates say what must be, and what
    happens when one fails (§12).

---

## 1. Context

A game changes its palette halfway across a line. Its next field reuses the
same pattern address for another sprite. A frontend that takes a VRAM
snapshot at vertical blank can draw a plausible picture of a field that
never happened. An achievement client faces a similar timing problem when it
reads live RAM two predicted frames ahead of confirmation. Both consumers
need to know *which execution* produced their data.

This decision defines native output at M3, observation for M11–M14, the
integrity gate for M8/M10 and the optional data M16 needs from the M2 pixel
pipeline. ADR-0006 §4.2 assigned it the core-side sink contracts, the
enhancement classes, the integrity policy and its transitions, the effect
sink, and what the HD compositor needs from the backend primitive. ADR-0003
§17 assigned it the output hashes, which load reports the integrity mode
accepts, and the probe's shadow memory.

Chip behaviour stays in the chip specs. The MD pipeline follows the
VDP rendering spec and its per-claim confidence table (`crates/top-vdp/src/ports/render.rs`).
The types, packet formats and gates below are engineering decisions.

**Where the types live.** A chip crate may depend only on `top-time`,
`top-state` and `top-bus` (ADR-0001 item 5), and `top-enhance` may not
depend on `top-core`. So every type that a chip produces and an enhancement
consumes is in `top-bus`, module `av`: `PixelCode`, `Span`, `Line`,
`SelRun`, `Field`, `FieldInfo`, `PcmBatch`, the layer records. `top-host-api`
re-exports them beside `FrameRef`. Splitting them into a fourth foundation
crate is an optional amendment (§15, A4).

---

## 2. The frame interval

Revision 1 said a frame is "bounded by consecutive video timing cuts". It
did not say where on the raster the cut is, how a run reaches it, or what
happens when the raster never gets there. ADR-0002, ADR-0003 and ADR-0006
all say "frame boundary" and leave its definition to this document.

*Failing scenarios.* (a) The session computes the end of the field when the
run starts. Half-way down, the game selects a clock mode with a shorter
line (`crates/top-vdp/src/lib.rs`, Clocks: the fast modes). The field now ends before the
target. ADR-0002 §7.1 has no operation that brings a master back, `Play`
has no anchor to replay from, and the state the run leaves is some way into
the next field, with lines of it already drawn that no slot holds
(ADR-0003 §10). (b) In NTSC V30 the vertical counter runs 512 lines
without a jump and V blank sets once per 512 lines (`crates/top-vdp/src/lib.rs`, claim 30;
U-0100). A session that waits for that edge returns from `run_frame` at
about 30 Hz with two pictures' worth of lines in one "frame", and with a
raster that never produces the edge it never returns: `retro_run` hangs
the host, a frame advance never completes, a netplay peer stalls. (c) The
cut is placed after the bottom border. A pad level stamped at the cut is
then most of a field old when the game's vertical-interrupt handler reads
the port, on every frame.

### 2.1 The rule

For software-timed Atari 2600 rasters, [ADR-0020](0020-atari-2600-family.md#amendment-to-adr-0005-21)
amends rules 1–3 to use a bounded, detected field end (`frame_cut = 2`).
The same exclusive interval and output ownership rules apply.

For Game Boy, [ADR-0025](0025-game-boy-family.md#amendment-to-adr-0005-21) defines bounded LCD cuts (`frame_cut = 3`).

```rust
// top-core
impl<C: Composition> System<C> {
    /// The next frame cut, from the state at the current cut. Pure.
    pub fn next_frame_cut(&self) -> Time;
}
```

1. **The field edge is named by the video spec.** It is one edge of the
   video timing generator per field, inside vertical blanking of the
   declared aperture, and **not later than the edge at which the field's
   vertical interrupt becomes pending**. For the Mega Drive VDP that is the
   V-blank-set transition of `crates/top-vdp/src/lib.rs`, Interrupts. A composition has one
   video timing generator: the 32X takes its sync from the Mega Drive VDP
   `[R]` (for the 32X system spec to confirm) and the Mega CD has no video
   timing, so one device names the edge for all four systems.
2. **The cut is predicted once, at the previous cut.** `next_frame_cut`
   returns the time the timing generator reaches its field edge **if no
   register changes from now on**, or `now + FIELD_MAX` if that is earlier
   or if the edge is not reachable. `FIELD_MAX` is a model constant: the
   longest field a legal mode of the video standard produces, plus one
   line.
3. **`run_frame` is one ordinary run to that target** (ADR-0002 §7). A
   debugger stop inside it leaves the target unchanged; the next call
   continues to the same time. The target is session data. ADR-0003 already
   makes v1 user saves wait for a frame cut, so no file needs it.
4. **The field is the interval.** Field *n* is every line, sample and
   effect with a time in `[cut_n, cut_{n+1})`. Half-open, in ADR-0002
   time. An output at the end cut belongs to the next field. So at a frame
   cut nothing is in progress, by definition, and a slot taken there needs
   no output beside it.
5. **Aligned or not.** `FieldInfo::aligned` is true when the interval
   began and ended exactly at a field edge, which is the case whenever no
   register that moves the edge changed during the field and the edge was
   within `FIELD_MAX`. Otherwise the interval ends where the prediction
   said, the flag is false, and the next prediction targets the next edge
   from wherever the machine stands. An unaligned field can hold fewer raster lines than a
   picture, or the same raster line twice, and its cut can fall inside a
   line: that line is then two records, one in each field, and a pixel
   belongs to the field its start time is in. Every line record carries
   its raster line number; the canonical order is emission order.
6. **Nothing in the host sets a cut.** A refresh rate, an audio callback or
   a frame counter multiplied by a rounded duration cannot. PAL and NTSC
   cadence, interlace and the sample count of a frame all follow from
   emulated time.

**Why a prediction and not the raster itself.** This answers (a) and (b).
A cut must be a target chosen before the run, and it must exist. The prediction is exact for every
frame in which software leaves the timing registers alone, which is every
frame of ordinary software; in the others the cut is still deterministic,
still split-invariant, and the picture is torn for the frames in which the
program itself moved the raster. §14 records the alternative that keeps
alignment at the cost of several runs per frame.

**Why the edge precedes the interrupt.** This answers (c). A cut at T
comes before every change at T, and host events at T apply first inside
the instant (ADR-0002 §3.6, rule 5). A pad level submitted at the cut is
therefore in place before the interrupt of that field is pending. The
lines below the previous active picture are then the first thing a field
emits. They are placed by raster line, like every line, and are
contiguous in time with the picture that follows them.

**The frame-cut convention is not machine behaviour.** By split invariance
(ADR-0002 §5, guarantee 5) where the host cuts changes nothing the machine
computes. It does change which cuts are hashed and where an input without
a timestamp lands, so movies and the netplay handshake record the
convention as `frame_cut = 1` for prediction or `frame_cut = 2` for
the Atari 2600 detector alone.

---

## 3. Canonical video

### 3.1 Sources, codes and spans

```rust
// top-bus::av
// See ADR-0031 for the proposed u64 Span.start and Span.period.
pub struct PixelCode(pub u32);
//  Legacy layout (source-specific colour and flags)
//  bits  0..=14  colour, as the source's DAC receives it
//  bits 16..=17  gain: 0 normal, 1 shadow, 2 highlight
//  bit  18       blank: no colour is driven
//  bits 19..=23  flags the source's spec defines (what the output mux samples)
//  bits 24..=30  SourceId where tagged, bit 31 clear
//  RGB888 (ADR-0030) uses bits 0..=23 for RGB, 24..=30 for SourceId, 31 for blank

pub struct Span  { pub start: u32, pub period: u16, pub count: u16, pub first: u32 }
pub struct Line  { pub source: SourceId, pub raster: u16, pub origin: Time, pub spans: Range<u32> }
pub struct SelRun { pub raster: u16, pub start: u32, pub len: u32, pub pass: SourceId }

pub struct Field<'a> {
    pub info: FieldInfo,
    pub lines: &'a [Line], pub spans: &'a [Span], pub codes: &'a [PixelCode],
    pub select: &'a [SelRun],          // empty unless the composition has an output mux
}
pub struct FieldInfo {
    pub index: u64, pub start: Time, pub end: Time,
    pub parity: Parity,                // Progressive | Even | Odd
    pub aligned: bool, pub complete: bool,
    pub start_cut: Option<FieldCut>,   // opening raster, row offset and row length
    pub standard: VideoStandard, pub aperture: Aperture,
}
```

`start`, `period` and `len` are in reference ticks from the line origin
(ADR-0002 §2.1). `first` indexes `codes`.

- **A code is what the chip puts on its DAC, not a colour.** The pixel
  pipeline of each video source emits, at each raster position, the code
  it resolved there: backdrop, blanking, display-enable changes, palette
  writes landing mid-line and shadow/highlight included. Borders inside
  the aperture are codes like any other.

  *Failing scenario.* Revision 1 made the canonical pixel an XRGB8888 word
  and hashed RGB triples. `crates/top-vdp/src/lib.rs` says the shadow and highlight gains are
  `unknown` (U-0106) and forbids shipping a guess as measured. So the
  table that turns nine bits and a gain into 24 is a placeholder. The day
  it is corrected, every video golden, every verified movie and every
  netplay output digest changes, although no chip changed. And a user who
  picks another board's DAC changes a "canonical" hash by choosing a
  colour preference.
- **A span is a run of whole pixels at one dot period.** A source that
  changes its dot clock mid-line starts a new span there. Adjacent spans
  of one source with equal period, the second starting where the first
  ends, are one span: batching cannot change the canonical form.
- **One raster per video source, unoccluded.** On a 32X composition the
  Mega Drive VDP and the 32X VDP each emit their own lines on their own
  dot grid, in full. The output mux emits the **select track**: maximal
  runs, on the tick axis, of which source it passed. Which signals the
  mux samples, and with what delay, is the 32X spec's subject and partly
  unknown (U-0051); the track records the model's decisions and takes no
  position on them.

  *Failing scenario.* Revision 1 resolved one opaque pixel per position
  and split a span wherever priority changed. With the Mega Drive in H32
  under a 32X, the horizontal alignment of the two sources and the switch
  delay between them are an open unknown of high impact (U-0051). If the
  32X dot grid is not the Mega Drive's H32 grid, a 32X pixel covers part
  of a Mega Drive pixel. A span of "count pixels of one period" cannot
  say "a sliver of one", two correct renderers can cut the same line into
  different spans, and the covered pixel, which a replacement with
  transparency needs, is gone. A form that only works for one answer to
  U-0051 is a guess written as a format.
- **Mega CD.** The graphics ASIC writes Word RAM; the game moves the result
  into VRAM and shows it through ordinary planes and sprites. There is no
  CD video source and no CD plane to put above anything.
- **Interlace.** One field per interval, tagged with its parity. Weaving,
  bobbing, cropping and any monitor simulation are presentation.

### 3.2 The resolved surface

The session resolves a sealed `Field` into the rectangle a host receives.
It is a projection, computed by one integer routine in `top-session` that
the native and the libretro path share.

- **Colour.** A `DacProfile` is a versioned table from `PixelCode` to
  `0x00RRGGBB`, one per source and board family, selected like the audio
  board profile but with no state behind it. It is a presentation
  setting: it is listed, it is not machine identity, and no digest of §6
  depends on it. The default profile is `measured/1`, using the cited
  Mode 5 table in the VDP spec (`crates/top-vdp/src/ports/render.rs`).
  [U-0106](../unknowns/U-0106-md-vdp-shadow-highlight-gain.md) is partially
  settled. The all-black `placeholder/1` remains selectable.
- **Two grids, both bounded at load.**
  - *Native grid.* Every span of the field, of every source, has one dot
    period: one cell per pixel. This is every ordinary field.
  - *Fine grid.* Anything else: cells of 2 master clocks (6 ticks) across
    the aperture. An H40 pixel is 8 master clocks and an H32 pixel is 10
    (`crates/top-vdp/src/lib.rs`, Clocks, `hw-measured`), so they are 4 and 5 cells and both
    are exact; a span that does not fall on the grid is sampled at each
    cell's centre. The canonical spans are untouched by this.

  *Failing scenario.* Revision 1 took the greatest common divisor of dot
  periods **and span offsets**. One mid-line mode switch at an odd master
  clock makes that divisor one tick, the line some ten thousand cells
  wide, and the width a function of the game's timing. No maximum
  geometry can be advertised at load, and a libretro host that sized its
  buffers from `max_width` is overrun or reinitialised mid-game.
- **Placement.** Lines go to the display row corresponding to their
  raster number. For the MD full raster, the counters after the vertical
  jump come first, followed by counter zero through the last counter
  before the jump (VDP spec, Vertical counter). A mode without a jump
  begins at counter zero. Use the timing mode at the end of the run and
  the field's parity. In an unaligned field a row emitted twice shows the
  later line; a row not emitted keeps what it showed.
  The MD V-counter increment can cut an aligned field inside the final
  active scanline (VDP horizontal events (`crates/top-vdp/src/lib.rs`)
  and sections (`crates/top-vdp/src/lib.rs`), `hw-measured`).
  The interval opens with the previous picture's tail and closes with
  the current picture's head. If the two fragments fill one aperture row,
  place the tail after the head so the joined row shows each dot's latest
  value at the cut. For a debugger stop after the opening cut, update the
  captured part of the tail in place and keep the preceding picture's
  pixels elsewhere on that row. Both fragments keep their original
  positions in the canonical field and its VID2 digest.
- **Aspect** is carried beside the rectangle and never inferred from its
  width: 256 and 320 cells fill the same screen. The
  [amendment below](#amendment-2026-12-23--mega-drive-picture-aspect) gives
  the value for the Mega Drive family.
- **Crop.** The aperture is always resolved whole. Showing only the active
  area is a sub-rectangle of the same surface: another pointer, width and
  height over the same pitch, no copy.
  Complete MD scanlines are captured from slot zero (internal H `0x1E9`).
  The first active dot is at H `0x01A` in both widths. The left border is
  14 dots in H32 and 13 in H40, and the right border is 14 in both (VDP
  spec, Horizontal sections (`crates/top-vdp/src/lib.rs`),
  `hw-measured` by die analysis). Measured from the capture origin, the
  active span is `1470..9150` reference ticks in normal H32 and
  `1206..8886` in normal H40, including stretched sync and back-porch dots.
  Vertically, the crop starts at raster zero and takes 224 or 240 rows
  for V28 or V30 (Vertical counter (`crates/top-vdp/src/lib.rs`),
  `hw-measured`). The crop uses the nominal mode at the end of the run.
  A mode write during the field can change the captured picture mid-line
  or between lines. The resolver preserves those span positions and
  presents one rectangle for the whole field.

### 3.3 What a host receives

```rust
// top-host-api
pub struct FrameRef<'a> {
    pub pixels: &'a [u8],
    pub width: u32, pub height: u32, pub pitch: u32,   // pitch in bytes, may exceed width × bpp
    pub format: PixelFormat,                           // libretro's three formats
    pub aspect: Ratio,
    pub field: Option<&'a FieldInfo>,                  // None for a hosted core
}
```

A native system delivers XRGB8888. A hosted third-party core delivers
whatever it negotiated, has no `FieldInfo`, no canonical field and no
digest; a hardware-rendered one delivers `VideoOut::Hardware` under the
leases of ADR-0006 §2.4, which this document does not touch. The canonical
`Field` is reached through the `Probe` and `LayerTap` facets. `CoreSession`
gains no method.

---

## 4. Canonical audio

```rust
// top-host-api
pub trait AudioSink { fn push(&mut self, batch: PcmBatch<'_>); }
pub struct PcmBatch<'a> { pub first: u64, pub rate: u32, pub frames: &'a [[i16; 2]] }
```

- **One stream.** The mixer takes each enabled sound source of the
  configured board (FM, PSG, and where present PCM, CD-DA and PWM)
  through deterministic integer synthesis, filtering and rate conversion,
  and emits signed 16-bit stereo, left then right, saturated once at the
  final conversion, on a fixed grid of 48,000 frames per second.
- **The grid is anchored at power-on** and its phase is an exact rational
  of ADR-0002 time, carried across cuts. `first` is the index of the
  batch's first frame on that grid. The frames of field *n* are those
  whose grid time is in its interval, so the count per frame varies by
  one and is never rounded.
- **Baseline MD PSG rate conversion.** Sample the mono gate/attenuation
  sum once per 16 PSG input clocks, starting on input clock 3. Low-pass
  this native sequence before decimating to the 48 kHz grid. Use a
  unity-DC-gain, 63-tap Blackman-windowed sinc with cutoff 0.084 cycles
  per native sample, normalized to Q15. Interpolate the two preceding
  filtered samples at the grid time. Power-on history is silence.
  This digital projection preserves the average of an ultrasonic tone
  during volume modulation. For example, NTSC period 3 produces a
  37.29 kHz square whose fundamental folds to 10.71 kHz under point
  sampling. The frequencies follow from the divider in the
  [PSG spec](../../crates/top-psg/src/lib.rs) (`consensus`). The
  filter and its delay are implementation choices. The baseline uses the
  [VA3 midband balance](../../crates/top-audio/src/lib.rs).
  Other board gains and analog responses remain [U-0007](../unknowns/U-0007-md-analog-audio-per-board.md).
- **The mixer is a device** in `top-audio`, advanced like any other. Its
  filter and rate-conversion history is machine state: a load must
  continue the stream sample for sample (gate A). ADR-0003 §0, item 9
  excludes *output* from state, meaning samples already produced; history
  that decides future samples is state, and §15, A3 asks ADR-0003 to list
  it.
- **Baseline MD FM reconstruction (2026-12-10).** Reconstruct each complete
  24-slot OPN2 pin frame before projecting it onto the 48 kHz grid. The slot
  count and multiplex duty follow the YM2612 header notes 6-7 in [crates/top-opn2/src/lib.rs](../../crates/top-opn2/src/lib.rs)
  (`hw-measured` for the cited duty mechanism). Accumulate signed integer
  pin sums per FM channel/DAC; hold the completed sums for the next native
  frame and integrate that held signal over the output interval. Retain the
  factor of 24 until the final division, alongside the existing board gain.
  This is a deterministic digital reconstruction choice, not a measured
  analogue filter or a new gain calibration. Directly averaging incomplete
  multiplex frames at 48 kHz aliases the NTSC frame carrier near 5.267 kHz,
  even for a constant DAC code. The frame hold has uncompensated sinc
  droop: approximately −0.51 dB at 10 kHz, −1.16 dB at 15 kHz and −2.12 dB
  at 20 kHz (NTSC), with exact DC gain. Gathering a frame then holding it
  adds about 28.16 µs of FM delay relative to the PSG/expansion time bases;
  the existing 48 kHz interval integration adds its own shared box response.
  These are explicit digital projection tradeoffs, not board measurements.
  Partial frames, held values and per-source interval areas are machine
  state. Power-on and chip reset hold the pins' +3 pedestal (YM C9).
  Reset retains the unfinished converter frame and all pre-edge output
  area, while restarting the separately tracked OPN2 slot phase. MACH v5
  stores this history. Migrated v1–v4 Files seed the new reconstruction
  from the restored OPN2 slot and warm up missing history; `Migrated` makes
  no sample-exact continuation claim. Play and Exact use the same path.
  See the black-box investigation.
  MACH v6's [adopted reference level](../specs/md/audio-mix-profiles.md#canonical-md-output-level)
  supersedes the v5 migration policy: new machines use the new FM/PSG gain;
  older Files retain raw-slot or complete-frame output at the old gain.
  The saved projection participates in state hashes and is an explicit
  movie/netplay compatibility key (`audio_projection()`), alongside epoch
  and machine configuration. Both run modes execute the selected contract.
- **So the board audio profile is machine identity.** It changes state
  bytes, therefore the state hash, therefore it is in the netplay
  handshake and in a movie's header with the chip variant. Video has no
  such history, which is why a DAC profile is not identity (§3.2).
- **Stems.** `AudioTap` exposes the mixer's inputs, one stream per sound
  source, time-aligned to the mix, for presentation that replaces music
  or voices. It is requested like the layer tap (§7.3) and never
  substitutes for the canonical mix. Channels inside one chip (scopes, the
  music editor's meters) are `Mux` observers, not stems.
- A hosted core's batches carry the rate of its own AV info; `first`
  counts from session start.

---

## 5. Delivery, adapters and recovery

### 5.1 Ownership

- The session owns raster, code and PCM storage, sized at configuration
  from the model: `FIELD_MAX` bounds lines and frames per interval, the
  fine grid bounds width. Nothing is allocated during a run.
- The pixel pipeline writes codes into that storage through a concrete,
  inlined port type. The frame, audio and effect sinks are the `dyn`
  objects of ADR-0004 §8's allowlist and are called at coarse boundaries:
  a sealed batch, a sealed field. **No chip makes a per-dot or per-sample
  virtual call, holds a GPU handle, allocates, or calls the host.**
- A `FrameRef` borrows the resolved surface until the next call into the
  session (ADR-0006 §1.2). A `PcmBatch` is valid for the duration of the
  `push`. A presenter or audio thread takes an owned copy first.
- **Host back-pressure costs host output only.** A lost surface, a full
  playback ring or a short device write may drop or delay what the user
  sees and hears. It cannot make the guest retry, repeat a sample in
  emulated time, or skip a device update.

### 5.2 The effect sink

ADR-0006 §1.7 defines the three effect classes and when each commits;
ADR-0003 §10 defines the key. The core-side contract is:

```rust
// top-host-api
pub trait EffectSink { fn stage(&mut self, e: Effect); }
pub struct Effect { pub time: Time, pub source: SourceId, pub ordinal: u16, pub kind: EffectKind }
```

Only edge effects pass through it. Levels are read with `levels()` and
durable bytes are blocks. The session journals by key and commits
achievement edges, movie appends and MCP notifications exactly once, from
confirmed frames.

### 5.3 The libretro adapter

- **Pixel format.** Ask for XRGB8888; if refused ask for RGB565; convert
  to 0RGB1555 only if both are refused. The header marks 0RGB1555
  deprecated in favour of RGB565 `[V]`. Conversion happens after
  resolution and never touches a digest.
- **Geometry.** `max_width` and `max_height` are the fine grid and the
  deinterlaced height, known at load. A change of width or height is
  `SET_GEOMETRY`, issued inside the run before the frame it applies to.
- **Timing.** The reported frame rate is the exact rational of the video
  standard's progressive field. `SET_SYSTEM_AV_INFO` is issued for a
  change of video standard and for nothing else: interlaced cadence
  differs by a fraction of a percent and is left to the host's rate
  control. Gate V measures the drift on the pinned hosts and revisits
  this if it underruns.
- **Interlace.** A core option chooses bob (default), weave with the
  retained previous field, or the single field at native height. None
  waits for the opposite field before calling `video_refresh`. A change
  of field mode, or an unaligned field, invalidates weave history.
- **Frames.** `VideoOut::None` suppresses delivery. `Duplicate` is used
  only after `GET_CAN_DUPE` answered true. PCM goes through the batch
  callback, or the single-sample one if that is all the host set.
- **Enhanced output.** Stable hosts receive the native surface, or a
  CPU-composited enhanced one (§8.3) within the advertised bounds when
  the user enabled it. `top_layers` is optional.

### 5.4 Recovery

- **Delivery flags govern delivery alone.** Synthesis, raster state, the
  mixer and every tap advance identically in retained, speculative,
  replayed and muted runs. Native v1 ignores hard-disable audio
  (ADR-0006 §1.2).
- **Output belongs to the pass that produced it.** The codes, samples,
  layer records and staged effects of a pass are kept with its anchor. A
  replay discards the provisional pass's output whole and regenerates it,
  presenter history included where a filter needs it.
- **A file loaded mid-field** without the optional session output chunk
  yields a first field with `complete = false`. It is excluded from
  digests. Its missing prefix is never fabricated.
- A driver may *show* a speculative picture. Nothing leaves the session
  as an effect before its frame is confirmed.

---

## 6. Digests

Beside the state hash of ADR-0003 §7, the session records two XXH64
(seed 0) digests per complete field, at its end cut.
[ADR-0031](0031-wide-timebase-and-video-spans.md) specifies VID3 for
fields with a referenced span start or period above `u32::MAX`. All
other fields retain the VID2 encoding below.

```
VID2 := "VID2" ‖ parity:u8 ‖ aligned:u8 ‖ nlines:u32
        ‖ for each line, emission order:
            source:u8 ‖ raster:u16 ‖ nspans:u32
            ‖ for each span: start:u32 ‖ period:u32 ‖ count:u32 ‖ count × code:u32
        ‖ nruns:u32 ‖ for each select run: raster:u16 ‖ start:u32 ‖ len:u32 ‖ pass:u8
AUD1 := "AUD1" ‖ first:u64 ‖ nframes:u32 ‖ nframes × (l:i16 ‖ r:i16)
```

Multibyte fields are big-endian, samples two's complement, parity 0
progressive, 1 even, 2 odd. `VID1` was revision 1's RGB form and is not
used.

- **What they cover.** The canonical products. Not the resolved surface,
  not the DAC profile, not pitch padding, pixel-format conversion, host
  rate control, or any enhanced output.
- **Where they are kept.** With the frame's slot and cut, beside its state
  hash. Only the corrected, confirmed frame's digests are compared.
- **Absence is not a match.** A field with `complete = false`, or one run
  with capture off, has no digest. A verifier requests both streams.
- The resolved surface has its own digest, used by adapter and presenter
  tests only. It depends on the DAC profile and says so in its name.
- 64 bits is for accidents, not adversaries (ADR-0003 §7).

---

## 7. The layer tap

### 7.1 What it records

The tap records what the pixel pipeline **fetched and decided**, at the
moment it did. A field header ties it to the run, cut, parity and raster
coordinates of §3. Records are per fetch, not per pixel:

- **Line state**: backdrop code, mode bits that affect composition, and
  each change of them with its raster position.
- **Plane fetches**, for plane B, plane A and the window: screen position
  after scroll, pattern address, row inside the cell, flips, palette
  line, priority.
- **Sprite fetches**, in the order the hardware composited them: slot,
  sprite index, position, pattern address, row, flips, palette line,
  priority, and whether the line's sprite mask or a limit cut it short.
  A sprite that lost to an earlier one is recorded, because a replacement
  with a transparent subpixel shows what is underneath. A sprite the
  hardware never fetched is never recorded: nothing is invented from the
  sprite table.
- **Pattern identity**: a content id for the pattern's bytes *as they
  were at that fetch*. The recorder keeps one id per pattern, dropped by
  a VRAM write that touches it and recomputed at the next fetch; a record
  already written keeps its id. The id resolves to the bytes in a
  per-field dictionary. A cell is 32 bytes, or 64 in interlace mode 2.
  The palette is recorded and is optional in a pack's key, so a fade does
  not break a match.
- **Native-only runs**: any stretch where the picture came from something
  the records above cannot express (a CRAM dot, the debug register, a
  disabled display leaking the bus, Mode 4 lines in v1). The compositor
  copies the native code there.
- **Expansion source**: its code and the select run at each position. A
  framebuffer carries no tile or polygon identity and none is inferred.

### 7.2 The contract

```rust
// top-host-api
pub trait LayerTap {
    fn caps(&self) -> LayerCaps;                                // which sources this system can tap
    fn request(&mut self, want: LayerWant) -> Result<(), TapError>;   // from the next frame cut
    fn field(&self) -> Option<LayerField<'_>>;                  // the tap of the frame last run
}
```

- **Read-only, by construction.** The recorder is given values. It reads
  VRAM through the block's reader, which stamps nothing. State hash and
  both digests are identical with the tap on and off (gate L).
- **Recomposition is the acceptance test of every field.** Composing the
  records with no replacement must reproduce the Mega Drive raster of §3
  code for code. CI checks it on every fixture. At run time the
  compositor checks it per field while a pack is active and, on a
  mismatch, presents the native field and reports the first differing
  position. A pack is never shown over a stack that does not explain the
  native picture.
- **Bounded.** Records and dictionary live in a session-owned arena. On
  overflow the whole tap field is marked incomplete and the native
  picture is presented.
- A `LayerField` is borrowed until the next call into the session, like a
  `FrameRef`, and is invalid across a timeline change.

### 7.3 Where the hook is, and what it costs

*Failing scenario.* Revision 1 put the recorder "in `Inspect<Mux>`'s device
observation path". ADR-0004 §9 has no such path: `Observer` receives
master events, resource applications and bus probes, and the VDP is a
device whose `advance` takes a `LineSink` and nothing else. The VDP crate
cannot name a type from `top-probe`. The hook as written cannot be
compiled.

- **The hook.** The VDP's pixel routine takes a parameter
  `T: LayerSink`, a trait in `top-bus::av` with `const ENABLED: bool`.
  Every record is built inside `if T::ENABLED { .. }`. The island loop
  passes a unit type with `ENABLED = false` under `Play` and the `Mux`'s
  recorder under `Inspect`. This is the execution-policy parameter of
  ADR-0004 §8 reaching one more call, not a fourth kind of parameter;
  §15, A1 asks ADR-0004 to say so.
- **Unused, the cost is nothing.** `Play` has no tap code, no metadata
  buffer, no pattern hashing and no per-pixel test: the same check
  ADR-0004 §12 makes against a hooks-removed build. Under `Inspect` with
  the tap off, the recorder's flag is read once per line.
- **Used, it costs `Inspect`.** A user playing with a tile pack runs
  `Inspect<Mux>` with every bus observer disabled. Each bus hook still
  builds its event and returns. Revision 1 did not count this. It is the
  price of having two copies of the hot code and not three (ADR-0004
  §8), and gate L measures it per composition against 1× play.
- **Hidden frames run `Play`.** `Play` and `Inspect` share the state
  type, so a run-ahead or rollback driver runs the frames nobody sees
  under `Play` and only the displayed one with the tap.
- **Requested at a cut, effective for the next whole field.** Never
  mid-field.

---

## 8. Classes

### 8.1 Five classes

Revision 1 had two: presentation and emulation-affecting. It put a
translation patch beside a cheat, and a CRT shader beside a pack that can
delete the foreground.

| class | what it is | examples | recorded in | part of compatibility |
|---|---|---|---|---|
| **Content** | what the machine boots: a read-only base image plus an ordered chain of patches or byte and sector overlays, resolved by `top-media` into a virtual image with its own identity | a translation; a game hack as a library entry; a disc overlay that replaces a file or a movie *the guest reads* | states, movies, netplay | yes: the resulting content identity |
| **Configuration** | accuracy-preserving machine identity | region, model, board, chip variant, tie policy, peripherals, seed policy, audio board profile; registered hacks at their registry default | states, movies, netplay | yes |
| **Machine-altering** | changes what the model computes | per-CPU overclock; Game Genie, Action Replay and RAM cheats; optional HLE BIOS / boot-ROM alternatives; a hack switched away from its default | states, movies, netplay | yes |
| **Final presentation** | a function of the resolved surface and the canonical mix, and their history, alone | scalers, slang presets, built-in filters, DAC profile, deinterlace, crop, aspect; volume and device DSP | states, movies, netplay (listed) | no |
| **Informed presentation** | reads layers, stems, probes or media position | tile and sprite packs, HD ASIC rendering, FMV overlay, replacement music and voices, layer and plane toggles, per-title 3D recognition | states, movies, netplay (listed) | no |

- **Everything defaults off**, except configuration, which has defaults.
  One settings schema declares for every entry: stable id, version,
  class, the capabilities it needs, the systems and content it applies
  to, parameters, dependencies, and ordered asset or patch digests.
- **The class is resolved from the capabilities an entry is granted**, not
  from what it calls itself. An entry that asks for the layer tap is
  informed presentation whatever its manifest says. An unknown capability
  is refused.
- The UI and `IntegrityReport` list every active entry by class.
- **Compatibility** of a state, movie or netplay session is decided by the
  first three classes. A missing presentation pack replays the same guest
  with the native picture.

*Failing scenarios.* (a) A user plays a translation through a library
entry, base image plus patch, which VISION makes a first-class feature.
Revision 1 refuses every guest-visible patch in the integrity mode. A user
with a pre-patched file of the same bytes is admitted. ADR-0006 §1.6
already says the opposite: a patched entry presents the patched identity.
(b) A title only boots with a registered hack. Revision 1 refuses model
hacks in the mode, so the title can never be eligible, and the cheapest
way to make it eligible is to stop registering the hack. (c) Revision 1
refuses "arbitrary shaders" in the mode. A shader sees the finished
picture. It cannot show anything the native picture does not contain.

### 8.2 The classes in detail

- **Content.** `top-media` resolves base plus chain into a virtual image.
  The base file is never written. Formats: IPS, BPS, UPS, xdelta, and
  checked byte or sector overlays; file replacement is a tool that
  compiles to those. An entry carries base digest, chain digests and the
  digest of the result. Export writes a separate file and refuses the
  source as destination.
- **Overclock.** ADR-0002 §9 cost ratios and remainders per master. A
  change is a recorded host event that lands at a legal stop point;
  devices and waits keep nominal time.
- **Cheats.** ROM codes are copy-on-write patches of the ROM view,
  toggled by host event. RAM codes are host events at a defined time.
  Mapping, parameters, enable events and order are recorded.
- **Hacks.** A workaround for a hardware mechanism we do not yet understand
  (or a shortcut strictly vital for playability while the real mechanism is
  unresolved) has a `HackId`, a scope, a runtime log, UI and MCP visibility
  and a removal issue (HACKS.md). The registry gives each a default per
  content. At its default a hack is configuration: it is part of what this
  build is for that content. Switched away from the default it is
  machine-altering. A user's patched game entry is content and never installs
  a model workaround.
- **HLE BIOS / boot-ROM alternatives.** Our own HLE BIOS and boot-ROM
  implementations are explicit alternatives to original firmware dumps, not
  registered hacks under `HACKS.md`. They are boot-time `MachineAltering`
  options: off by default whenever verified original firmware is present,
  bound into machine, state, movie and netplay compatibility identity, listed
  in the UI, logs and `IntegrityReport`, and refused under `Hardcore`,
  `Ranked` and `Verify` claims (following the `ngp.hle_bios` precedent).
- **Tile and sprite packs** consume the layer tap.
- **HD graphics ASIC.** The native operation, its Word RAM writes, timing
  and interrupts stay authoritative. A `Mux` observer captures the stamp
  inputs at their fetch and follows the resulting cells through
  transfers and overwrites. Verified provenance may select a replacement
  for a pattern; an ambiguous CPU copy, a reused cell or a partial edit
  falls back to native.
- **32X and SVP software 3D.** Per-title recognition or explicit homebrew
  markers. v1 promises no general polygon stream.
- **FMV overlay.** Drawn in native coordinates, synchronised to the
  emulated sector and decoder position, respecting seeks, skips,
  occlusion and rollback. The native decode, drive traffic and samples
  keep running. Without sync, native output.
- **Replacement audio.** Mixed on a copy, after canonical capture, from
  stems or as a declared whole-mix replacement.

### 8.3 Authority and the compositor

`top-enhance` receives borrowed values or owned copies. It has no mutable
machine, no event submitter, no writable memory map, no input provider and
no timing control, and CI rejects a dependency on `top-core`. Matching an
asset changes only what is presented. An operation that needs a
guest-visible write is not presentation: it goes through media resolution
at power-on or through a recorded host event at a cut, and through the
gate.

**The v1 compositor is on the CPU.** It takes the `LayerField`, the pack
and an integer scale, and produces an owned software frame with integer
arithmetic. That frame is an ordinary source: it goes through the shader
chain, the SDL floor and `video_refresh` like the native one, and its
result is testable by digest.

*Failing scenario.* Revision 1 said textured quads "fit ADR-0006 §3.1" and
that "shaders run after composition". `GfxBackend` can draw meshes to the
frame and can run a shader chain over a source texture. It has no
off-screen target, so quads drawn with `draw_mesh` land after the chain,
not before it, and shadow and highlight are not among its blend modes.

So ADR-0006 §4.2's question, what the HD compositor needs from the backend
primitive, has the answer **nothing in v1**. A GPU compositor is a later
optimisation and needs one off-screen target and one named built-in
pipeline (§15, A5).

---

## 9. Inspection, scripting and tools

`top-probe` owns the one shipping `Mux` (ADR-0004 §§8–9). It routes typed
instruction, before-access, after-effect, input-accept, master-event and
resource-apply records, and the layer and stem records of §7 and §4, to
the built-in consumers that are enabled. Records carry source, address
space, emulated edge and a stable per-source order. Data is captured at
the effect itself; a watchpoint is never answered by a second bus read. At
a canonical cut the probe offers side-effect-free peeks of registers and
memory, and answers "unavailable" where a value cannot be read without
effect. Views are bound to instance, map generation and cut. Retained
results are copies. No tool holds a mutable chip reference.

| consumer | operation |
|---|---|
| Debugger and TAS | Break before an instruction or request, watch after an effect, step and resume by ADR-0004 §9.1: anchor, earliest-stop discovery, replay, resumed-event suppression. Provisional records and output are discarded. Lua runs outside the machine, at cuts. TAS input and permitted edits are timestamped host events submitted between runs (ADR-0002 §3.6); acceptance order is logged and `Past` or `Full` is reported, never dropped. |
| MCP | `top-mcp` drives the same native session headlessly. Tool names, request and response shapes, address spaces and stop semantics of archived ares reference and exodus-mcpd are adapted at this boundary (Q13). Unsupported operations answer with an explicit error. CI replays existing Mega Drive and 32X skill transcripts: read, break and run, step, trace, raw screenshot. The raw screenshot is the resolved native surface under the default DAC profile. RetroArch has no MCP endpoint (ADR-0006 §1.4). |
| Profiler, hardware lint, viewers | Aggregate execution edges, cache and bus events into cycle counts and contention; a finding carries time, device and evidence. Written-byte masks for uninitialised reads, coverage, counters and trace buffers are observer-owned shadow storage (ADR-0003 §17). Masks start from defined boot values and durable imports. After a load they are restored from a matching observer anchor or earlier history is marked unknown: a load never turns unknown history into a finding. |
| Achievements | The evaluator reads the approved memory map at the confirmed cut, or from that frame's retained slot. It is a read with no debugger authority and needs no `Inspect`. |
| Music tools | Scopes and editor previews subscribe to copied chip output through `Mux`, or drive the chip crates directly outside a session. |

A bounded trace that overflows reports a gap in a lossy stream; an exact
consumer gets a failed capture and replays a smaller interval. A listener
cannot stall one device relative to another. Host profiling time, script
speed, decoder completion, audio queue depth and GPU feedback never reach
`top-core`.

---

## 10. Integrity

Revision 1 used six names for two things. This revision uses four words.

- **The mode**: integrity mode, the one switch of ADR-0006 §1.6.
- **A claim**: a consumer's use of the mode. `Hardcore` (achievements),
  `Ranked` (netplay), `Verify` (movie verification).
- **An epoch**: an interval that starts at a cold boot inside the mode and
  whose whole provenance is known.
- **Taint**: ADR-0003's word for state that changed by another route than
  a run or a recorded host event.

### 10.1 One gate

`top-session` owns the gate for every frontend. Every command, mirror
import, extension call and queued command is checked **when it is
dispatched**, against the session generation, the epoch, the principal
and the operation. A handle, table or view obtained earlier carries no
authority (ADR-0006 §1.4).

**The mode is machine purity.** Inside an epoch the machine changes only
by runs and by recorded host events from the claim's input source. That is
common to all three claims and none can lift it. Two further clauses apply
to claims with a human at the controls:

| clause | `Hardcore` | `Ranked` | `Verify` |
|---|---|---|---|
| purity (§10.3) | yes | yes | yes |
| input source | local devices | local devices, and peers' confirmed input | the movie's sealed log only |
| pace-bound | yes | yes | no |

*Failing scenario.* Revision 1 gave all three "the same restricted
execution", slow motion and frame advance refused. A movie is recorded
with frame advance and rerecords: that is what tool-assisted means.
Verifying it is a headless replay whose speed means nothing. And a
rollback driver slows the peer that is ahead, on purpose. A rule about
pace that is true of all three is true of none.

### 10.2 Entering, holding, leaving

1. **Enter between runs, at a cut.** Establish build and system, content
   identity, firmware identity, configuration, initial durable bytes and
   input source. Detach debugger, scripts, MCP and every probe
   subscriber; revoke views and handles; reject or drain queued
   operations the mode refuses, before the first run. A paused debugger
   detaches first.
2. **A clean machine or a cold boot.** If provenance since cold boot is
   incomplete, or a state load, poke, import, cheat, probe write or
   machine-altering option has been active, entering starts a new epoch:
   cold boot, content reloaded, cheats unloaded, default costs. A warm
   reset does not clear taint. If preparation fails, entry is refused and
   no claim exists.
3. **The mode runs `Play`.** `Inspect` is not instantiated inside an
   epoch, so there is no observer to attach, by construction rather than
   by a check. A `Verify` claim is the exception: it may run `Inspect`
   with trace-only observers, since nothing an observer does reaches the
   machine and its input is sealed.
4. **A refused request is refused and nothing else.** It does not drop the
   mode silently.
5. **Leave.** An explicit exit ends every claim at once: ranked
   participation ends, verification stops, hardcore submissions stop from
   that frame. Frame, cut, epoch and reason are logged. Capabilities the
   mode refuses are granted only after the claims have ended. Resuming is
   a new entry; no claim spans the gap. A state file never stores or
   restores authority.

### 10.3 What the gate decides

| operation | in an epoch |
|---|---|
| user state load, rewind, reverse-step | refused, exact files included |
| state save | allowed; the file carries no authority |
| memory write: debugger, MCP, extension table, cheat, dirty mirror import | refused; mirrors are read-only |
| cheat search, memory viewers, any probe attach, scripting, MCP control | refused |
| machine-altering class | refused: non-1/1 costs, cheats, optional HLE BIOS / boot-ROM alternatives, a hack off its default |
| content class | admitted, under the identity of the result (§10.5) |
| configuration class | admitted and recorded, subject to the claim's eligibility; identity cannot change after power-on anyway |
| final presentation | admitted |
| informed presentation | refused in v1 |
| input not from the claim's source: movie playback into live play, MCP input, stale extension tables | refused |
| slow motion, frame advance | refused for pace-bound claims |
| pause | allowed; for pace-bound claims rate-limited by the claim |
| fast-forward | allowed unless the claim refuses it |
| warm reset, media swap inside the manifest, port and peripheral changes | allowed: recorded host events |
| recovery by a session driver (§10.4) | allowed where the claim admits the driver |

- **Pause is on the list.** *Failing scenario:* pausing and resuming every
  frame is a frame advance, and neither revision 1 nor ADR-0006 §1.6
  gates it. `Hardcore` asks `rc_client_can_pause`, which rcheevos
  provides for this purpose `[V]` (`rc_client.h`, develop branch).
  `Ranked` pauses only as the netplay protocol defines.
- **Pace rules are about commands.** The gate refuses a *request* for slow
  motion or a frame step. It makes no claim about measured speed: a host
  that cannot hold 1×, a vsync stall and a rollback driver's time
  synchronisation are not user commands and are not refused.
- **Informed presentation is refused because it can show what the native
  picture hides.** A pack that makes foreground tiles transparent exposes
  what is behind them while state, video and audio digests all still
  match. Determinism does not imply fairness. A claim may later admit
  identified packs; none does in v1.
- **Hacks at registry default are part of the build** the claim's
  eligibility names. A user toggle away from the default is refused.
- **Seed.** The fixed default seed or a per-boot seed the host draws is
  admitted and recorded (Q22). A seed value the user typed is refused for
  pace-bound claims.
- **Run-ahead and preemptive frames** stay off under `Hardcore` until
  E10.1 approves the driver (ADR-0006 §1.6).
- **ADR-0003 load reports.** `Migrated` and `Tainted` both disqualify an
  epoch.

### 10.4 Private recovery

Only the session's run-ahead and rollback drivers may load a slot inside
an epoch, and only an exact slot of the same identity, taken in this
epoch, from the driver's own history. The path accepts no user bytes, no
bytes from a peer, no public token and no caller-supplied flag. So a
desync under `Ranked` ends the claim: a state transfer from a peer is a
load of foreign bytes. Confirmation replaces predicted history before
anything is submitted.

### 10.5 Evidence and identity

- **Recorded or exchanged:** the ADR-0003 fingerprint, behaviour epoch
  and schema digest; core version and build; ordered media and firmware
  digests; for patched content the base, the chain and the result;
  configuration, including active hacks and the audio board profile;
  machine-altering entries (empty inside the mode); controller
  configuration; boot profile and the actual seed; `frame_cut`; the
  presentation entries, listed.
- **Checked:** the initial durable bytes and the initial state hash are
  reconstructed or validated. Accepted events are replayed in acceptance
  order with their emulated timestamps. The state hash is captured *at*
  each frame cut into its slot and the confirmed value is compared with
  the peer or the movie; §6 digests are compared when output is. On
  missing evidence or a mismatch the claim stops and reports the first
  divergent cut with expected and actual digest.
- **Achievements follow the content identity** RetroAchievements computes
  for the resolved image. A virtual entry never inherits its base game's
  set.
- **A movie is *verified*** when a replay from power-on, or from a
  checkpoint independently reproduced from that boot and event prefix,
  reproduces every recorded digest inside a `Verify` claim. That is a
  statement about reproducibility on this implementation. It says nothing
  about how the movie was made. A movie anchored on a state that cannot
  be reproduced that way remains playable and is not verified.
- A local hash match does not authenticate a hostile client.

### 10.6 Hosts

- **Our frontend, our core.** Every path goes through the gate. Hardcore
  is submitted only for an approved (build, system, content identity,
  configuration).
- **RetroArch, our core.** RetroArch enforces hardcore over its own
  features and gives a core no signal that it is active (ADR-0006 §1.6).
  Every option carries its class; disallowed values are submitted during
  E10.1; mutating and pausing extension calls answer "refused".
- **Our frontend, a hosted core.** The gate covers what our frontend does
  to the core. It cannot see inside the core. Q19: the hardcore allowlist
  starts empty. A hosted core has no cuts, probes or digests of ours, so
  `Ranked` and `Verify` are unavailable for it.

### 10.7 Where it can still leak

Closed by this design: a handle obtained before entry (authority is
checked at dispatch); a command queued across entry (drained); a mirror
written by the host (import refused); a debugger left attached (`Play`
only); pause used as frame advance (rate limit); a pack that reveals
hidden layers (class); laundering by leaving and returning (no claim
spans a gap); a forged internal load (no such parameter exists); a peer's
state (foreign bytes).

Not closed, and not claimed:

- **Durable bytes prepared outside the mode.** A save file made with
  cheats or savestates, then loaded at a cold boot. The evidence records
  the initial bytes' digest, which settles it for `Ranked` and `Verify`,
  where both sides must agree. For `Hardcore` it is the achievement set's
  logic that decides, as on every emulator.
- **Input produced outside the process**: an operating-system macro tool,
  a hardware turbo pad. Whether our own turbo and remap count as local
  devices is the claim's rule (§15).
- **A second emulator** running the same content beside this one.
- **A modified build.** Evidence identifies a build; it does not prove
  the binary is that build.

---

## 11. Consequences

- The M2 pixel pipeline is written against `PixelCode`, spans and the
  `LayerSink` parameter from the start. Retrofitting any of the three
  means rewriting the renderer.
- A tile-pack user pays for `Inspect`. If gate L says that is too much on
  a composition, the remedy is a third instantiation for that
  composition, which ADR-0004 §8 would have to allow.
- Board audio profile mismatches refuse a netplay session. The handshake
  can adopt the host's profile; that is the netplay ADR's choice.
- A picture is torn in frames where software moves the raster under the
  cut. No ordinary title does.
- Soft-patched content, default hacks and any shader are eligible for
  claims. Tile packs, HD rendering, FMV overlays and replacement audio
  are not, in v1.

## 12. Gates

No performance, fidelity or compatibility result is claimed. Each gate
names its experiment and what happens if it fails.

| gate | experiment | on failure |
|---|---|---|
| **C — frame cut** | Fixtures: steady NTSC and PAL, interlace on and off, V28/V30 switches, a fast clock mode entered mid-field, NTSC V30. Require: `aligned` on every steady frame; the same cut times however runs are split; a bounded return in the last fixture. A ROM that samples the pad in its vertical-interrupt handler must see a level submitted at the preceding cut. | Revisit the edge named in `crates/top-vdp/src/lib.rs`, or adopt the floor rule of §14. |
| **V — field form and adapters** | Mixed H32/H40 lines, mid-line colour and priority changes, MD under 32X in both widths, interlace transitions. Compare spans, select track, aspect, parity and callback geometry. Padded pitch, declined formats, dupe and AV flags on ADR-0006's pinned hosts. Measure resolve cost, copies, bytes, p99 frame time on ARM64 and x86-64, and audio drift under interlace cadence. | Narrow the fine grid, or report the cadence, before enabling that geometry. |
| **A — mix** | Impulses, saturation, channel isolation and long PAL and NTSC sample counts against independently generated references. Split runs at sample edges and restore between them: PCM, indices and state must equal an uninterrupted run on every architecture. | Revise the mixer before any board-fidelity claim. |
| **L — tap** | Release assembly and allocations of `Play` against a hooks-removed build: no tap code. Canonical digests and state hash equal with the tap on and off. 1× recomposition equal to native on every fixture, including sprite overlap, mid-line pattern writes, masks and shadow/highlight. Cost of `Inspect` with only the tap on, per composition, against `Play`; bytes per field; arena overflows. | Disable packs on a composition that cannot hold 1×, or propose the third instantiation. |
| **H — recognition** | Synthetic ASIC transfers by DMA and by CPU copy, partial overwrites, identical cells of different origin. Per 32X renderer and FMV profile: seek, skip, pause, rollback, occlusion. Zero false substitutions; coverage reported. CPU compositor cost at each scale on M15 hosts. | Native fallback wherever evidence is ambiguous; cap the scale. |
| **P — gate conformance** | The same inputs under `Play`, trace only, an overflowing trace, a stopping `Mux`, replay, two hosts: equal hashes, stop positions and read-to-clear effects, no duplicate notification. Every row of §10.3 attempted at every public entry point, with a queued poke and a stale mirror raced against entry, a forged recovery request, a `Migrated` file, pause at every frame, and a leave mid-match. | No claim may survive a failed check; the row is a release blocker. |
| **R — confirmation** | A corrected input that adds or removes an unlock or a media cue: corrected audio, layers, state, digests and journal equal straight-line play. One seed, durable byte, patch, timestamp or boot identity changed at a time: admission fails or the first cut mismatches. Checkpoint hashing and replay cost on the M15 workload. | The driver stays unavailable to claims. |

## 13. What this ADR does not decide

The netplay protocol and what follows a desync report; the movie file
format; RetroAchievements' approval of any driver or setting (E10.1); the
pack format; the numeric DAC and filter tables; the 32X output mux's
behaviour; HDR.

## 14. Alternatives rejected

- **Snapshot VRAM, or export only the winning pixel.** A mid-line rewrite
  changes the snapshot, and a replacement with a transparent subpixel
  needs the covered plane. Recording fetches keeps both.
- **End the frame where the raster ends, found during the run.** `Play`
  cannot choose a cut after passing it (§2). The Atari 2600 detects
  the boundary one tick in advance ([ADR-0020](0020-atari-2600-family.md#amendment-to-adr-0005-21)).
- **A floor instead of a prediction.** Target the earliest time the field
  edge could occur under *any* future write, and repeat until the edge is
  reached. Every frame stays aligned, at the price of several runs per
  frame and of a per-model function that must be a proven lower bound.
  Rejected for v1: it buys alignment only in frames where software moves
  the raster. It is gate C's fallback.
- **A fixed host frame grid.** Interlaced fields then drift against the
  grid, some intervals hold no field edge, and every frame cut has video
  in progress that every slot would have to carry.
- **RGB as the canonical pixel.** §3.1.
- **One resolved raster for MD and 32X.** §3.1.
- **Render HD into guest RAM, or replace sectors with decoded HD video.**
  A guest checksum or a timed sector read sees different bytes.
- **Let the audio callback run the machine.** Device drift would change
  CPU progress across hosts. A fixed grid confines correction to
  playback.
- **Live bus reads and arbitrary callbacks for tools.** A peek could
  acknowledge an interrupt; a callback could see provisional state.
- **A third instantiation, `Play` with a tap.** Half again the hot code of
  every composition, for one feature. Kept as gate L's fallback.
- **A GPU compositor in v1.** It needs an off-screen target the backend
  trait does not have, and its output cannot be checked by digest.
- **Two classes.** §8.1.
- **Three feature toggles, or proof by final hash.** A debugger handle
  taken before entry passes a UI toggle. A cheat switched off before the
  last frame leaves no final-state difference. Each operation is gated,
  and provenance is kept for the epoch.

## 15. Follow-ups outside this file

This ADR edits no accepted ADR. Proposed amendments, each for its own
decision:

| # | ADR | proposal |
|---|---|---|
| A1 | ADR-0004 §8, §9 | Name `LayerSink` (and the stem sink) as observation that rides on a device's render call, selected by `Exec` like `B::OBSERVED`; add layer and stem capture to "what sits on observation"; extend the hook-guard lint to `T::ENABLED`. Additive. |
| A2 | ADR-0006 §1.2, §1.6 | State that a frame of `run_frame` is the field interval of §2 here; that `FrameRef` has the fields of §3.3; that the mode's switch also covers pause rate, informed presentation and `Inspect`; and that hacks at registry default are configuration. §3.1's sentence on the HD compositor is answered by §8.3. Additive. |
| A3 | ADR-0003 §3, §3.1 | Add the mixer's history to the state table and the audio board profile to identity; point "frame boundary" in §10 at §2 here. Additive. |
| A4 | ADR-0001 item 5 | Optional: a fourth foundation crate, `top-av`, in place of `top-bus::av`. Not needed for this ADR. |
| A5 | ADR-0006 §3.1 | Later, for a GPU compositor: one off-screen target and one named built-in pipeline. Not needed for v1. |

Other follow-ups, for the orchestrator:

- `crates/top-vdp/src/lib.rs`: name the field edge and `FIELD_MAX`, with confidence; state
  the aperture.
- The 32X system spec: the signals the output mux samples and the flags
  of `PixelCode` bits 19–23.
- `tools/arch_lint.py`: `top-enhance` may depend on `top-bus`; the tap
  guard; no `Inspect` reachable from the gate's epoch path.
- ROADMAP: E2 (pixel pipeline shape), E3.5 (adapter rules of §5.3), E10.1
  (§10), E16.1 (classes).
- Unknowns to file, not numbered here because other branches are
  allocating numbers: whether RetroAchievements counts frontend turbo and
  remap as fair input in hardcore; whether it admits run-ahead; the
  numeric DAC ramp per board beyond U-0106's shadow and highlight.

## 16. Review disposition

Every finding of `adr-0005-review-fable.md` is applied here. Revision 1's
positions that the review confirmed are kept without change: output
belongs to its pass (§5.4); two instantiations, not three (§7.3); the
class resolved from granted capabilities (§8.1); the cold boot on taint
and the refusal that does not drop the mode (§10.2); private recovery
(§10.4); the evidence list (§10.5); the host boundary (§10.6).

| # | finding | severity | where |
|---|---|---|---|
| 1 | the frame cut is undefined: position, how a run reaches it, termination | blocking | §2, gate C |
| 2 | the canonical pixel is a colour through an unknown DAC ramp | major | §3.1, §3.2, §6 |
| 3 | one resolved raster has no normal form when two dot clocks overlap | major | §3.1 |
| 4 | the rectangular projection is unbounded | major | §3.2 |
| 5 | the layer hook names a path ADR-0004 does not have; no crate can hold the types | major | §1, §7.3, A1 |
| 6 | the cost of the tap *when used* is not stated | major | §7.3, gate L |
| 7 | patches are classed with cheats and refused in the mode | major | §8.1, §10.3 |
| 8 | registered hacks are refused in the mode | major | §8.2, §10.3 |
| 9 | every shader is refused in the mode | major | §8.1, §10.3 |
| 10 | pause is not gated; slow motion is not defined as a command | major | §10.3 |
| 11 | one restriction set for three consumers conflates purity with pace | major | §10.1, §10.5 |
| 12 | the GPU compositor does not fit the backend trait it cites | major | §8.3, A5 |
| 13 | the sink contracts have no signatures; hosted frames are not representable | minor | §3.3, §4, §5.2, §7.2 |
| 14 | filter history as state: the consequence for identity is unstated | minor | §4, A3 |
| 15 | libretro adapter: format fallback, forced bob, AV-info on cadence | minor | §5.3 |
| 16 | six names for the mode and its users | minor | §10 |
| 17 | no inventory of where the mode leaks | minor | §10.7 |
| 18 | tap: no acceptance test per field; Mode 4 and interlace-2 cells unaddressed | minor | §7.1, §7.2 |
| 19 | no decision in brief, failing scenarios or revision history | note | §0, throughout |

## Owner questions

None blocks acceptance. Three decisions in this revision are taken against
VISION.md under the owner's delegation and are listed so they are seen:
soft-patched content is eligible for claims under its own identity; hacks
at their registry default are eligible; any final-presentation shader is
eligible while packs and overlays are not, in v1.

## Amendment (2026-12-23) — Mega Drive picture aspect

Decided by the architecture guardian for
[#197](https://github.com/Tower-of-Power/topemu/issues/197). It completes the
Aspect and Crop entries of §3.2 for the Mega Drive, Mega CD, 32X, 32X CD and
Mega LD sessions, which share one constant.

**Problem.** The active area and the full raster were both labelled 4:3. The
full raster also holds borders, blanking and sync, so changing "Video area"
changed the shape of every pixel.

**Rule.**

1. The active rectangle of the nominal mode is 4:3. This holds for H32 and
   H40, for 224 and 240 rows, and for NTSC and PAL. It is the convention of the
   Master System family ([ADR-0015](0015-sms-gg-family.md)).
2. The full raster keeps the pixel shape of that rectangle:

   `aspect = 4/3 × (raster width / active width) × (active rows / raster rows)`

   Both widths are in reference ticks and the active width is always 7680. The
   raster width is that of the surface's grid: 10080 ticks on the native H40
   grid and 10260 on the others.
3. The raster rows are those of the progressive raster: 262, 313, or 512 for
   NTSC with 240 rows, whose line counter never jumps. The one row
   more or less of an interlaced field does not move the rectangle.
4. A 32X view with several panes multiplies the aspect by the number of panes.
5. Mega LD follows the same rule, through the shared constant.
6. Pixel shape is equal inside one mode only. 224 and 240 rows each fill 4:3,
   so their pixels differ.

| Full raster | H40 native grid | H32 and fine grid |
| --- | --- | --- |
| NTSC, 224 rows | 1.496 | 1.523 |
| NTSC, 240 rows (512-line raster) | 0.820 | 0.835 |
| PAL, 224 rows | 1.252 | 1.275 |
| PAL, 240 rows | 1.342 | 1.366 |

**Consequences.** The default picture, the active area, does not change. The
aspect is presentation: no digest of §6 and no savestate identity depends on
it.

**A different convention from the NES family.** Here the nominal active picture
is 4:3. [ADR-0029](0029-nes-family.md) derives a pixel aspect from the Rec. 601
sampling rates, which would make the NTSC active area 64:49. Unifying the two
is a separate decision.

## Amendment (2026-12-23) — the Mega Drive board output filter

§4 makes the board audio profile machine identity because its history is
machine state. The Mega Drive board output filter
([specification](../../crates/top-audio/src/md/filter.rs)) is an exception. It is the
last linear stage before the host's percentages, nothing in the machine
reads it, and it advances only on samples whose audio is kept, so that a run
that discards audio does not pay for it.

- Saved states, rollback slots and Positional images carry the selected
  board and the filter history. A load continues the sound.
- The state hash reads the filter as the unseeded bypass. Runs that keep,
  mute or discard audio, or that select different boards, compare equal.
- The selected board is not part of the movie header or of the netplay
  handshake. The audio digest of §6 does depend on it, so an audio
  comparison must state the board.

The rest of §4 stands: the mixer, the PSG rate conversion and the FM
reconstruction are hashed state, and `audio_projection()` stays a
compatibility key.

## Supersession

None. This decision fills the core-side contracts reserved by ADR-0006
§4.2 and the decisions reserved by ADR-0003 §17.

## Revision history

- r1, 2026-11-30, gpt-6.2-astra: first proposal.
- r2, 2026-11-30, fable-5.2: applies `adr-0005-review-fable.md` (accept
  with changes). New: the frame interval (§2); pixel codes, per-source
  rasters, the select track and the DAC profile (§3); two bounded
  projection grids; signatures for `FrameRef`, `AudioSink`, `EffectSink`
  and `LayerTap`; `VID2`; the `LayerSink` hook and its cost; five classes;
  the CPU compositor; claims, pace-bound clauses, the pause rule, the
  operation table and the leak inventory; gate C; amendment proposals
  A1–A5. Section numbers changed throughout.
- r3, 2026-12-20, ADR-0030 expands the §3.1 tag and distinguishes
  legacy flags from native RGB888. The §6 stream and §7 tap are unchanged.
- r4, 2026-12-23, the Mega Drive picture aspect amendment completes §3.2.
- r5, 2026-12-23, the board output filter amendment takes that filter out of
  the state hash and of machine identity (§4).
