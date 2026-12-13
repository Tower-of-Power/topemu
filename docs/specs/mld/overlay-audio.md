<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega LD / video overlay and disc sound

- System / chip: `mld` / video overlay and disc sound
- Status: draft (M-MLD R1, reference 791)

**Provenance.** Stage 1 under [clean room](../../process/CLEAN-ROOM.md).
I read reference source and will never implement any M-MLD component.

## Claims, citations and confidence

[Pin](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98)
means `ref: ares@99a40a48677075c4b6b120ef69c656fe48fbed98`.
Ranges are inclusive. Each pin citation assigns **single-source (ares)**
to its paragraph or table, including derived examples, unless marked otherwise.
P0 gives the manual links and comparison sources.
Plan rules are project
choices. No new hardware measurements or retail runs.

R = pin `ares/md/mcd/megald.cpp`, D = `ares/md/mcd/cdd.cpp`,
V = `ares/md/vdp/` and S = `ares/ares/node/video/screen.cpp`.
Registers follow the [bridge](pac-bridge.md). Geometry is in integer
samples and lines, with zero-based origins.

## Behaviour

### 1. Inputs and genlock

Pioneer ARP2779 p. 4 and ARP2757 pp. 106, 111–112 (**official**) show
PAC video and sync, separate video attenuation paths, and audio summing.
The PAC supplies FM and PCM. The player has analog and digital disc
paths, including digital mute for PAC CD-ROM operation. The diagrams
do not establish a numerical DAC or gain curve.

**Approximation** (R:1969–1994,3085–3151, V `main.cpp:179–192,244–257`,
plan D5). Assume stable registration on the VDP raster. Do not steer
the [transport](ld-drive.md) from VDP parity. Source fields nominally
arrive at 60,000/1,001 Hz. The pin's author reports relative roll with
I0C.3 clear and a stable overlay with it set. The model omits that roll.
Clock direction, drift and lock acquisition remain **unknown** (U-0867).

| I01 bits 7–6 | Picture | Eligible disc audio before local controls |
|---|---|---|
| 0 | VDP alone, ignore both weights | Digital |
| 1 | Overlay, no explicit field select | I0D.4 clear digital, set analog |
| 2 or 3 | Overlay, field selection available | Both |

Table from R:1246–1305,2730–2737,3160–3171 and D:203–207. VDP-only
display leaves disc motion and stop detection intact.

### 2. Memory and fields

**Picture acceptance** (R:1953–1995,2574–2611,2679–2755). Distinguish
the address currently under the pickup, the picture accepted for the
next raster, and the picture being shown. A picture includes its side,
region and index. After the drive's skip and step decisions:

- I0C.2 disables LD video. An update under blank with hold clear
  invalidates the latch. A hold requested without a valid image waits
  for the next eligible picture. Blanking while already held preserves it.
- I0C.5 holds a valid stored image and its field settings across seeks
  and register edits. It does not stop sound or sector progress.
  Releasing allows a subsequent eligible update. Toggling .1 alone
  does not erase the held picture.
- At acceptance, if I01 mode ≥2 and either I0C.1 (memory) or .3 (sync)
  is set, latch I0C.0 as first field (0) or second (1). Bit 4 alone
  does not enable selection. A repeated picture normally bypasses
  updates, but still mode can reconsider the field. A change to the
  field selector is not a seek.

**Raster boundary** (R:3121–3199). At LD line zero use the pending
picture if any, starting its automatic phase at first field. Otherwise
toggle phase only when .5, .3 and .1 are all clear. Explicit selection
overrides that phase. Sample blank for this raster from .2 or requested
player pause without hold. The pin uses the actual pause latch, distinct
from a drive stopped by a picture code. Blank or no picture contributes
black on the LD input, leaving the faders operative. A failed media
read is a fault, never another definition of blank (plan A1).

**Projection** (plan D5, V `vdp.cpp:61–121`, S:278–320,450–457).
Take one VDP field per output raster and keep its parity. For an
interlaced VDP use the current parity's row (2y + parity in a paired
raster) for row y, including the corresponding backdrop flags. Do not
weave adjacent LD fields, use VDP parity to select LD, or change VDP
field progression when I0C.0 changes. The pin doubles the ordinary
interlaced viewport height but overrides lines before its ordinary
deinterlacer. Its progressive overlay alignment does not establish
true interlaced output. The single-field rule is a project projection.

### 3. NTSC V28 aperture

R:3085–3117,3171–3272,3307–3319, V `vdp.hpp:45–57`, `vdp.cpp:61–121`,
`main.cpp:179–192,244–257`, S:253–260,278–288,442. Work in a full
1,495 × 262 field. In VDP counter order `$0E8–0EA`, `$1E5–1FF`,
`$000–0E7` map to LD lines 0–2, 3–29 and 30–261 respectively.
Source row = line plus 0 or 263, capped at 524. Normal view starts at
line 30 (19 omitted and 11 more cropped), height 224. Thus the first
active rows are 30 and 293. Overscan retains the full field.

Discard columns 0–117 of the [910 × 525 picture](media-mmi.md) for
display only. Scale the remaining 792 samples onto 1,495 by area.
For sample x, average each channel over the source interval bounded by
x and x+1 scaled by 792/1495, weighting fractional pixel overlaps,
round half up. The pin clamps the last right endpoint to 1494 before
scaling, leaving the last LD sample black. Use exact rational overlaps
for deterministic tests (plan D4). Float rounding in the pin can differ.

| Quantity in full-line samples | H32 | H40 |
|---|---|---|
| Active VDP dots × replication | 256 × 5 | 320 × 4 |
| Start of VDP left border | 40 | 68 |
| Left border length | 65 | 52 |
| First active VDP sample | 105 | 120 |
| Normal view start before empirical correction | 105 | 120 |
| Correction to view start | 0 | −15 |
| Normal LD interval, end exclusive | 105,1385) | [105,1385) |

The pin offsets the mixed row by 40 in both cases and then takes a
viewport at 65, width 1,280 (nominal 320 at ¼ scale). H40 therefore
shows 15 samples before its active origin and trims 15 at the other
end. Apply the correction once, only without overscan. It is in output
samples, **not** 15 H40 dots. Overscan starts at zero. The offsets are
empirical (R:3173–3180,3311–3319), with no measured universal calibration.

### 4. Key and levels

**Backdrop** (V `dac.cpp:1–55,68–109`, `main.cpp:305–337`, R:3274–3298).
Resolve [MD layers and intensity (`crates/top-vdp/src/lib.rs`) first. Use the resulting
pixel's origin even if a solid tile has the same RGB or palette index
as the backdrop. A sprite shadow/highlight operator that reveals the
underlying pixel retains that pixel's origin. Apply intensity to the
VDP colour before blending. Ordinary generated borders, disabled
display fill and CRAM dots in the pin carry the backdrop marker. At
positions with no VDP row or before its border origin the pin instead
supplies zero, without that marker. Do not infer the marker from black.

**Projection choice** ([ADR-0005 §3](../../adr/0005-presentation-enhancement-integrity.md),
MD DAC levels (`crates/top-vdp/src/ports/render.rs`)). Map each three-bit
component through the selected DAC profile's normal, shadow or highlight
row (default `measured/1`). A blank with no signal contributes black.
Keep the marker out of the colour lookup. For pin comparisons record
the palette used (V `color.cpp:1–21`).

**Weights** (R:2142–2161,3203–3215,3274–3303). Sample I1A bits 7–2 for
graphics and I1B bits 7–2 for backdrop at line composition, including
writes made during input staging. A level k from 0 to 63 gives roughly
k/63 VDP and the complement LD. Zero is LD alone and 63 VDP alone.
The pin's integer rounding can be specified for one channel by these
quantities, with V and L already 8-bit intensities:

- The VDP coefficient W is the six-bit pattern repeated to fill 16
  bits, most significant bits first. LD gets 65536 − W.
- Each contribution is the floor of (channel × 257 × coefficient)
  divided by 65536. For their sum plus 128, called N, the output is
  floor((N − floor(N/256))/256). Output is opaque.

**Near-black** (R:2113–2141,3282–3298). The author's observations
suggest I19.0 can expose full VDP over dark **LD** with a history-dependent
delay on bright edges. The pin stores the bit and applies no such key.
Threshold and lag are **unknown** (U-0868). Follow the pin.

### 5. Disc sound

**Source phase** (D:176–190,233–240,275–289, R:57–71). Both sources
are signed 16-bit stereo at 44,100 pairs/s. Digital is zero off an audio
track or outside play. RawAudio may sound on data. The pin reads digital
at the old pair then analog at the **updated** address, including jumps
at sector boundaries. It still looks up a stationary analog pair outside
play, potentially repeating a nonzero level. Missing/out-of-range analog
contributes zero in the pin. Mode 2 step/still silences both. A held
picture does not freeze either source.

**Routing and rounding in the ares pin** (D:203–284, R:1996–2040,2182–2256).
Apply §1 first. The table describes the pin's intermediate rounding.

| Control | Effect in ares |
|---|---|
| I0D 7–6 | In mixing modes 2 suppresses digital, 3 bypasses digital gain, 0/1 normal. Mode 0 of I01 always bypasses gain and ignores suppression. |
| I0F | Digital level divided by 255, truncate toward zero before routing. |
| I0D 1–0 | 00 stereo, 01 left to both, 10 right to both, 11 halve each toward zero in mixing modes. In game-only mode 11 duplicates left. |
| I0E | .7 or low pair 11 mutes analog. Otherwise 00 stereo, 01 left to both, 10 right to both, before attenuation. |
| I1E | .1 enables changes. .2 clear targets both outputs, set selects left (.0 clear) or right (.0 set). .3 set latches mute immediately on control write. |
| I1F | With enable and .3 clear, write attenuation a to target outputs and clear their mute. Gain (256 − a)/256 rounded down after multiplication. FF leaves 1/256. |

The pin also applies the **control byte itself** as attenuation when writing
enabled I1E with .3 clear, until I1F is written. On staged commit both
are applied in index order. Disabling further changes leaves the
per-output settings intact (R:296–321,2210–2255). No corresponding
MD or PCM gain is established here.

**Routed level contract** ([ADR-0017](../../adr/0017-mega-ld-composition.md#audio-before-saturation),
project choice). For each stem and output channel form one exact rational
product and truncate **once toward zero**. A muted or disabled stem gives zero.

    out = trunc(x × (I0F/255) × route × (256 − a)/256)

Here x is the selected input sample. Duplication selects the same left
or right x for both outputs. The route factor is 1 for stereo or duplicate
and ½ for halve. Replace I0F/255 with 1 for analog or digital bypass.
Use a = 0 for digital and the latched output attenuation for analog.
Thus analog −257 at a = FF gives −1 here, while the pin floors it to −2.

**Timed levels** (ADR-0017, project choice). Preserve the earlier part of
a line or pair. Integrate the preceding level up to each effective control
edge, then recompute from the retained raw pair. At a tie, samples see old
levels and new intervals start with the changed controls.

**Saturation** (D:267–289, plan D4/C4). The pin clamps digital plus
analog per channel to [−32768,32767] before its disc DAC. The project
contract instead keeps headroom through resampling and summation with
the other sources and saturates once at final signed output on the
power-on 48 kHz grid. Preserve gain edges in emulated time, even while
delivery is disabled. Neither clipping rule is a measured board curve.

## Divergences

P0 §3, Nemesis L:556–590 (**single-source**) predates the classification
tests. Prefer the pin. R:1255–1265,2187–2200 describes possible sticky
digital mute on return to game-only and a roughly half-second first
analog fade with a possibly immediate second mute. Neither is in the
executable mix. R:2679–2716 reports paused seek latching beyond what
the advancing cursor alone demonstrates (see [drive divergences](ld-drive.md#divergences)).

## Open questions

- [U-0867](../../unknowns/U-0867-mld-genlock.md) — clock lock and parity
- [U-0868](../../unknowns/U-0868-mld-key.md) — classification and attenuation
- [U-0869](../../unknowns/U-0869-mld-audio.md) — phase, mute and transfer curves

## Test expectations

**Single-source (ares), §§2–5.** With I01=80 and I0C=02/03, alternate
two field markers on accepted pictures. Repeat under hold, explicit
blank and pause. At I1A=FC and I1B=00 a tile stays opaque while an
identical-colour backdrop shows LD. Repeat with an operator sprite and
border. At k=32, V=255 and L=0 expect 130. Mark the H40 active origin
at normal x=15 and H32 at x=0. I1E=06 then I1F=80 halves left only.
For analog −257 at FF expect −2 in the pin and −1 under ADR-0017.
Test mode-0 duplicate and a step mute.

**Plan T2b.** Vary VDP parity independently of LD selection. Check
equal picture identities, flags, weights, resolved colour and audio
digests across a restore under hold, between two gain writes and during
overload with an opposite-sign third source. Include a cold picture miss
and disabled delivery.
