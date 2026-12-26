<!-- SPDX-License-Identifier: MPL-2.0 -->
# Saturn VDP1 rasterisation and timing (R-05)

Use this reading for the pixel vectors (V1-17) and the board's draw budget
(V1-12). [Plan D1 and D5](plan.md) select Mednafen's software model where
the references differ. The rules below describe that model without title
overrides. **Official** means Sega's printed rule, **consensus** means the
two implementations agree on the stated behaviour, and **single-source**
identifies the model behind a choice. **Unknown** marks a hardware question.
The examples are predictions derived from the rules, with no console run.

## U-4810 Ordered pixel visits

### From commands to spans

1. **Decode** (M1, M2, Y1, consensus for aliases and vertex width).
   Commands 3, 7 and B hex repeat 2 (distorted sprite), 5 (polyline) and
   8 (user clip). After END and skip have been ruled out, C–F stop the list
   without draw-end in Mednafen (single-source M1). Read signed 13-bit
   vertices. Add the signed 11-bit local offset to positions only
   (single-source M1). Ymir takes 13 bits for the offset (Y1).
   Both take signed 13-bit differences along the two edges (M3, Y2).
   Use signed 13-bit differences across spans and for lines too
   (single-source M3). Ymir keeps the full 32-bit difference there (Y2).
   A line visits A to B.
   A polyline visits AB, BC, CD, DA in order, including both ends each
   time. A point gets one visit.
2. **Construct corners** (consensus M2, Y1 for ordinary non-interlaced
   coordinates). A normal sprite extends from A
   by the pattern dimensions minus one, with zero extent for a zero size.
   For a scaled sprite resolve X and Y independently. Zoom selector 0
   uses A and C directly. For selectors 1, 2, 3 the signed B component is
   the distance `d`. Start at A minus respectively 0, `floor(d/2)` or `d`,
   then end at start plus `d`. Form AB and DC horizontally, retaining
   direction. Distorted sprites and polygons supply all four corners.
3. **Pair the edges** (M2–M3, Y2, consensus for ordinary coordinates).
   Measure each of AD and BC by the larger absolute component, choosing X
   on equality. Let `N` be the larger length masked to 12 bits. Draw
   `N + 1` spans from AD to BC, including repeated endpoints and zero-length
   spans. At span `i` an edge of length `L` is at its nearest whole step
   to `i × L / N`. Round an exact half towards the next step only if its
   major component is negative. At that step interpolate each coordinate
   over **L** steps, rounding X half-steps forward if Y decreases and Y
   half-steps forward if X decreases. A zero denominator selects the start.
   In particular, a short edge can hold still even as the texture row changes.
4. **Walk a span** (M3–M4, Y2). For major distance `D` and minor distance
   `m`, visit one ordinary point at every major step `i = 0…D`. The
   minor displacement is the nearest integer to `i × m / D` in the
   direction of travel. Defer exact halves on filled spans in either
   direction. Lines and polyline segments advance on a half only when
   travelling left on an X-major line or up on a Y-major line (consensus).
   The fractions here and in rule 3 describe the non-overflow case.
   Mednafen compares signed 13-bit errors and ends on the first ordinary
   point matching the destination modulo 2048 on both axes. Wrap before
   pixel clipping. Extreme deltas and error overflow remain unknown on silicon.
5. **Fill diagonal gaps** (official S pp. 8–10 for coverage and repeat
   writes, consensus M3–M4, Y2–Y3 for position). Only filled spans add a
   dot on a diagonal move. For right/down or left/up take the new X and
   old Y. For right/up or left/down take the old X and new Y. Use the
   arriving sample's texture and shade for both visits. Visit the extra
   dot **first** (single-source M4). Ymir visits it second. Test each
   candidate separately and retain repeated writes, including blends.

For example, a line from (0,0) to (2,1) visits (0,0), (1,0), (2,1).
Reversing the line preserves the middle point. A filled span in the
forward direction inserts (2,0) before (2,1). In reverse it visits
(2,1), (1,1), (0,1), (0,0). With AD from (0,0) to (0,1) and BC from
(2,0) to (2,2), the three pairs of Y coordinates are (0,0), (0,1),
(1,2). These cases distinguish the two rounding stages (M2–M4).

**Finite precision** (single-source M3–M4). To extend a nearest-step
fraction `i × n / d` above to the signed error range, let `k` count the
advances already made. The distance past the next midpoint in doubled
units is `E = 2 × (i × n - k × d) - d`. On a filled span take one minor
step if signed 13-bit `E` is positive. For edges and unfilled lines
interpret **E minus one** as signed 13-bit first, then compare against
−1 for a forward tie or 0 for a deferred tie, advancing on equality or
above. This distinction matters at the wrap boundary. Apply the edge
test only on transitions, starting at index 1. The span test includes
index 0.

### Clipping, texture and shade

**Clipping** (single-source M3–M4, compare Y3). Use the user rectangle
for inside clipping, otherwise the system rectangle. With pre-clipping
enabled (PMOD bit 11 clear), reject a span whose endpoints lie beyond
the same side. A line segment or the last span of a fill still attempts
its first point as a collapsed span. Reverse an unrejected horizontal
span starting outside the X interval, including its endpoint attributes.
Disabling pre-clipping leaves the traversal in command order.

A visit inside the chosen rectangle arms an exit test, even for transparent
samples. The first subsequent visit outside ends the span before plotting.
Earlier outside visits still cost time. For a write, also require the
system rectangle, exclude the inclusive user rectangle in outside mode,
keep even X+Y for mesh and, with DIE, keep Y parity DIL and address row
`floor(Y/2)`. Ymir can skip a clipped prefix and uses a different exit
test. Boundary precision remains with U-4813.

**Sampling** (M2–M5, Y2–Y3, consensus for ordinary spans). Apply the
following rule separately to pattern rows over all spans, columns over
ordinary points, and each 5-bit Gouraud channel along an edge and then
across a span. Edge shade advances only on a real edge step. Flips exchange
the corresponding texture endpoints. For `P` outputs and `S` consecutive
source values including both ends, number outputs from zero.

- If `P >= S`, use the nearest source value on the straight line between
  endpoints at fraction `i / (P - 1)`, choosing the lower **value** on
  exact halves. A constant source stays constant.
- If `P < S`, divide the source into equal intervals and take their
  centres. The distance from the starting value in the direction of travel
  is `floor(((2i + 1) × S - b) / (2P))`, where `b` is 1 for decreasing
  values and 0 otherwise. For eight columns reduced to three this selects
  1, 4, 6 forward and 6, 4, 1 backward.

**End codes** (S pp. 81, 86–88, M3–M5, Y3). Read the starting column and
every column crossed up to each selected sample. Count each read once,
even if several outputs share it. With ECD clear the first marker is
transparent and the second ends the span before either dot of that sample.
A skipped column can therefore end a shrunk span. Reset the count on each
span. ECD set treats markers as data. For indexed modes test the original
nibble (F) or byte (FF) before masking or lookup. SPD clear suppresses
raw zero (official and consensus).

| Case | Contract (Mednafen M2–M5, single-source where disputed) | Other evidence |
|---|---|---|
| RGB | 4000–7FFF hex are markers. With SPD clear, values below 4000 are transparent. | Sega lists 7FFF and 0000 respectively. Ymir tests 7FFF and suppresses all values with bit 15 clear when SPD is clear. |
| Solid colour | For modes 0–5, test the last VRAM word as a pattern sample (low nibble, low byte or whole word). Suppress the solid colour for a transparent sample or enabled marker. Modes 6–7 pass. | Sega requires SPD set for lines and polygons. Ymir uses the supplied colour directly (Y3). |
| High-speed shrink | Only when reducing horizontally, halve both column indices rounding down, sample that sequence and map index `k` to `2k + EOS`. Enabled markers remain transparent but cannot end the span. | Ymir agrees (Y2–Y3). Sega p. 81 says to ignore markers even on enlargement. The table on p. 86 distinguishes enlargement from reduction and allows marker colours on reduction. |

Reduce eight columns to three with markers at 0 and 3, ECD clear and
HSS off. Output 0 selects column 1. The read of column 3 stops output 1
before it reaches column 4 (M4–M5). With HSS on and EOS zero the three
outputs select 0, 4 and 6. The first is transparent and the marker at 3
is never read.

## U-4811 Erase and exchange

**Official** (S pp. 35, 38–41, 45–50). VBE selects blanking erase and
persists until cleared. Set it immediately after V-blank-in. The manual
restricts VBE access between the first two H-blank-ins after V-blank-in
and FCM/FCT access between the first two after V-blank-out. Those windows
do not establish the exchange dot.

| VBE / FCM / FCT | Action for the field (S pp. 38–40, M6, Y4) |
|---|---|
| 0 / 0 / 0 | Exchange every field and arm display erase on the newly displayed buffer. |
| 0 / 1 / 0 | Arm display erase without exchange. |
| 0 / 1 / 1 | Exchange without arming display erase. |
| 1 / 1 / 1 | Erase the old display buffer in blanking before exchange. |

Other settings are prohibited. Writes to FBCR with FCM set arm one
request for the next field, with the last FCT selecting the action.
Without a fresh request manual mode neither exchanges nor arms display
erase. VBE is sampled separately (M6, Y4).

**Event order** (single-source M6–M7, normal non-interlaced timing).
Count from active line 0, with `A` active lines and `F` total lines.

1. VDP2 changes its vertical output at horizontal sync. VDP1 acts on
   the **next rising H-blank** after each transition. At line `A` sample
   VBE or a pending rotation erase and start timing. At line `F - 1`
   finish any timed erase, then apply the change request. H-blank begins
   at normal dot 320 or 352, four system clocks per dot.
2. Exchange draw and display roles only on a change. Latch erase shape,
   EWDR and the rectangle there for future erases. A manual erase without
   exchange uses the previous latch. A rotation display erase is deferred
   to the next V-blank in this model.
3. During display, each active line read by VDP2 is followed by one erase
   row, starting at Y1 independently of the scan line. Stop after Y3 or
   when active reads run out. Normal rectangles take at most
   `min(A, Y3 - Y1 + 1)` reads. X runs from `8 × EWLR[14:9]` up to but
   excluding `8 × EWRR[15:9]` in 16-bit words. Each word covers two
   pixels in 8-bit mode. Y uses the low nine bits, inclusive.
4. In blanking use elapsed system clocks between the two H-blank edges.
   Fill the latched rectangle left to right, then top to bottom. Charge
   eight clocks to open a row and eight per group of eight words. Check
   exhaustion **after** committing each group. With 16 clocks one group
   survives, with 17 two survive if the row is wide enough. Leave the
   suffix untouched. Even an inverted range gets a first row and group
   here. During display an inverted Y range gets none and the minimum
   horizontal group is two words (M6).

**Why the budget remains provisional.** NTSC 320 × 224 gives lines 224
and 262, so Mednafen budgets `38 × 1708 = 64,904` clocks. Sega's table
gives `39 × (1708 - 200) = 58,812` available units and compares against
eight times the inclusive rectangle area (official S pp. 49–50). These
formulas differ in both the interval and the work charged. Ymir samples
VBE at the right border but applies the change at the last line's left
border, subtracts 113 per raster and checks the budget after individual
word writes. Ymir batches display erase when blanking and sync begin,
after the bottom border. In NTSC 224-line mode V-blank-in occurs on
line 224 and display erase on line 232 (single-source Y4–Y5).
The exact dot, throughput and last completed word are unknown on hardware.

## U-4812 Draw budget and completion

Charge system clocks as follows. The fetch is **consensus** (M1, Y6).
The remaining costs are **single-source Mednafen** (M2–M4, M8).
Ymir estimates area or clipped lengths and can scale the budget (Y6).

| Work | Clocks |
|---|---:|
| Fetch any 32-byte table, including skip, END and invalid | 16 |
| Additional work for skip, END, clip or local-coordinate commands | 0 |
| Line or polyline, once per command | 1 |
| Sprite in lookup mode 1, once per command | 16 |
| Gouraud table (PMOD bit 2 set) | 4 per sprite or polygon, 2 per line segment |
| Each span or segment including pre-rejected ones | 8 plus 4 if pre-clipping enabled |
| Each attempted dot, including the extra dot | 1 raw, plus 5 for MON or calculation codes 1, 3, 5, 7 |

Apply the five-clock surcharge once even in 8-bit mode. All pattern depths
use the same dot rate. Transparent, mesh-masked, parity-rejected and
clipped attempts count. A discarded span pays setup only, subject to the
collapsed-point exception above. The terminating exit or second marker
does not incur a dot, and intervening texture reads add no separate cost.

Only the raw dot subtotal `R` gets a further allowance. Add
`floor((carry + R × rate) / 256)` clocks and retain the remainder modulo
256 across lines and commands, initially zero at reset. The rate is 48
for 16-bit buffers and 24 for 8-bit buffers (M8). This estimates overhead.
Mednafen advances in batches and can carry a deficit, so the sum predicts
work, not the exact instant a CPU poll observes it.

**Worked list** (M1–M4, M8). Draw a polygon with A=(0,0), B=(2,1),
C=(2,2), D=(0,1), visible and opaque, followed by END. In 16-bit
replace mode with pre-clipping enabled and zero carry, the two spans make
eight attempts, including two at (2,1). Total cost is
`16 + 2 × 12 + 8 + 1 + 16 = 65`, leaving carry 128. Half transparency
instead gives 48 raw clocks plus 9 overhead, or 113 total. A skipped
polygon followed by END costs 32.

**Status and overrun** (official S pp. 45, 51–56, compare M1, M6, Y4,
Y6). COPR identifies the current table in eight-byte units. An END fetch
wins over skip, sets CEF and pulses SCU sprite draw-end. COPR retains the
END address. An actual exchange saves COPR in LOPR, copies CEF to BEF
and clears CEF. With PTM=2 it starts a new list at zero. PTM=1 starts
at zero on write, even during drawing.

- Mednafen cuts an unfinished list on exchange without a completion pulse.
  Its CEF was clear, so BEF becomes zero. With no exchange, drawing can
  continue. Ymir's swap path lacks an explicit stop when PTM does not
  restart the list (single-source M6 versus Y4).
- A separate start clears CEF but preserves BEF in both models. Sega
  p. 53 also describes copying CEF on start. ENDR stops both models
  immediately without END, whereas p. 51 allows about 30 clocks.
  The exact interruption point and the END/exchange race remain unknown.
  Page 52 explicitly warns that both flags can miss a coincident END.

## References

**S** Sega, [VDP1 User's Manual, ST-013-R3-061694](https://antime.kapsi.fi/sega/files/ST-013-R3-061694.pdf),
printed pages cited above.

**M** [Mednafen 1.32.1, f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss),
relative to `src/ss/`.

- **M1** `vdp1.cpp:324–349,705–830,1196–1203`.
- **M2** `vdp1_sprite.cpp:33–36,82–135,146–329`, `vdp1_poly.cpp:32–34,73–130,142–183`, `vdp1_line.cpp:32–34,73–133`.
- **M3** `vdp1.cpp:482–702`, `vdp1_common.h:328–367`.
- **M4** `vdp1_common.h:210–318,451–566`.
- **M5** `vdp1.cpp:351–459`, `vdp1_common.h:72–205`.
- **M6** `vdp1.cpp:874–1027,1029–1114,1141–1181`.
- **M7** `vdp2.cpp:181–211,293–309,362–372,403–420,479–502,551–588`.
- **M8** `vdp1.cpp:49,298–309,850–869,883–893`, `vdp1_common.h:31,433–447,546–562`.

**Y** [Ymir, e12c8689a1fb8d85d679315abc815a6add9fd310](https://github.com/ymir-emu/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core),
relative to `libs/ymir-core/`.

- **Y1** `include/ymir/hw/vdp/vdp1_defs.hpp:59–75`,
  `src/ymir/hw/vdp/renderer/vdp_renderer_sw.cpp:1562–1771,1928–1960,2015–2020`.
- **Y2** `include/ymir/hw/vdp/renderer/common/vdp1_steppers.hpp:15–171,234–303,402–452,489–568,627–644,676–689,707–722`.
- **Y3** `src/ymir/hw/vdp/renderer/vdp_renderer_sw.cpp:1092–1135,1202–1243,1248–1418,1532–1558,1792–1797,1974–1977`.
- **Y4** `src/ymir/hw/vdp/vdp.cpp:620–655,788–815,826–868,886–911,935–981,1005–1015`,
  `include/ymir/hw/vdp/vdp1_regs.hpp:224–238,317–325`.
- **Y5** `src/ymir/hw/vdp/vdp.cpp:694–723`, `src/ymir/hw/vdp/renderer/vdp_renderer_sw.cpp:936–998`.
- **Y6** `src/ymir/hw/vdp/vdp.cpp:266–305,389–409,1017–1044,1106–1236`.
