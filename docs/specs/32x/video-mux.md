<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — 32X VDP and Mega Drive video mux

- System / chip — cartridge 32X, Mega Drive (MD) VDP, MARS VDP and analogue video switch
- Status — draft

## Behaviour

### Which source is visible?

For each point in the active picture, the MD first resolves its scroll planes, window
and sprites. The adapter receives that one picture and the MD transparency signal
(YS). The 32X supplies its current bitmap mode, screen priority (PRI) and the
through bit of the **decoded** colour. The following table expresses Sega's
layer diagram as a source selection. A dash means either bit value. [C1–C3]

| 32X bitmap | MD signals transparent | PRI | Through | Selected source |
|---|---|---|---|---|
| Blank | Either | — | — | MD, including its background colour |
| Active | Yes | — | — | 32X |
| Active | No | 0 | 0 | MD |
| Active | No | 0 | 1 | 32X |
| Active | No | 1 | 0 | 32X |
| Active | No | 1 | 1 | MD |

Through reverses the foreground ordering. A through pixel can therefore win or
lose. MD pattern colour zero exposes the next MD layer before the MD makes its
external transparency decision. An opaque MD tile can use a nonzero index whose
CRAM value is black. On the 32X, direct words `$0000` and `$8000` are both
black, with opposite through bits. Palette index zero reads entry zero, including
its through bit. In all three cases the table still selects a source. [C1–C4]

**Backdrop and YS.** When every MD layer has a hole, MD register 7 chooses the
background palette and colour. R4 Fig. 3.9 describes external transparency as
MD colour code zero. Its diagram leaves the register-7 value implicit. A console report
finds that a low-priority 32X pixel shows through a backdrop with register 7
equal to `$00/$10/$20/$30`, while a nonzero low nibble leaves the MD backdrop
visible, and that MD display enable does not change this. Thus “MD drew its
backdrop” alone is insufficient input to the table.

**Provisional producer rule for 4g (`single-source`, C13).** The MD source
sets its transparency flag when the 4-bit colour index of its resolved pixel
is zero, whatever the palette bits. Only the backdrop can reach the output
with index zero, so in practice the flag follows register 7 bits 3:0. Tag the
tests that depend on this rule `single-source`. Borders, display-enable edges
and shadow/highlight operator pixels stay open in U-0333 until a named-board
capture qualifies them. [C1, C3, C13; U-0333 below]

### Where the colour paths meet

MD Mode V CRAM has three bits per channel. The MD selects a colour and its
shadow/normal/highlight gain before sending RGB to the adapter through the
A/V link. The 32X VDP produces its own RGB from five bits per channel.
The service schematic shows separate RGB inputs to IC12, with the switch
upstream of the encoder matrix. YS into the 32X VDP and the resulting OYS
select output are distinct signals. At that switch, both inputs are already
analogue RGB. There is no digital 9-to-15-bit palette conversion or alpha
blend to specify. [C2–C4]

For the emulator, retain both native rasters. Apply the source decision on
their common time axis and let the display profile project the winning native
code to a host colour. Native selection tests can run even when both host
colours are identical. Frontend Q46 and U-0106 leave the MD normal levels and
gains without a cited table. The relative analogue levels at the two IC12
inputs have a separate measurement below. [ADR-0005 §3](../../adr/0005-presentation-enhancement-integrity.md),
Q46, [U-0106](../../unknowns/U-0106-md-vdp-shadow-highlight-gain.md)

**4g recording contract (project format).** Bit 18 of `PixelCode` is the
existing source-blank flag. On the 32X it is set for bitmap blank. Within the
common active aperture, record these source-specific flags in bits 19–23.
Keep the MD CRAM word and gain and the 32X low 15 colour bits in their native
fields. A black colour has its blank flag clear when driven. [C1–C4]

| Source | Bit 19 | Bit 20 | Bits 21–23 |
|---|---|---|---|
| MD | MD transparency: 1 when the MD signals transparent (YS), so an active 32X pixel wins regardless of PRI and through | 0 | 0 |
| 32X | Through bit from direct data or the CRAM word (0 when blank) | Line-latched PRI | 0 |

Emit both unoccluded rasters on their respective dot grids and maximal
`SelRun` intervals identifying the passing source. Split an interval when the
winner changes, even when both sources drive black. Preserve register and
readback time separately from the line on which a new setting becomes visible.
The flag assignments are a recording convention. Hardware evidence covers
their meaning and the supported aperture; U-0051 and U-0333 cover its edges.

**Native source capture (4g-2a).** The serial core's
`run_serial_with_sources` accepts separate MD and MARS frame sinks. Both use
absolute MD reference ticks and the same exclusive run cut. The MARS sink
receives 320 active dots per complete progressive active row, including blank
bitmap rows. Each code has source ID 3 in bits 24–27. Runs can split inside a
row or a dot period at a debugger cut. Concatenating the timestamped dots
across calls reproduces an uninterrupted capture. The first omitted active
span is reported as U-0051 for unsupported raster phase or U-0055 for a
fetch crossing the page end. Capture buffers are disposable and outside
canonical state. Runs without video delivery allocate no MARS output or decoded rows.

**Field delivery and host layer tap (4g-2b).** Call
`top_session::run_s32x_field` with the serial board, a composite frame sink
and an optional `&mut S32xLayers`. The frame sink receives the mux winner on
each MD dot. On the supported H40 grid the two inputs share the active dot
edge. A missing MARS span passes the MD and marks the recorded field
incomplete. The composite preserves the winning native code, including its
source ID, gain or PRI/through flags and driven black.

After a run reaches the predicted field end, `LayerTap::field()` borrows
both unoccluded inputs from the supplied tap. Filter `Field.lines` by source
ID (0 for MD, 3 for MARS). Each line points into `Field.spans`. For each
span, read `count` consecutive codes starting at `first`. Its first dot is
at `line.origin.edge + span.start` on the MD reference clock, followed by
dots spaced by `span.period`. MD includes its full raster. MARS covers its
active aperture, including bitmap-blank rows. Bit 19 distinguishes a through
black MARS pixel from an ordinary black MARS pixel in the unoccluded layer.

`Field.select` records contiguous intervals with the same winning source.
`start` and `len` are MD reference ticks from the MD line origin, with an
exclusive end. Source and composite share the same field index and cuts.
The supplied tap returns `None` if execution stops short of the target.
Passing `None` as the layer request bypasses source copies and select-run
collection. The core still produces the native inputs needed by the mux.
The tap stores only the two layers and the selection intervals. To present
the composite, keep the frame-sink output or reconstruct it by reading the
selected layer at each dot.

### Decode the display page

The first 256 words of the selected 65,536-word page are a line table. For each
active line, its entry is a **word offset** within that page. Start there, even
if the previous line used the same pointer or a different mode. Decode 320
pixels. Shared pointers allow direct-colour images to cover 224 or 240 lines
although only 204 distinct full-width rows fit after the table. [C4, C5]

| M1:M0 | Source of colour and through |
|---|---|
| 00 | Blank. Pass MD video. |
| 01 | Packed. Each word supplies two palette indices, high byte first. Each indexes one of 256 common CRAM words. |
| 10 | Direct. Each framebuffer word supplies through at bit 15, blue at 14:10, green at 9:5 and red at 4:0. Bypass CRAM. |
| 11 | Run length. The high byte encodes the number of pixels minus one, the low byte the palette index. Repeat that entry's colour **and through** for 1–256 pixels. Clip at 320 and start the next line from its own pointer. |

In packed mode, SFT=1 moves the picture left one dot, starting at the first
word's low byte. Sega warns that SFT becomes ineffective when the line
pointer's low byte is `$FF`. R4 describes a one-dot left shift in the register
definition and illustrates horizontal scrolling in packed mode. [C5, C6, C9]

**Provisional direct and RLE rule (`single-source`, C13).** Let P be the
line table's word offset for this line. Set the skip to one if the latched
SFT bit is set and the low byte of P differs from `$FF`, otherwise zero.
For visible dots x = 0 through 319, emit decoded pixel x + skip, including
its through bit. In direct mode read the word at P + x + skip. In RLE mode
start at P and consume the skip from the first expanded run. A first run of
length one is exhausted by the skip, while a longer first run still emits
length minus one dots before the second run begins. Clip after emitting 320
dots, then restart from the next line's entry. With a skip, the final dot
therefore uses source pixel 320 (zero-based). This rule assumes the source
data fits on the page. U-0335 tracks confirmation at both edges and at
pointers ending in `$FF`. [C4–C6, C9, C13]

Use a normal word write to put `$0000` into a test page. Zero-byte framebuffer
writes preserve the addressed lane, and a word write through the overwrite
window preserves each zero lane. These are storage rules; the mux receives
the resulting word. Palette access is word-wide. In packed/RLE modes observe
PEN in H/V blank and finish before the final 1 µs before it drops. Direct
and blank modes also permit palette access during display. [C7]

### Page switching and raster changes

FM (MD `$A15100` or SH `$20004000`, bit 15) grants CPU access to the VDP,
palette and draw page. Zero grants the MD, one grants the SH side. Complete
outstanding SH framebuffer writes before returning FM to the MD. FS (MD
`$A1518A` or SH `$2000410A`, bit 0) designates the **display** page. With
FS=0 at reset, the VDP displays page 0 and the owner draws page 1. A write of
1 requests page 1. During active bitmap display the old page remains visible
and readable as FS until the switch at the next VBlank. Both page roles swap
together, and the palette stays common. A switch is permitted during VBlank
or in bitmap blank mode. The precise commit edge in those intervals and a
swap overlapping a queued access remain open. [C7, C8; U-0055 below]

Bitmap mode and PRI share MD `$A15180` / SH `$20004100` (bits 1:0 and 7).
SFT is bit 0 of the next word. Mode and shift can change between successive
lines. Figure 3.17 places the nominal register latch 668 MD master clocks
after HBlank begins. A write completed early in interval C supplies line n;
one completed in D supplies n+1. Sega warns against a write coinciding with
the latch. Decode a direct line, then a run-length line, then a blank line
from the settings for **each** line. A blank band leaves the MD visible for
that band. Do not assign an observed line slip to the latch from the IRQ
handler's entry time alone. [C9, C13; U-0270 below]

| Documented progressive pairing | 32X active lines | VBlank in lines | MD setting for active 32X |
|---|---:|---:|---|
| NTSC | 224 | 38 | H40 / 28 cells vertically |
| PAL, 240 bit clear | 224 | 89 | H40 / 28 cells vertically |
| PAL, 240 bit set | 240 | 73 | H40 / 30 cells vertically |

Region readback is bit 15 of the bitmap register (1 NTSC, 0 PAL).
Program the PAL height (bit 6) in VBlank. Sega warns of errors for 240 on
NTSC. In the matched H40 diagram the active 320 dots span 2560 master
clocks, blank spans 860, XHDISP follows HBLANK by 24, and VBLANK changes
224 clocks after HBLANK on the transition line. Table 3.1 permits MD H32
with the 32X in bitmap blank. Active H32 overlays, interlace, unmatched
heights and mid-field MD width changes have no documented crop, scaling,
phase or lock-recovery rule in these figures. [C9, C10; U-0051 below]

### H/V observations on the SH side

- Frame control bits 15 and 14 report VBLK and HBLK (one during the respective
  blank). The documented SH register map supplies these flags and H Count.
  It has no readable vertical line number or MD-style horizontal dot counter.
  The MD's `$C00008` HV port is a separate observation on the 68000 side. [C8, C11]
- Shared `$20004004[7:0]` programs the H interrupt interval in eligible
  lines minus one. Zero requests each eligible HBlank. R4 uses the falling
  HBlank edge to load the interval. Starting from zero, write 1 during HBlank
  and the next request is the second following HBlank. Write it before HBlank
  instead, and the old interval can still request at that next HBlank. [C11]
- HEN (`$20004000[7]`, shared) permits H interrupts during VBlank when set.
  H and V enables (bits 2 and 3) are independent per SH-2, reset clear, and
  a set bit enables the source. H signals level 10, V level 12 at VBlank. Each CPU
  clears its own H or V with a word write to `$20004018` or `$20004016`,
  respectively. A request already asserted before masking survives until
  cleared per R4. Arrival while masked, last-line eligibility and the effect
  of mid-count writes are separate questions. The CPU's SR interrupt mask
  governs acceptance after the board presents its level. [C11; U-0202 below]

## Claims, citations and confidence

R4 references use **PDF leaf numbers** (including the cover) and register or
figure names. For example, Fig. 3.9 is PDF 48, printed 46 in the Rex Sabio
scan. SM and HW Info references use printed pages.

| # | Claim and source | Confidence |
|---|---|---|
| C1 | Two-stage priority, colour-code-zero transparency, bitmap blank and both PRI/through polarities. Sega [MAR-32-R4](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf), Figs. 3.3 and 3.9, PDF 39 and 48. Black and entry-zero cases follow by varying the independent colour and through fields in Figs. 3.6 and 3.10–13. | `official` (truth table derived from diagrams) |
| C2 | Separate MD RGB and 32X RGB inputs, MD timing/transparency input and output select before encoding. Sega [32X Service Manual 012](https://gendev.spritesmind.net/files/md/tech/Sega%2032X%201%20of%202%20A4.pdf), §6, IC6 pin list p. 27 (HSYNC, VSYNC, YS in, OYS out), IC12 p. 31 (three switched pairs into the matrix). | `official` |
| C3 | MD CRAM, register 7 and plane transparency. Sega Genesis Software Manual reference 106, VDP sections “CRAM”, “Background Color” and “Priority”. The MD gain operator is characterized separately in the [MD VDP spec](../md/vdp.md#claims-citations-and-confidence), claims 18–19. | `official` (Sega fields), `hw-measured` (MD operator choice as scoped in claim 19) |
| C4 | CRAM and direct BGR555 words, packed byte order, page organization and supported sizes. R4, Figs. 3.4–3.6, Table 3.2 and Figs. 3.8, 3.10–11 (PDF 41–44, 46–50). | `official` |
| C5 | Packed one-dot shift and RLE count/index order, count bias and clipping. R4, Figs. 3.12–13, PDF 51–52. Fig. 3.13 labels the high byte “length-1” and illustrates 79 encoding 80 pixels. | `official` |
| C6 | Low byte of the line-table address equal to FF disables shift. Sega Technical Bulletin #14, 1994-09-23, also Technical Information MAR-41-R8 item 14. | `official` |
| C7 | FM permissions, buffered-write drain, zero-write handling and palette windows. R4 PDF 16, 18, 21, 28, 37, 41–45 and SH-2 precautions item 5 (PDF 85). Sega Hardware Manual Supplement 1, §3. | `official` |
| C8 | FS request and active-page readback, VBLK/HBLK and blank-mode exception. R4, Frame Buffer Control Register and Switching Frame Buffers, PDF 37, 42–43. | `official` |
| C9 | Bitmap/SFT settings and documented line latch. R4, Bitmap Mode and Screen Shift Control registers, PDF 36, 38, VDP Register PDF 41, Fig. 3.17 PDF 56. Exact capture on silicon is U-0270. | `official` (nominal) |
| C10 | Region, width/height pairings, progressive output and H/V intervals. R4, Tables 3.1–2 and Figs. 3.15–17, PDF 40, 46, 55–56. | `official` |
| C11 | Raster status, SH register inventory, interval examples, masks, clear ports and IRL levels. R4, SH register list and interrupt precautions, PDF 28–32, 37, 71. Sega Genesis Software Manual reference 106, HV counter. Hitachi SH7604 Hardware Manual §5.2.3 and Table 5.3 (CPU acceptance). | `official` |
| C12 | Target-dependent displacement, edge instability and encoder/filter revision. Sega 32X Hardware Information MAR-25-R5/R6, printed p. 3 items 4–5, and Technical Information MAR-41-R8 item 21. | `official` for the revision descriptions |
| C13 | Developer console observations of [register 7](https://github.com/jsgroth/jgenesis/issues/688#issuecomment-4920813228), [mixed direct/RLE](https://github.com/jsgroth/jgenesis/issues/686), [blank bands](https://github.com/jsgroth/jgenesis/issues/692), [SFT in three modes](https://github.com/jsgroth/jgenesis/issues/693#issuecomment-5120395915) and [edge fringes](https://github.com/jsgroth/jgenesis/issues/584). The reports identify the stimuli but lack the board and calibrated pin captures needed for the detailed rules below. | `single-source` leads |

## Divergences

- Sega's Fig. 3.9 uses the MD colour code. The earlier composition text treated
  every backdrop as transparent. The register-7 report distinguishes them even
  with MD display disabled. U-0333 tracks when the MD actually asserts YS. [C1, C13]
- Fig. 3.17 calls the latch both 76 dots and 668 master clocks. HBlank has a
  different dot schedule from active picture. A fixed eight-clock conversion
  gives 608 and cannot resolve the capture edge. [C9, C10]
- HW Info item 4 gives a relative displacement of ⅔ dot left on target 1.0,
  ½ dot left or right on target 2.0, and a production range from ½ dot left
  to ½ dot right, "undefined by MD version". Item 5 says target 1.0
  brightness differs slightly from the MD while target 2.0 brightness is
  identical, and that 1.x contours can be unstable with colour variation at
  draw-data borders. TI item 21 says target 3.0, WS and production units use
  a different encoder and filter from target 2.0x, with somewhat more vivid
  colour and less blur. These observations lack a board-specific switching
  delay, H32 coordinate transform or DAC transfer curve. [C12, C13]
- R4 warns about a 320-pixel fetch extending past page end. It gives no
  beat-by-beat address trace there. Keep that boundary separate from RLE
  clipping within an ordinary line. [R4 PDF 47, Display precautions, `official`]

## Open questions

| Unknown | Evidence still needed |
|---|---|
| [U-0333](../../unknowns/U-0333-x32-md-transparency-signal.md) | MD transparency at register-7 backgrounds, border, gain operators and display transitions. |
| [U-0334](../../unknowns/U-0334-x32-mux-colour-levels.md) and [U-0106](../../unknowns/U-0106-md-vdp-shadow-highlight-gain.md) | Relative 32X/MD analogue transfer on identified boards and the MD DAC levels. |
| [U-0051](../../unknowns/U-0051-x32-pixel-switch-delay-h32-mixing.md) | Source phase and delay, H32/H40 transitions, height mismatches, interlace and borders. |
| [U-0335](../../unknowns/U-0335-x32-direct-rle-screen-shift.md) | Direct/RLE one-dot skip, first-run consumption, last visible pixel and the pointer-low-byte exception on named hardware. |
| [U-0270](../../unknowns/U-0270-x32-vdp-register-latch-point.md) | Mode, PRI and SFT sampling near the nominal latch and writes coincident with it. |
| [U-0055](../../unknowns/U-0055-x32-vdp-internals-framebuffer-timing.md) and [U-0050](../../unknowns/U-0050-x32-framebuffer-access-fen-pen.md) | Page end, in-blank FS commit, outstanding writes and access boundaries. |
| [U-0202](../../unknowns/U-0202-x32-irq-latch-hint-counter.md) | H Count reload, mask/expiry races and raster IRQ ordering. |

## Test expectations

| Fixture | Expected observation and confidence |
|---|---|
| MD nonzero tile index, a transparent hole over another tile, and a hole down to register 7. Use the same black CRAM word in each. Cross all four PRI/through pairs and bitmap blank. | Compare **source IDs** to the selection table for each sampled YS state (C1, `official`). Sweep register 7 separately as a U-0333 measurement. |
| Direct words `$0000/$8000`, packed word `$0001` with CRAM[0]/[1] set to those words, and RLE words `$0000/$FF01`. | Direct and packed yield two black pixels with opposite through values. RLE yields one pixel of index 0 then 256 of index 1. Add a run crossing dot 319 and check the next line starts from its own pointer. Compare unoccluded codes and select runs (C1, C4, C5, `official`). |
| Alternate direct, RLE, packed and blank in bands. Complete writes well before and well after the Fig. 3.17 latch. Use repeated pointers on adjacent lines and distinguishable data under each decoder. | Only the intended lines change mode. SFT shifts packed data except at a pointer ending in FF (C5, C6, C9, `official`). Sweep the disputed latch window (U-0270). |
| Toggle SFT on a direct row and on RLE rows starting with one or four red pixels followed by blue. Mark source pixel 320 green. | At an ordinary pointer, SFT=1 starts direct output at the second word. The shifted RLE rows start with blue or three reds, respectively. All three rows end in green. At a pointer ending in FF, both SFT settings give the unshifted row (C13, `single-source`; U-0335). |
| Put distinct sentinels in the two pages. Write FS during active display, poll FS into VBlank, then write the new draw page. Repeat while bitmap blank, and change FM independently after draining writes. | Active FS and displayed sentinel agree; the old display page becomes drawable. Changing FM alone leaves the displayed sentinel unchanged (C7, C8, `official`). Record the precise swap edge as a measurement. |
| Count H/V requests on both SH CPUs with opposite enables, H Count 0/1 and both HEN states. Repeat for each documented region/height. | Compare H cadence to the two R4 examples and check V level/clear locally (C11, `official`). Capture H/V status separately from ISR entry. For H32, interlace and mid-field MD width changes, record output and phase under U-0051. |
