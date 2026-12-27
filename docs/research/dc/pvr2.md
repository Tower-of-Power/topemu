<!-- SPDX-License-Identifier: MPL-2.0 -->
# PowerVR2 pixel arithmetic and ordering

R-03 · [#2857](https://github.com/Tower-of-Power/topemu/issues/2857) · Dreamcast only · See also the [complete rounding and sorting specification](pvr2-rounding-and-sorting.md)

For a picture comparison, use the bytes written to texture memory by
[TopEmu's software renderer](../../../crates/top-pvr2/src/lib.rs). In particular,
**blend both equal-depth translucent fragments, earlier one first**. A replay
of the same scene in the offline reference can lose the second fragment.
[ADR-0060](../../adr/0060-dreamcast-family.md#correction-2026-12-24--reference-for-the-picture)
gives Sega's specification precedence in such conflicts. [Plan D7–D8](plan.md)
requires the GPU to match the software result, including provisional choices.

## Evidence and confidence

This is a source reading. No reference was run and no console measurements
were made. Each file and line range below belongs to the revision keyed here.

- **S** — Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999
  ([R3](README.md#references)). Section references carry forward the project's
  manual readings cited in the linked modules and ledger. `official` for the
  documented rule. Where text and figures disagree the choice is called out.
- **R** — [skmp/refsw-offline](https://github.com/skmp/refsw-offline/tree/cd4551565257e3f567e9d87f3d518be6b45d05b2),
  `cd4551565257e3f567e9d87f3d518be6b45d05b2`, the picture reference.
  Paths start in `src/`. Follow the offline render path (`main.cpp:69–73`).
- **F** — [flyinghead/flycast](https://github.com/flyinghead/flycast/tree/6c97987589022eb883dcdc02c02ed69f1c44d247),
  `6c97987589022eb883dcdc02c02ed69f1c44d247`, the timing reference and a
  comparison for missing picture features. Paths start in `core/`.
- **T** — [TopEmu](https://github.com/Tower-of-Power/topemu/tree/4abcb504e3c5947b8471f7bdd821aad1915a5374),
  `4abcb504e3c5947b8471f7bdd821aad1915a5374`. Short paths start in
  `crates/top-pvr2/src/`. T describes the current implementation.

R and F each mean `single-source`, high confidence about the specified path
for ordinary finite inputs, low confidence about undocumented silicon details.
T choices beyond S remain `unknown` on hardware. Examples below are arithmetic
predictions at the named stage, before any later rounding.

## Depth and colour

**Depth.** Larger reciprocal depth (1/W) is nearer. R fits a plane to the
first three vertices, evaluates it in tile coordinates and compares and
stores a float directly. There is no explicit mantissa reduction or epsilon.
An exact edge counts as covered. Bits 0 and 1 of `HALF_OFFSET` independently
move the depth and shading samples from the pixel corner to its centre.
R uses the stored depth for perspective correction even if those samples
differ. T evaluates depth again at the shading point. T rounds each floating
operation to nearest binary32. The precision of the chip and ownership of
shared edges remain U-5223 and U-5238.
(S §§3.7.9.1, 8.4.2, R `pvr_regs.h:365–374`, `refsw_tile.h:34–60`,
`refsw_tile.cpp:111–129,248–250,329–355`, `refsw_pixel.cpp:440–486`,
T `number.rs:4–22`, `setup.rs:176–184,194–202`, `shade.rs:197–229`.)

**Attributes.** R interpolates colour components and texel coordinates
weighted by vertex 1/W, then multiplies by the reciprocal of the pixel depth.
Flat shading assigns vertex three's colour to all corners. A short UV is the
upper half of a binary32 number with zeros below. Base and offset channels
become unsigned bytes by truncation for in-range results. T keeps flat colour
directly and rounds Gouraud channels to nearest with halves up, saturating at
255. Thus an unshadowed channel of 12.5 gives 12 in R and 13 in T.
(R `refsw_tile.h:73–110`, `refsw_tile.cpp:139–143,167–190`,
`refsw_pixel.cpp:209–252`, T `shade.rs:117–137,211–224`.)

**Shading and accumulation.** Decal takes the texel. Modulate multiplies RGB
and takes texture alpha. Decal alpha mixes base toward texture by texture
alpha and keeps base alpha. Modulate alpha multiplies all four channels.
On textured polygons add offset RGB with saturation. Clamp all four channels
when enabled, then apply fog, then blend. The source is the shaded pixel or
the secondary buffer. Read and replace the selected destination buffer.
Each side can use zero, the opposite colour, source alpha, destination alpha
or their complements. Add the two weighted contributions before discarding
eight fractional bits and saturate each channel at 255.
(S §3.7.9.2, R `refsw_pixel.cpp:150–206,254–303,340–355,403–432`,
T `shade.rs:215–245,274–313`.)

R counts a byte factor in 256ths and its complement from 255. Even a
source-only blend of 255 with factor one yields 254. T counts an extra
256th for factors 128 through 255 in products, mixes and blending. This
preserves the endpoints and makes complementary weights sum to one. The
endpoint requirement follows from punch-through. The intermediate mapping
is provisional ([U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)).
(R `refsw_pixel.cpp:164–195,259–292`, T `shade.rs:28–38,89–107`.)

## Texture levels and filtering

**Layout is settled.** A twiddled mip chain is square with the U dimension.
Count texels from the start of the levels. Three padding slots precede the
single texel, then each successive square follows immediately. For side
`s ≥ 2` the starting slot is `(s² + 8) / 3`. A slot occupies two bytes, one
byte or half a byte for direct, 8-bit palette or 4-bit palette respectively.
For 16-bit VQ, skip the 2,048-byte code book and count one index byte per
four slots, retaining the position within the block. Thus the 8×8 level
starts at slot 24, byte 48, 24, 12 or 2,054 respectively. Raster textures
skip no smaller levels. Format 7 means ARGB1555. The 1×1 YUV level uses RGB565.
(S §§3.6.2.4, 3.6.4, 3.7.9.3,
[U-5222](../../unknowns/U-5222-dc-texture-mipmap-offsets-and-reserved-format.md),
T `crates/top-pvr2-format/src/texture.rs:33–55,185–195`, `texture.rs:92–105,126–150`.)

**Level selection remains open.** R skips the smaller levels using the U size
and exposes just the full-size image. Its VQ conversion adds the code book
separately. Neither trilinear mode supplies a result. T also samples the
largest level. With mip maps, pass A uses bilinear and B returns zero before
any alpha override. Without them both use point sampling. S defines the
2.2 level adjustment as a multiplier on D, with adjusted D of 1 at full
size and 2 at half size. F's GL path can delegate minification to the host
with an LOD bias. For textured, mip-mapped, non-punch-through trilinear draws
it weights pass B by the fractional part of the adjustment and A by the
remainder to one. This does not establish either hardware D equation or
the transition rounding ([U-5239](../../unknowns/U-5239-dc-pvr2-mip-level-and-bump-equations.md)).
(S §§3.4.7.1, 3.7.9.2, R `TexCacheEntry.cpp:104–126,158–164,188–226,381–405`,
`TexConv.h:403–420`, `refsw_pixel.cpp:115–145`, F `rend/gles/gldraw.cpp:124–133,214–234`,
`rend/gles/gles.cpp:341–343`, T `texture.rs:193–234`.)

**Sampling.** In R and T, measure each coordinate in 256ths of a texel,
subtract 127 if `HALF_OFFSET` bit 2 is set, then truncate toward zero.
The lower eight bits give the fraction, the signed whole part selects the
point sample. Apply clamp, otherwise mirror if enabled, otherwise wrap,
separately to each neighbour. Ignore-texture-alpha forces 255 after sampling.
(R `refsw_pixel.cpp:72–147`, T `texture.rs:193–250`.)

For bilinear sampling R pairs each fraction with its difference from 255.
Each of the four channel contributions loses its low 16 bits **before**
addition. T complements from 256 and discards the low 16 bits **after**
addition. Four alphas of 255 with both fractions 128 give 251 in R
(63 + 63 + 63 + 62) and 255 in T. Only the latter reaches a threshold of
255. Compare the filter output directly because R's list path bypasses the
punch-through test.
(S §§3.4.3, 3.4.7.2.2, R `refsw_pixel.cpp:121–135`, T `texture.rs:254–265`.)

For direct 1555, 565 and 4444 texels R fills missing low bits with zeros
except for one-bit alpha. T repeats high bits for twiddled data and uses
zeros for raster data, expanding one-bit alpha in both. For YUV, centre U
and V at 128. Truncate each signed chroma correction toward zero before
adding it to Y, then clamp to a byte. The RGB corrections are 11V/8,
−(11U + 22V)/32 and 55U/32. In R the YUV converter puts red in the low
byte, which the sampler and RGB565 writer treat as blue on a little-endian
host. Expect red and blue to trade places relative to T on a YUV decal.
(S §§3.6.1.2, 3.6.3, R `TexConv.h:105–131,157–225,235–304`,
`TexCacheEntry.cpp:281–294`, `refsw_tile.h:102–111`,
`refsw_pixel.cpp:107–121,154–163`, `refsw_lists.cpp:476–482`,
T `texture.rs:10–19,155–170,271–314`, `frame.rs:172–183`.)

## Which fragments contribute

S §§3.4.2–3, 3.7.7 and 3.7.9.1 give the order below. T uses the pre-sort
bit in control word 0 (bit 29) for six-word regions and `ISP_FEED_CFG` bit 0 for
five-word regions. Compare **per pixel**, so two crossing surfaces can trade
places within a tile. List position counts primitives in traversal order,
including those in a strip, independent of parameter addresses.
(T `crates/top-pvr2-format/src/region.rs:15–30`, `scene.rs:15–24,158–166`,
`passes.rs:66–100,144–263`, `series.rs:208–229`.)

| Pass | Rule in T | Difference in R |
| --- | --- | --- |
| Opaque | Compare incoming depth against stored depth using the polygon's mode. A passing polygon replaces the tag. Write-disable preserves the old depth. | A pass always replaces depth. |
| Punch-through | Admit depths at least as near as opaque, ignoring polygon compare. Try nearest first, later first on ties. Use area 0 for the alpha test. On failure try the next candidate. At or above the threshold keep that depth and shade with final alpha 255 before blending. | A nearer or equal fragment replaces the tag and depth unconditionally. These tags are shaded as opaque, so the alpha-test option in the blend unit is bypassed. |
| Automatic translucent | Ignore polygon compare. Admit equality with opaque but exclude equality with a surviving punch-through pixel (S §3.4.3.2, medium confidence). Blend far to near and earlier to later on ties. T preserves the depth from before this list (U-5240). | Each pass picks the smallest depth strictly greater than the previous layer, initially the stored depth. The first candidate at a winning depth survives. The rest at that depth never blend. |
| Pre-sorted translucent | Process in submission order, using each polygon's compare and write-disable. Skip translucent modifier volumes. | R takes the same repeated depth passes for every non-empty translucent list. |

R's equality rejection precedes its tag comparison. With opaque depth 1 and
translucent entries A(2), B(2), C(1), D(3), T blends **C, A, B, D**.
R blends **A, D**. R resets the working depth to the largest finite float
on every pass, including the final pass that finds nothing. A later region
keeping depth can therefore see that sentinel. It is not evidence that the
chip retains the nearest translucent depth.
(R `refsw_lists.cpp:391–445`, `refsw_tile.cpp:68–79,111–129,226–243`,
`refsw_pixel.cpp:55–57,289–302,440–535`, T `isp.rs:86–123`,
`passes.rs:12–32,144–263`, `shade.rs:386–397`.)

### Modifier volumes

Evaluate opaque volumes at the winning opaque or punch-through depth. Repeat
translucent volumes at each automatically sorted layer. A covered face at
least as near as that depth toggles parity. T starts the area flag at zero
and collects parity afresh for each volume. At its last face, inclusion
unites the flagged area with the odd pixels. Exclusion intersects it with
the odd pixels. S §3.4.5.1's formula supports intersection, but its prose
would remove the inside instead. This remains
[U-5240](../../unknowns/U-5240-dc-pvr2-exclusion-volumes-and-translucent-depth.md).
R also uses OR and AND, but OR leaves the parity bit set where it was odd.
A subsequent volume can therefore start with inherited parity.
(R `refsw_lists.cpp:106–121,410–444`, `refsw_pixel.cpp:450–472,488–494`,
`refsw_tile.cpp:68–97`, T `passes.rs:106–142,202–250`.)

For a receiving polygon in area 1, use its second material and attributes,
or in intensity mode scale base RGBA and offset RGB by the low byte of
`FPU_SHAD_SCALE` in 256ths. Offset alpha survives. Disabling base alpha
forces 255 after scaling. T truncates the scaled bytes. R scales before
conversion to bytes and uses the first material even when it reads a second
one. R consults `FPU_SHAD_SCALE` bit 8 when decoding the layout, but in
area 1 it applies intensity even in two-volume mode and even when the
polygon's receiver flag is clear.
(S §§3.4.5.2–3, 8.4.2, R `pvr_regs.h:355–363`, `refsw_tile.cpp:195–243`,
`refsw_pixel.cpp:209–252,414–430`, T `scene.rs:104–108`, `shade.rs:185–224,315–324`.)

## Fog

Multiply 1/W by the unsigned high byte of the low half of `FOG_DENSITY`
in 128ths, scaled by two to the signed low byte's power. Limit the result to
[1, 256), using the binary32 predecessor of 256 at the top. Each power-of-two
interval holds 16 entries. The unbiased exponent selects the interval, the
first four fraction bits select the entry and the next eight interpolate
from bits 15–8 toward bits 7–0 of that word. For example, 2.0625 lies
halfway through entry 16. With start 0 and end 255 this gives 127 in R
and 128 in T under their respective factor rules.
(S §3.4.8.1, R `refsw_pixel.cpp:305–337,430`, T `shade.rs:326–342`.)

Table mode 1 mixes RGB toward the table fog colour using that coefficient.
Vertex fog uses offset alpha and the vertex fog colour. Both preserve alpha.
On an untextured polygon with offset enabled, T skips vertex fog. R mixes
with zero offset alpha, which still scales RGB by 255/256 and truncates.
Mode 2 replaces RGB with table fog colour and puts the coefficient in
alpha per S. R instead takes alpha from the colour register too. Disabled
fog leaves the clamped colour intact.
(S §§3.4.8.1–2, R `refsw_pixel.cpp:340–400,414–430`,
T `shade.rs:186–193,244–270`.)

## Frame-buffer writes

R's write path checks for RGB565, no horizontal reduction, no interlaced
write and a vertical step of 0x400, 0x401 or 0x800. It drops the low 3, 2
and 3 bits of RGB and writes all 32 rows unchanged in size. It supplies
neither dither nor a vertical filter (R `refsw_lists.cpp:447–486`).

**Scaling.** Follow [PVR-22](README.md#frame-buffer-scaling-pvr-22) on the
write path. T averages horizontal pairs first when enabled. The unsigned
6.10 step advances the source line per output line. For reduction, weight
the previous and next lines each by the low byte of `Y_COEFF` and the
centre by the next byte, in 256ths. Repeat missing end lines. Interpolate
filtered neighbours with the ten fractional bits. T truncates at each stage
and saturates to bytes. At 0x401 T stores 479 complete lines from 480
(figure 3-34, medium confidence). At 0x800 in type B the field bit selects
even or odd source lines and the corresponding write address. F's GL write
path treats 0, 0x400 and 0x401 as unity and otherwise scales height by
1024 divided by the step, using linear resampling when resizing.
(S §§3.4.11–12, 8.4.2, T `scale.rs:19–46,130–208`,
F `rend/transform_matrix.cpp:456–470`, `rend/gles/gldraw.cpp:696–738`.)

**Dither.** With frame-buffer emulation and dither enabled for pack modes
0–3, F's non-GLES2 shader uses a repeating 4×4 rank in fragment coordinates.
It adds the rank divided by 1, 2 or 4 in byte units for 4-, 5- or 6-bit
RGB, floors and clamps. Alpha gets a constant one-byte-unit increment.
T indexes the [existing pattern](../../../crates/top-pvr2/src/frame.rs#L63-L64)
in destination coordinates after scaling. It keeps only the integer RGB
increment, saturates before packing and leaves alpha unchanged. The other
write modes receive no dither. The hardware pattern, phase, alpha treatment
and scaler rounding remain [U-5227](../../unknowns/U-5227-dc-pvr2-sort-fog-dither-scaler.md).
(S §8.4.2 for the enable, F `rend/gles/gles.cpp:353–372,1155–1179`,
T `frame.rs:163–195`, `scale.rs:36–46`.)

## Render duration

S §8.4 table 8-29 assigns normal interrupt bits 1, 2 and 0 to ISP, TSP
and video completion. §8.4.2 requires CORE reset before restarting ahead
of TSP completion. R walks the scene without modelling elapsed clocks
(`refsw_lists.cpp:358–494`).

F schedules a single completion from the start write. With no TA context
the delay is 4,096 SH-4 cycles. Otherwise it starts at 450,000 cycles and
adds 100 per byte of current TA data summed across linked contexts, capped
at 1,500,000 cycles. A present but empty context therefore differs from
a missing one. Another request on the same timer replaces its deadline.
The callback raises TSP, ISP and video together in that call order.
(F `hw/pvr/pvr_regs.cpp:131–134`, `hw/pvr/Renderer_if.cpp:523–555,604–621`,
`hw/pvr/ta_ctx.h:142–159`, `hw/pvr/spg.cpp:266,293–310`,
`hw/sh4/sh4_sched.cpp:120–138`, `hw/holly/holly_intc.h:13–15`.)

T makes writes visible at start and schedules all three ends after 1,024
**bus clocks** per region entry, minimum one entry. It ignores a start
while ISP or TSP is pending. CORE reset cancels outstanding events. Neither
estimate measures the intervals between stages. Vary list bytes at fixed
tile count, then tile count at fixed list size, and timestamp each interrupt
separately ([U-5228](../../unknowns/U-5228-dc-pvr2-render-duration.md)).
(T `crates/top-machine-dc/src/console.rs:193–219`,
`crates/top-machine-dc/src/schedule.rs:16–30`,
`crates/top-holly/src/render.rs:99–125,136–149`.)

## Other Holly questions

The renderer consumes lists that are already built. It cannot settle CORE
read-back (U-5220), illegal TA input and overflow (U-5224) or DMA timing
(U-5226). U-5221 remains resolved by the earlier vertex tests. For list
code `110`, R skips the word and continues (R `refsw_lists_regs.h:37–46`,
`refsw_lists.cpp:322–354`). U-5225 still needs a hand-built list on hardware.
