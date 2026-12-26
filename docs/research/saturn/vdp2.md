<!-- SPDX-License-Identifier: MPL-2.0 -->
# Saturn VDP2 fetches, register timing and colour calculation (R-06)

[Plan D1 and D6](plan.md) select a line renderer and Mednafen's Saturn
module as the contract where Sega is silent. **Official** means Sega's
printed rule, **consensus** means Mednafen and Ymir agree on the stated
point, and **single-source** names the model behind a choice. **Unknown**
marks a question for hardware. The examples below are predictions for
synthetic inputs. No console measurements were made.

## U-4820 — VRAM cycle patterns

### Which schedules are legal?

**Official** (pp. 29–35, 39–42). Resolve bank ownership before counting
slots. An unsplit A or B uses its bank 0 settings throughout. An enabled
RBG0 reserves each bank with a nonzero RAMCTL rotation assignment for
one purpose for the entire cycle. RBG1 takes B1 for names and B0 for
characters. Ignore the cycle registers of reserved banks.

Read each CYCA0, CYCA1, CYCB0 or CYCB1 pair in address order, high
nibble first in each word. Normal mode uses T0–T7. High resolution and
exclusive monitor modes use only T0–T3. Commands 0–3 read pattern names
for NBG0–3 respectively, 4–7 read their character or bitmap data, C and D
read vertical cell scroll for NBG0 and NBG1, E serves the CPU and F leaves
the slot idle. Sega forbids 8–B. Fill spare slots with F.

- **Names** (p. 33, table 3.2). A cell plane can use at most one of A0/B0
  and one of A1/B1. A bitmap needs no name. Budget for the reduction
  enabled in ZMCTL, even if the current increment uses less.
- **Data** (pp. 34, 128–130, tables 3.3 and 5.2). Give each bank serving
  the data enough reads for its format. Reduction is available on NBG0/1.
  At quarter size with 16 colours or half size with 256, NBG0 displaces
  NBG2 and NBG1 displaces NBG3. These display restrictions apply even
  with a complete schedule.

| Reduction limit | Names for cells | 16 colours | 256 | 2048 or RGB555 | RGB888 |
|---|---:|---:|---:|---:|---:|
| None | 1 | 1 | 2 | 4 | 8 |
| Half | 2 | 2 | 4 | — | — |
| Quarter | 4 | 4 | — | — | — |

**Official** (pp. 33–34, table 3.4 and fig. 3.4). Each name needs its
own group of data reads of the unreduced size. The digits below are the
allowed T numbers. For example, with 256 colours at half size and names
at T1 and T3, assign two data reads within each window. Checking all four
against T1 alone misses the T3 constraint. Page 33 separately allows
unrestricted character timing for NBG0/1 with the name at T0. Ymir
exempts those planes from its shift check (Y1). The interaction of that
exception with multiple names remains **unknown**.

| Name slot | T0 | T1 | T2 | T3 | T4 | T5 | T6 | T7 |
|---|---|---|---|---|---|---|---|---|
| Normal | 0124567 | 0123567 | 012367 | 01237 | 0123 | 123 | 23 | 3 |
| High resolution or exclusive | 012 | 123 | 023 | 013 | — | — | — | — |

**Official** (p. 35). Schedule one vertical cell scroll read per enabled
plane per cycle. NBG0 uses T0–T1, NBG1 T0–T2. Put both in the same bank
with NBG0 first. Repeat a read across banks only at the same time.

### What to draw when the schedule fails

1. **Check the addressed bank separately for each fetch** (official
   p. 32 for the missed read, consensus M1, Y1–Y2 for the bank test).
   A missing name supplies zero name data in Mednafen. Decode it with the
   normal supplements, then check the resulting character address. Missing
   character or bitmap data supplies zero dots. Apply the usual transparency
   rules (pp. 48–49, 57–58). With transparency disabled, palette index zero
   can be visible. A missed name can even select a populated character.
2. **Use presence for normal-plane image data** (single-source Mednafen,
   M1). One matching active slot in an available bank grants that fetch.
   Repeating it gives no extra permission. Reserved codes grant none.
   A short count or bad phase alone does not suppress the plane. Keep
   legality diagnostics separate from rendering. Vertical cell scroll has
   its own history. Mednafen can carry a previous offset across a missing
   or late read (M2).
3. **Keep displacement open** ([U-4820](../../unknowns/U-4820-saturn-vdp2-illegal-cycle-patterns.md)).
   Mednafen inserts an eight-dot gap for selected NBG2/3 configurations
   (M1). There is no general shift rule there. Use the unshifted fetch
   rule above without configuration exceptions. Ymir counts distinct
   data timings across banks against the colour depth and denies access
   on a short count. It can advance a cell for early invalid reads or
   delay one for late reads of 1×1 characters. In high resolution it adds
   eight **bytes** to bitmap reads in a bank whose first data slot trails
   the first slot on the other chip (Y1–Y2). These are competing predictions.

For example, place an NBG2 name at T1 in A0 and its 4-bit data at T4
in B0 in normal mode. Move only the data to T5 for the control. Both
schedules fetch the same cell under the general Mednafen rule. Ymir
predicts a one-cell delay at T4 for 1×1 characters. For a count test,
use an 8-bit NBG0 with a T0 name and just one data slot. Mednafen still
fetches, while Ymir denies the data read.

### CPU requests

**Official** (pp. 16, 35–37, 49). With DISP clear, VRAM is available
throughout. During display a read waits for a grant. For an unsplit chip,
E, F and image slots for disabled screens can serve the CPU. On a split
chip put E in both banks at the same time and F in both immediately
before the run. Consecutive grants need that lead-in only once.

**Single-source Mednafen** (M3). Complete reads and writes with a finite
bank occupancy penalty, zero in internal blanking. In the ordinary NBG
case count slots for enabled planes, doubling the count in four-slot
modes. A rotation-owned bank counts as full. This approximation cannot
settle write buffering, the wait with no legal grant or the effect of
mismatched split banks. Those remain **unknown**.

## U-4821 — Register sampling

**Consensus** (M4, Y3). Sample the picture at the start of active display
on each line (dot 0). D6 can compose it at H-blank-in using that earlier
state. Preserve the order of writes to registers, VRAM and colour RAM
relative to the sample. A later write cannot repaint a completed sample.

The map covers every even byte offset from 000 to 11E hex relative to
05F8_0000h (official register list, pp. 297–314). **Immediate** affects
port or timing state on access. **Line** means the next line sample,
**field** the first active line of the next field, relative to a write
after the respective sample. The detailed classes are **single-source
Mednafen** (M4–M7) except where Sega specifies the event below.

| Offset | Registers | When the consumer sees a change |
|---|---|---|
| 000 | TVMD | Immediate mode state and DISP clear. DISP set waits for entry into the active field. |
| 002 | EXTEN | Immediate signal control and counter capture on read when EXLTEN is clear. |
| 004, 008, 00A | TVSTAT, HCNT, VCNT | Read only. Live status and the last captured counter pair. |
| 006, 00E | VRSIZE, RAMCTL | Immediate register state and RAM mode for memory accesses. Rendering uses the next line sample. Mednafen does not model larger VRAM. |
| 00C, 0FE | Reserved | No defined latch. |
| 010–01E | CYCA0L through CYCB1U | Line for image fetches. CPU penalty refreshes at the line counter step. |
| 020–02E | BGON, MZCTL, SFSEL, SFCODE, CHCTL, BMPN | Line. BGON also affects the CPU penalty. |
| 030–06E | PNCN, PNCR, PLSZ, MPOF and all map registers | Line. |
| 070–08E | NBG0/1 scroll and zoom, integer and fraction | Line. Vertical increments advance an accumulator. |
| 090–096 | SCXN2, SCYN2, SCXN3, SCYN3 | Line. Writing either Y register reloads that plane's row counter. |
| 098–09E | ZMCTL, SCRCTL, VCSTA | Line, including the vertical cell scroll address. |
| 0A0–0A6 | LSTA0/1 | Field for both words of each line scroll base. |
| 0A8–0AE | LCTA, BKTA | Field for addresses, line for the per-line advance bits. |
| 0B0–0B4 | RPMD, RPRCTL, KTCTL | Line. RPRCTL requests a reload on the next parameter read. |
| 0B6 | KTAOF | Field or explicit KAst reload for the selected parameter set (consensus M7, Y5). |
| 0B8–0BE | OVPNRA/B, RPTA | Line, including the rotation table address. |
| 0C0–0CE | WPSX/Y, WPEX/Y for both windows | Line for X. Y compares at the line counter step in H-sync. |
| 0D0–0D6 | WCTLA–D | Line. |
| 0D8–0DE | LWTA0/1 | Field for addresses, line for window enables. |
| 0E0–0EE | SPCTL, SDCTL, CRAOF, LNCLEN, SFPRMD, CCCTL, SFCCMD | Line. |
| 0F0–0FC | PRISA–D, PRINA/B, PRIR | Line. |
| 100–10E | CCRSA–D, CCRNA/B, CCRR, CCRLB | Line. |
| 110–11E | CLOFEN, CLOFSL, COA and COB components | Line. |

- **Official** (pp. 16–19, 22–24). Set DISP in V-blank. EXLTEN selects
  capture by external signal or EXTEN read. Reading TVSTAT clears EXLTFG
  and EXSYFG. LSMD 1 and VRESO 3 are forbidden, and 256 lines require
  PAL in TV modes. **Single-source Mednafen** (M5) uses interlaced field
  timing without double-density counting for LSMD 1. NTSC VRESO 2/3
  give 224/240 lines, PAL 3 gives 256. Ymir samples DISP and border mode
  at the top border and also honours an immediate clear (Y3).
- **Official** (pp. 125, 128). Sega allows scroll and increment changes
  in horizontal retrace. **Single-source Mednafen** (M6). Without mosaic
  or line scroll, writing SCYN2 = 10 after line 40 gives row 10 on line
  41 and row 11 on line 42 in non-interlace. Changing a field-latched
  base leaves its running pointer alone. Changing data ahead of that
  pointer can affect the current field.
- **Official** (pp. 152, 157–158, 170). Xst, Yst and KAst initialise on the
  first line. RPRCTL selects which to reload on the next parameter read
  and those request bits clear on that read. KTAOF supplies the high
  address bits when KAst is read. **Consensus** (M7, Y5). A mid-field
  KTAOF write alone leaves the coefficient address advancing by its line
  increment. Set RPRCTL bit 2 for A or bit 10 for B to apply the new
  offset on the next parameter read.
- **Single-source Mednafen** (M7). A vertical window starts on a match
  with the new line number and ends after a match with the previous one.
  Changing Y after that compare can miss the edge even before dot 0.

**Unknown** ([U-4821](../../unknowns/U-4821-saturn-vdp2-register-latching.md)).
The exact hardware sampling dots, effects within a line and illegal TV
modes need console traces. Mednafen itself flags the field initialisation
time as uncertain (M6).

## Colour calculation corner cases

### Choose the operands

**Official** (pp. 190, 224–226, 230–231, 240–242). Remove transparent
and priority-zero dots, resolve priority and use the back screen as the
fallback. If LNCLEN selects the winner, insert line colour in second
place, pushing the old second and third down one place. The calculation
window suppresses the effect in its active area. The **top** screen must
enable calculation even when the second screen supplies the ratio.

- **Scroll** (official pp. 220–222, 245–247). SFCCMD 0 uses the screen
  enable alone. Mode 1 also requires the name's special bit (BMPN for
  bitmaps). Mode 2 further requires a palette colour code match. Bits
  3–1 of the dot code index the SFCODE byte selected by SFSEL. Sega
  marks direct RGB invalid in mode 2. Mode 3 tests the fetched palette
  colour's MSB, with direct RGB passing unconditionally. These extra
  tests apply only to the top image.
- **Sprite** (official p. 207). SPCTL conditions 0, 1 and 2 compare the
  resolved priority with SPCCN using ≤, = and ≥ respectively. Condition
  3 tests the colour MSB and passes direct RGB. The sprite enable still
  applies (M8).
- **High resolution and exclusive monitor** (official p. 236, table
  12.1). CRAM mode 0 permits either second format. Modes 1 and 2 require
  RGB in second place. For a forbidden palette second, Mednafen substitutes
  the top colour for the second operand (single-source M9). That leaves a
  ratio result unchanged but can double the top in additive mode.

### Form the second colour

Ordinarily use the second dot as is. **Extended calculation** is available
only in normal display. Apply the following rules in order to the stack
after line insertion (official pp. 236–238, table 12.2, pp. 241–242).
Here B, C and D are the second, third and fourth colours.

| Condition | Effective second component |
|---|---|
| B's screen calculation disabled, or CRAM 1/2 with palette C | B |
| No line insertion | (B + C) / 2 |
| Line inserted and C's screen calculation disabled | (B + C) / 2 |
| Line inserted, C enabled, CRAM 0 | (2B + C) / 4 |
| Line inserted, C enabled, CRAM 1/2, palette D | (B + C) / 2 |
| Line inserted, C enabled, CRAM 1/2, RGB D | (2B + C + D) / 4 |

For the CRAM 0 case with both enables, B = C = D = 200 gives 150.
The fourth colour contributes nothing and the denominator stays four.
Mednafen halves C before averaging with B. Ymir can first average C
with D and then average with B, giving 200 here (M9, Y4).

**Gradation** (official pp. 238–241) takes precedence over extended
calculation and excludes line insertion. Use normal display and CRAM 0.
When the selected screen is first or second, replace the second colour
with a weighted sample of that screen, one quarter each from the previous
two horizontal dots and half from the current dot. Else retain the normal
second. Sega warns against transparent boundaries. Mednafen repeats
the first sample at the left edge and truncates each pairwise average
(single-source M9).

### Combine, offset and shadow

**Official** (pp. 234–235, 241–244). In ratio mode CCRTMD selects the
top or second register, including the line or back ratio if appropriate.
For its five-bit value r, the weights in thirty-seconds are 31 − r for
the top and r + 1 for the effective second. Truncate once after summing
the products (consensus M9, Y4). Additive mode ignores r and clamps
each sum to 255. Apply the winning screen's signed nine-bit offset A or
B and clamp each channel to 0–255. Then halve a shadowed result
(official pp. 250–254, 256, 258–260 and M9). Ymir reverses the last
two operations (Y4).

| One channel, no other effects | Predicted result |
|---|---|
| Top 255, second 0, r = 0, 15, 31 | 247, 127, 0 |
| Top 200, second 100, additive, offset −20 | 235 |
| Component 100, offset +20, shadow enabled and applied | 60 by Sega and Mednafen, 70 by Ymir |

## Current coverage and sources

At TopEmu `dd5bbe395`, the bank gates and diagnostics are separate.
The checker uses the first name's window. The latch classifier groups
whole words and labels KTAOF as line state. Drawing still reads live
registers. The mixer selects the front dot. The sampling and colour rules
above specify work for the renderer beyond that coverage.

- TopEmu, relative to `crates/top-vdp2/src/` — `access.rs:37–200`,
  `plane.rs:328–410,426–447`, `latch.rs:18–42,61–98`,
  `lib.rs:889–900`, `raster.rs:136–170`, `mix.rs:79–126`.
- Sega, [VDP2 User's Manual, ST-058-R2-060194](https://antime.kapsi.fi/sega/files/ST-058-R2-060194.pdf).
  Page citations above use printed numbers. In this PDF add 18 for the
  viewer page.

[Mednafen 1.32.1](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss),
relative to `src/ss/`

- M1 — `vdp2_render.cpp:72,272–310,341–444,1707–1738`.
- M2 — `vdp2_render.cpp:1383–1462`.
- M3 — `vdp2.cpp:234–290,467,757–772`.
- M4 — `vdp2.cpp:479–514,551–564`, `vdp2_render.cpp:542–938,3261–3278,3462–3474,3508–3521`.
- M5 — `vdp2.cpp:196–211,323–339,403–438,623–675,712–745`.
- M6 — `vdp2_render.cpp:718–773,817–827,2724–2771,2791–2842,2851–2886,3160–3161`.
- M7 — `vdp2.cpp:119–177,443–467,500–515,561–564,678–700`.
- M8 — `vdp2_render.cpp:1270–1325,1466–1485,1504–1554,2116–2136,2171–2183,2319–2348,3066–3094`.
- M9 — `vdp2_render.cpp:923–934,2368–2408,2416–2606,3121–3147`.

[Ymir](https://github.com/StrikerX3/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core),
relative to `libs/ymir-core/`

- Y1 — `include/ymir/hw/vdp/vdp_state.hpp:287–368,495–548,552–643,645–744`.
- Y2 — `src/ymir/hw/vdp/renderer/vdp_renderer_sw.cpp:5098–5139,5152–5174,5288–5305`.
- Y3 — `include/ymir/hw/vdp/vdp2_regs.hpp:380–401`, `src/ymir/hw/vdp/vdp.cpp:777–794,920–927`.
- Y4 — `include/ymir/hw/vdp/vdp2_regs.hpp:3044–3045,3098–3133`,
  `src/ymir/hw/vdp/renderer/vdp_renderer_sw.cpp:3668–3715,3810–3823,4137–4239`.
- Y5 — `include/ymir/hw/vdp/vdp2_regs.hpp:2060–2068,2137–2140`,
  `src/ymir/hw/vdp/renderer/vdp_renderer_sw.cpp:2132–2171,2509–2513`.
