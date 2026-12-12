<!-- SPDX-License-Identifier: MPL-2.0 -->
# Neo Geo line sprite controller and CD video

Draft behaviour specification for M-NGCD, S-NG-LSPC. Research only under the
[clean-room policy](../../process/CLEAN-ROOM.md). The **demo contract** chooses
observable behaviour for the first implementation. Confidence labels qualify
the evidence, including cases where the demo follows an emulator's timing.
S-NGCD-SYS owns board decode, clock selection, upload DMA, and IRQ routing.
The video interfaces are timestamped register and palette strobes, sprite and
fix RAM transactions, CD graphics ownership and display latches, the L0
lookup, raster output, and separate VBlank and timer events.

## 0. Scope and provenance

LSPC2-A2 generates tile addresses. NEO-B1 sequences the line buffers and
palette bus, and the serializer in NEO-ZMC2 supplies sprite pixels on cartridge
hardware. On CD the corresponding functions are integrated differently.
NEO-GRC combines LSPC2-A2, NEO-B1 and fast VRAM functions. NEO-OFC interfaces
with sprite DRAM on CD boards. CDZ's NEO-GRZ integrates the serializer, buffers,
fast VRAM, palette RAM and L0 lookup. Use functional interfaces across these
assemblies. [Pipeline], [GRC], [OFC], [GRZ], [ZMC2] (single-source (NeoGeo
Development Wiki) for chip assignments).

| Source | Revision inspected |
|---|---|
| Geolith, contract on divergence | [b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43][Geolith] |
| neocd_libretro | [b1e04c738cb48a1dae0574b8877f6a116d270ca1][NeoCD] |
| MAME | [7713cf7196a5f412c206117ce2c0d01320e5379f][MAME] |
| FBNeo | [c6e0c6995e71524e90757740645c857257cefd44][FBNeo] |

Citations use the first eight hex digits of these commits. This is static
source analysis. The Geolith path assumes 96 sprites per line, stock CPU
speed, BIOS busy-wait patches off, loading fast-forward off, and CD DMA
Length Limit off. Fast-forward can skip the render pipeline. The DMA option
can alter a firmware transfer length and its bookkeeping. Both Geolith palette
conversion options take the digital word and index data in this spec.
`ref: Geolith@b165a0df:libretro/libretro_core_options.h:259-275,291-381`,
`ref: Geolith@b165a0df:libretro/libretro.c:1148-1186`,
`ref: Geolith@b165a0df:src/geo_cd.c:740-785,1912-1945,1974-1978`.
SNK's manual covers the shared cartridge-era interfaces. The owner projects
provide independently authored format and driver examples with emulator
verification. The sources below supply the contract without a corpus fetch.

## 1. VRAM and CPU access

VRAM is word addressed. The lower zone has 32,768 words and the upper zone
has 2,048 words, for 68 KiB. [SNK] Hardware pp. 1, 6 (official), [VRAM],
`ref: Geolith@b165a0df:src/geo_lspc.c:359-381` (single-source (Geolith) for
the full storage map).

| Inclusive word addresses | Function |
|---|---|
| $0000–$6FFF | SCB1, 64 words per possible sprite index. The evaluator visits a subset in §2. |
| $7000–$74FF | Fix tilemap, 40 columns × 32 words. |
| $7500–$7FFF | Lower-zone extension. Ordinary writable storage on CD. |
| $8000–$81FF | SCB2, shrink controls. |
| $8200–$83FF | SCB3, Y, chain and height. |
| $8400–$85FF | SCB4, X. |
| $8600–$867F / $8680–$86FF | Even/odd sprite-list areas in the documented layout. Each reserves 128 words for up to 96 candidates. Geolith leaves these areas CPU-writable and ignores them during evaluation (§2.4). |
| $8700–$87FF | Remaining writable upper VRAM. |

Map evidence includes [SNK] Hardware pp. 15–18 (official for the fix and
ordinary sprite entries), [Rendering], “Active lists” (single-source
(NeoGeo Development Wiki)), and
`ref: Geolith@b165a0df:src/geo_lspc.c:441-470,779-963`
(single-source (Geolith) for its evaluation and access).

| 68000 word port | Read in demo | Write |
|---|---|---|
| $3C0000 | Current VRAM word | Set the 16-bit VRAM word address and its zone bit A15. |
| $3C0002 | Current VRAM word | Store at the current address, then add the modulo within the zone. |
| $3C0004 | Modulo latch | Replace the 16-bit modulo latch. |
| $3C0006 | Raster and animation status (§5) | Animation and timer mode (§2.5, §5.2). |
| $3C0008 | Alias of $3C0000 read | Timer reload high word. |
| $3C000A | Alias of $3C0002 read | Timer reload low word and optional load. |
| $3C000C | Alias of $3C0004 read | IRQ acknowledge. |
| $3C000E | Alias of $3C0006 read | PAL timer stop switch on LSPC2. Demo NTSC write has no effect. |

Reads leave the address and modulo intact. The sum after a data write wraps
modulo $8000 and retains the original A15. A modulo of $FFFF steps backwards
one word. A write to the address port explicitly changes zones. The demo drops
writes at $8800–$FFFF but still applies the modulo, and returns $FFFF for
word data reads in that range as an open-bus stand-in. Geolith's direct read
there indexes past allocated VRAM, so it supplies no stable read value.
MAME mirrors the upper zone every $0800 words and prefetches on address loads
and data writes. NeoCD prefetches too, and its dropped-write behaviour was
taken from Geolith. [SNK] Hardware pp. 6–8 (official for word access and the
bank-crossing rule), [Registers],
`ref: Geolith@b165a0df:src/geo_lspc.c:441-470`,
`ref: Geolith@b165a0df:src/geo_lspc.h:60-63`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:76-108`,
`ref: neocd_libretro@b1e04c73:src/memory_video.cpp:13-59`
(single-source per model), [U-0731].

The first four port functions follow [SNK] Hardware pp. 6–8 (official).
For upper read aliases use
`ref: Geolith@b165a0df:src/geo_cd.c:1549-1557,1690-1721`
(single-source (Geolith)) and [Registers]. The demo accepts an even-byte
write by duplicating the byte in both halves and drops odd-byte writes
(consensus). A CD byte read returns $FF on either lane (single-source
(Geolith)). NeoCD and MAME return the high half on the even lane with the
odd lane unmapped. FBNeo also reads the even byte and decodes the upper
word aliases. NeoCD leaves the upper word-read aliases unmapped.
SNK documents word transfers. For CD address mirrors outside the eight named
word ports use the board decoder from S-NGCD-SYS.
`ref: Geolith@b165a0df:src/geo_cd.c:1492-1518,1641-1647`,
`ref: neocd_libretro@b1e04c73:src/memory_video.cpp:13-35,123-138`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_v.cpp:228-272`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2355-2386,2498-2507`,
[U-0731].

### 1.1 CPU spacing and video visibility

SNK specifies a register bus cycle with no added wait and recommends these
minimum intervals. The longer cross-zone rule takes precedence. [SNK]
Hardware pp. 7–8 (official).

| From | To | 68000 cycles | Master ticks at stock divider |
|---|---|---:|---:|
| Address change | Valid word read | 16 | 32 |
| Data write | Address write crossing A15 | 16 | 32 |
| Data write | Next data write or same-zone address write | 12 | 24 |

The wiki's [VRAM] summary gives 16 cycles after a data write before setting
an address without distinguishing zones. [Rendering] describes slow VRAM
slots for the two SCB1 words, CPU, and fix, and fast VRAM slots shared between
evaluation, rendering and CPU. Geolith exposes the effective value at the
register strobe and has no access spacing or prefetch delay. Use that
behaviour for the demo, including accesses inside the minimum intervals.
This is a Geolith simplification, not a hardware claim: only software
that ignores SNK's 12/16-cycle spacing depends on it.
CD slot phase, missed-write behaviour and stale-read values remain
[U-0730] (unknown). [Rendering] (single-source (NeoGeo Development Wiki)),
`ref: Geolith@b165a0df:src/geo_lspc.c:441-470,977-1046`
(single-source (Geolith)).

## 2. Sprites

### 2.1 Control words

A sprite is a one-tile-wide strip of up to 32 vertically arranged 16×16
four-bit tiles. SCB1 gives the tile and attributes for each strip row. Use
sprite number `i` and tile row `j` in the following map. [SNK] Hardware
pp. 4, 17–18 (official), [Sprites],
`ref: Geolith@b165a0df:src/geo_lspc.c:790-808,872-925`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:314-388`
(consensus for the decoded fields).

| Word address | Meaning |
|---|---|
| $0000 + 64i + 2j | Tile number bits 15–0. |
| $0001 + 64i + 2j | Bits 15–8 palette number, 7–4 tile number bits 19–16, 3 eight-frame animation, 2 four-frame animation, 1 vertical flip, 0 horizontal flip. CD fetch uses tile bits 14–0 (§6). |
| $8000 + i | Bits 11–8 horizontal shrink and 7–0 vertical shrink. Upper nibble is ordinary stored data. |
| $8200 + i | Bits 15–7 encoded Y, 6 sticky (chain), 5–0 height. |
| $8400 + i | Bits 15–7 X. Bits 6–0 are ordinary stored data. |

### 2.2 Position, extent and chaining

Use a virtual 512×512 coordinate space. X is unsigned in SCB4 and is
relative to the leftmost active pixel. The logical Y origin is the
9-bit negation of the SCB3 Y field. With the visible aperture starting at
logical Y=16, visible Y=0 encodes as $1F0 (496), or $F800 in the SCB3 position
bits. On physical line `n` in §5 the demo uses logical Y=`n−8` for the
output line. A candidate's relative row is the difference of logical
Y and the origin modulo 512. Heights 1–31 admit rows strictly less than
16×height. Height 0 admits none. Height 32 admits all 512 and height 33
admits all 512 with the mirrored repeat in §2.3. Geolith admits all rows for
34–63 and gives them the ordinary height-32 mapping. MAME applies the
repeat to every value above 32. [SNK] Hardware pp. 12–14, 17 (official for
the normal fields), [Sprites],
`ref: Geolith@b165a0df:src/geo_lspc.c:779-858,977-994`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:277-279,327-371,477-493`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:320-411,723-745`, [U-0733]
(consensus for position and ordinary nonzero extents, single-source (Geolith)
for the 34–63 rule and the scanline-coordinate mapping).

A sticky strip inherits Y, height and vertical shrink from the last
non-sticky strip. Its X is the preceding strip's X plus the preceding strip's
shrunken width, modulo 512. Its horizontal shrink and SCB1 data are its own.
Resolve the chain even for an off-screen strip. Apply X wrap to each retained
pixel and clip the result to X=0–319. A width-16 strip starting at X=508
shows source columns 4–15 at X=0–11. A sticky sprite 1 with no predecessor
inherits height 0 in the demo. [Sprites],
`ref: Geolith@b165a0df:src/geo_lspc.c:784-813,938-957`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:314-345,408-455`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:350-374,762-809`
(consensus for ordinary chaining and clipping, single-source (Geolith) for
the initial empty chain).

### 2.3 Shrink and flips

For horizontal shrink value H, keep H+1 of the 16 positions. The tap order
by admission as H increases is **8, 4, 12, 2, 14, 6, 10, 0, 9, 3, 15, 7,
13, 1, 11, 5**. Keep the first H+1 of that sequence and emit them in
increasing column order. Under horizontal flip, the tap positions stay
fixed and source column `p` becomes `15−p`. A transparent kept tap still
advances X. Hence H=$3 keeps positions 2, 4, 8, 12, which fetch columns
13, 11, 7, 3 when flipped. NeoCD instead reverses the compressed output,
which differs on asymmetric patterns. [Shrinking],
`ref: Geolith@b165a0df:src/geo_lspc.c:75-93,927-957`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:272-274,390-455`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:463-517,776-809`
(single-source (Geolith) contract for the divergence, MAME documents
hardware verification of the tap masks without a board-specific run log).

For vertical shrink value Z, the 64 KiB L0 lookup contains 256 tables of
256 byte entries. The table address is 256×Z plus the selected row. For
relative row 0–255 use that row directly. For 256–511 use `511−row` and
mark the result mirrored. For height 33 only, fold that lookup row over
a period of `2×(Z+1)`. The first half keeps its row and mirror state.
The second half uses the reflected row within the period and toggles
the mirror state. The table byte selects tile slot in its high nibble
and pixel row in its low nibble. A mirrored result XORs the tile slot
with $1F and the pixel row with $F. SCB1 vertical flip then inverts the
row within the selected tile. Shrink leaves the evaluation extent from
SCB3 intact and padding entries can repeat an edge row. The catalogued
128 KiB L0 image has SHA-1 `5992277debadeb64d1c1c64b0a92d9293eaf7e4a`.
The lookup uses the first 64 KiB. ADR-0016 and S-NGCD-SYS own validation
and identity of the external lookup, including on CDZ. [L0], [Shrinking],
`ref: Geolith@b165a0df:src/geo_lspc.c:809-858,925-928`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:723-751`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:1137-1154`
(consensus for the lookup and height 33, single-source (MAME) catalogue
confirmed by [L0]).

### 2.4 Evaluation, priority and line buffers

The demo visits sprite numbers **1 through 381 inclusive** in ascending
order and admits the first 96 whose inherited height and Y cover the output
line. A vertically eligible strip counts even if clipped horizontally or
fully transparent. Each later admitted nonzero pen replaces an earlier
sprite pixel at the same X. Pen zero leaves that pixel intact. Opaque fix
pens cover all sprites. SNK assigns 96 slots per line and describes higher
priority sprites being lost at overflow. Its numbered table ends at 380.
MAME's parser covers 0–380 and skips height zero. NeoCD visits 1–381
and also skips height zero in its indexed evaluator. FBNeo disables
its sprite limiter by default and its optional limiter calculates a
whole-screen cutoff. Follow Geolith for the demo's range and eligibility.
[SNK] Hardware pp. 4, 18 and “Performance of Neo-Geo/MVS”, PDF p. 108
(official for the documented count and overflow order),
`ref: Geolith@b165a0df:src/geo_lspc.c:779-817,947-987`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:462-508`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:320-411,430-458`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_sprite.cpp:50-83,337-341`
(single-source (Geolith) for the exact range and count rule given the
divergences), [U-0733].

[Rendering] describes separate stages. On line N−2, SCB3 evaluation writes a
parity list, with number zero used as filler. On N−1, list entries and tile
information populate a write-side sprite buffer. On N the other buffer is
read out and cleared. The wiki calls its detailed parser schedule a draft.
MAME writes parity lists at the start of the corresponding emulated line
and draws from those lists. NeoCD writes parity lists while building sprites
for N+2, and draws from its indexed candidates. Geolith combines evaluation
and sprite fetching at the N−2 event, writes palette indices to alternating
buffers, and leaves the list words in VRAM untouched. Use Geolith for demo
CPU-visible list words and deadline tests. Keep the pending buffers and
their phase in state. [Rendering] (single-source (NeoGeo Development Wiki)
for staging, unknown for the exact CD slots),
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:293-314,462-526`,
`ref: neocd_libretro@b1e04c73:src/timergroup.cpp:104-160`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:430-458`,
`ref: Geolith@b165a0df:src/geo_lspc.c:388-398,779-963,977-1040`
(single-source (Geolith) for the demo pipeline), [U-0732].

### 2.5 Automatic animation

SCB1 attribute bit 3 substitutes the animation counter into the lowest
three tile-number bits. With only bit 2 set it substitutes the lowest two
bits. With both clear, or MODE bit 3 set, fetch the programmed tile.
The global counter wraps modulo 8, is readable in MODE bits 2–0, and
advances independently of the substitution disable. MODE bits 15–8 set
the reload for an 8-bit field divider. With divider zero at a field tick,
increment the animation counter and load the programmed speed. Otherwise
decrement the divider. Speed S therefore gives a period of S+1 fields
after the next reload. Initialize both counters and speed to zero. Tick at
line 8, cycle 29 (§5). MAME ticks on VSync start. NeoCD ticks with VBlank.
FBNeo gates its sequencer on the disable bit. [SNK] Hardware pp. 6–7
(official for controls), [Animation],
`ref: Geolith@b165a0df:src/geo_lspc.c:472-505,513-521,883-919,965-974,1017-1019`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:136-158,377-384`,
`ref: neocd_libretro@b1e04c73:src/timergroup.cpp:25-43`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:4999-5008`
(consensus for substitution and S+1, single-source (Geolith) for the tick
phase and independent progression), [U-0735].

## 3. Fix layer

The map is column-major. Cell (column C, row R) is at $7000+32C+R.
Its low 12 bits select one of 4,096 tiles and its high nibble selects one
of the first 16 palettes of the selected palette bank. For visible pixel
coordinates (x,y), use column floor(x/8) and map row floor((y+16)/8).
The top-left visible cell is $7002, and the 224-line aperture uses rows
2–29. This gives active X=0–319 with no extra left crop. A fix tile
contains 32 bytes. For tile row r, the four successive pairs of pixels
come from offsets $10+r, $18+r, $00+r, $08+r, low nibble first in each
byte. Pen zero passes the sprite or backdrop through. [SNK] Hardware
pp. 4, 15, 21 (official for dimensions, colours and map), [Fix], [Fix format],
`ref: Geolith@b165a0df:src/geo_lspc.c:535-602`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:262-317`
(consensus for CD layout and pixel ordering).

CD has one 128 KiB fix tile store. The CD display uses this RAM for both
BIOS and game graphics. The cartridge board/cart fix-source strobes and
extension words used for certain cartridge per-row or per-tile banking
leave the CD fix source unchanged. The CD fix upload request/release
switches **access ownership** of that RAM. The palette bank is independent
of both tile source and ownership. [DRAM],
`ref: Geolith@b165a0df:src/geo_lspc.c:604-735`,
`ref: Geolith@b165a0df:src/geo_cd.c:1614-1617,1630-1638,2010-2026`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:853-860`
(consensus for one CD tile store, single-source (Geolith) for the CD
source-strobe policy).

## 4. Palette and digital output

Each bank has 256 palettes with 16 words each, 8 KiB per bank and 16 KiB
total. The selected bank occupies the 8 KiB CPU aperture beginning at
$400000. Use index `16×palette+pen` within it. Sprite pens can address
every palette. Fix uses 0–15. In either layer pen 0 is transparent.
An uncovered active pixel selects index $FFF, palette 255 pen 15.
During horizontal blanking outside vertical blank and sync, the hardware
description selects index $000 as the video reference. Software normally
stores $8000 there. Vertical blank forces blank DAC input. Represent blank
and sync separately from indexed active pixels. [SNK] Hardware pp. 1, 8,
19 (official for capacity and backdrop), [Palettes], [Display timing]
(single-source (NeoGeo Development Wiki) for the output reference),
`ref: Geolith@b165a0df:src/geo_lspc.c:383-439,885-887`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:376-377`
(consensus for bank size and active backdrop).

| Word bits | Digital meaning |
|---|---|
| 15 | D, shared dark attenuation control. Set means darker. |
| 14, 13, 12 | Low bits of R, G, B respectively. |
| 11–8, 7–4, 3–0 | Upper four bits of R, G, B respectively. |

Retain the full word. Digital fixtures use `(bank, index, word)`, optionally
decoded to `(R5,G5,B5,D)`. $4F00 is (31,0,0,0), $8F00 is (30,0,0,1),
$20F0 is (0,31,0,0), $100F is (0,0,31,0), and $8000 is (0,0,0,1).
A separate shadow latch is cleared by an odd byte write to $3A0001 and
set by one to $3A0011. Carry shadow as a separate output flag. Resistive
and raw RGB conversion are presentation choices for these fixtures.
[SNK] Hardware pp. 8, 19 (official), [Colors],
`ref: Geolith@b165a0df:src/geo_lspc.c:95-142,267-312,507-510`,
`ref: Geolith@b165a0df:src/geo_cd.c:1606-1610,1624-1626`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_v.cpp:23-113`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_palette.cpp:41-108`
(consensus for digital format and dark control).

**Bank and lane contract.** Pre-strobe boot selection is Geolith bank 0.
The odd byte strobes $3A000F and $3A001F select Geolith banks 1 and 0,
respectively, irrespective of the data byte. SNK, NeoCD and the wiki use
the opposite numbering for the two stores. Seed both banks through the
strobes in fixtures to expose selection independently of names. Word
writes to the palette aperture update the full entry. On a palette byte
write, Geolith CD chooses the lane from the **word index** parity: even
indices replace the high half, odd indices replace the low half. The CPU
address's low bit still chooses the returned lane on a byte read. NeoCD
merges the byte using address parity. The wiki describes a byte replicated
into both lanes on the shared cartridge interface. The demo follows
Geolith's lane rule and flags CD verification in [U-0734]. Geolith's
word-index lane choice contradicts 68000 byte addressing, NeoCD and the
wiki, so it is an emulator shortcut rather than a documented CD-chip
quirk; ADR-0016 must keep it out of accuracy claims.
`ref: Geolith@b165a0df:src/geo_lspc.c:400-439,513-521`,
`ref: Geolith@b165a0df:src/geo_cd.c:1621-1639,1649-1652,1723-1725`,
`ref: neocd_libretro@b1e04c73:src/memory_paletteram.cpp:5-26`,
`ref: neocd_libretro@b1e04c73:src/memory_switches.cpp:49-73`,
[SNK] Hardware pp. 8–9, [Palettes], [Registers]
(single-source (Geolith) for the demo lane rule and bank labels).

**Visibility contract.** A word write updates the selected store at its
strobe. Geolith samples colour for all pixels of the displayed line at
cycle 573, including the shadow state then current. Sprite pixels retain
the bank selected when that sprite line was built two lines earlier.
Fix and backdrop select the active bank at the output event. A palette
word changed after sprite preparation and before output therefore affects
that prepared sprite's colour. Subsequent changes affect the next sampled
line, with the first affected line for a bank change depending on the
layer. NeoCD builds sprites in resolved colour two lines ahead and can
preserve an earlier sprite colour. The wiki describes palette accesses
taking the output bus during active display and briefly displaying the
accessed colour as snow. The CD ASIC's DAC sampling phase and contention
window remain unknown. Demo output uses the Geolith whole-line sample and
omits the transient bus artefact. [Palettes], [Display timing]
(single-source (NeoGeo Development Wiki) for the hardware account),
`ref: Geolith@b165a0df:src/geo_lspc.c:383-439,557-599,885-887,947-987,1028-1035`,
`ref: neocd_libretro@b1e04c73:src/timergroup.cpp:123-157`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:463-488,762-764`
(single-source per model), [U-0734].

## 5. Raster and IRQ timing

### 5.1 Coordinates and geometry

Use master ticks for timing. An ordinary NTSC line has **384 dots**, each
4 master ticks or 2 stock 68000 cycles. A field has **264 lines**, 101,376
dots and 405,504 master ticks. Let H=0 be the rising edge of /HSYNC and
let line n=0 begin at the first vertical sync line (V=$0F8). H is the
horizontal dot position 0–383, modulo 384. The LSPC status port exposes V
and animation, with no H field. [Display timing],
`ref: MAME@7713cf71:src/mame/snk/neogeo.h:32-40`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_spr.h:9-16`,
`ref: Geolith@b165a0df:src/geo.c:48-53`,
`ref: Geolith@b165a0df:src/geo_lspc.c:472-481`,
`ref: neocd_libretro@b1e04c73:src/timer.h:13-38`
(consensus for NTSC dot and line counts and active dimensions).

| Axis | Half-open interval | Meaning |
|---|---|---|
| H | [0,28) | Back porch. |
| H | [28,348) | 320 active dots. Visible x=H−28. |
| H | [348,356) | Front porch. |
| H | [356,384) | Horizontal sync low, returning high at H=0. |
| n | [0,8), V=$0F8–$0FF nominal | Vertical sync. |
| n | [8,24), V=$100–$10F nominal | Upper 16-line border. |
| n | [24,248), V=$110–$1EF nominal | 224 active lines. Visible y=n−24. |
| n | [248,264), V=$1F0–$1FF nominal | Lower 16-line border. |

Horizontal blank is 64 dots total. The vertical DAC blank transitions are
reported 14 dots after /HSYNC rises. The table labels the nominal line
intervals. The demo aperture is the 320×224 rectangle, with no frontend
overscan crop baked into guest coordinates. The [Display timing] account
and [Frame size] support the geometry (single-source (NeoGeo Development
Wiki) for exact sync/porch definitions). Geolith runs its render event on
lines 8–247 and precharges sprite lines at 6 and 7. Its libretro frontend
defaults to a 304×224 crop. Removing the left/right crop while keeping the
default vertical offset exposes precisely the demo rectangle.
`ref: Geolith@b165a0df:src/geo_lspc.h:35-49`,
`ref: Geolith@b165a0df:src/geo_lspc.c:977-994`,
`ref: Geolith@b165a0df:libretro/libretro.c:100-105,903-904,1176-1186`
(single-source (Geolith) for render and frontend policy).

LSPCMODE word reads put V in 15–7, zero in 6–4, zero in bit 3 for the NTSC
demo, and the 3-bit animation counter in 2–0. Geolith changes V from
`$0F8+n` to the next value at cycle 712 on each physical line, wrapping
$1FF to $0F8. MAME maps its screen line zero to V=$100 and derives the
read from its current screen line. NeoCD uses the same $100 offset as MAME.
A screen origin at V=$100 is eight lines later than the origin in this
spec. Geolith and the wiki make bit 3 zero for NTSC. SNK's manual reverses
that polarity. SNK describes adding 16 displayed lines above and below
plus 16 blanking lines for PAL. The wiki describes 384×312 total and
320×256 active in PAL. The demo fixture is NTSC regardless of BIOS region.
CD PAL timing and the timer-stop window remain [U-0739]. U-0740..U-0744
stay reserved for this spec.
[SNK] Hardware pp. 2, 7 (official), [Registers], [Display timing], [Frame size],
`ref: Geolith@b165a0df:src/geo_lspc.c:472-481,1038-1046`,
`ref: MAME@7713cf71:src/mame/snk/neogeo_v.cpp:176-205`,
`ref: neocd_libretro@b1e04c73:src/memory_video.cpp:26-31`
(single-source (Geolith) for the demo counter phase and conflicting flag).

Geolith exposes 59.599484 Hz across its CD profiles, equivalent to
24,167,829 / 405,504 fields per second on this geometry. FBNeo uses a
6,041,957 Hz CD pixel rate, and the current NeoCD clock constants use
24,168,000 Hz master (~59.599905 fields/s). NeoCD records ~59.5983 VBlank
interrupts per second in a ten-minute stopwatch count with no board
revision identified. MAME uses 24 MHz master (~59.185606 fields/s).
For all four initial boards use a 24,168,000 Hz master, 6,042,000 Hz
pixel clock (master/4) and exactly 125875/2112 fields/s. Each master-tick label in the raster table counts board master clocks
(294 NGCD ticks each).
This is a common model pending per-board measurements (U-0703/0739).
[System §2](../ngcd/system.md#2-clocks), [ADR-0016 time grid](../../adr/0016-neo-geo-cd-family.md#one-time-grid-and-one-field-rate).
[Clock], [Video PLL], [Framerate],
`ref: Geolith@b165a0df:src/geo.h:68-69`,
`ref: Geolith@b165a0df:libretro/libretro.c:1057-1069`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:84-96`,
`ref: neocd_libretro@b1e04c73:src/timer.h:13-38`,
`ref: neocd_libretro@b1e04c73:src/neogeocd.cpp:215-225`,
`ref: MAME@7713cf71:src/mame/snk/neogeo.h:32-36`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:1082-1097`
(single-source (Geolith) for the chosen exact rate, single-source
(neocd_libretro) for the board-unspecified count).

### 5.2 Timer and event phase

MODE bits 4–7 are independent controls. Bit 4 permits IRQ on expiry. Bit 5
loads the live counter on a write to TIMERLOW after both halves of the
reload word have been assembled. Bit 6 reloads once per field during
VBlank, and bit 7 reloads on expiry even with bit 4 clear. TIMERHIGH by
itself only changes the reload latch. The live counter advances once per
dot. In Geolith it is a 32-bit unsigned downcounter that expires when a
decrement produces zero. A nonzero reload R therefore expires on the Rth
decrement, including in repeat mode. A zero load wraps and takes 2^32
decrements to expire. Without repeat, the zero result also wraps on the
next decrement. MAME and NeoCD schedule R+1 dots and SNK gives N−1 for a
period of N dots and advises against zero. FBNeo masks reload bit 31
and adds eight dot units to its relative write delay. The demo takes
Geolith's convention and tests R=1, R=0 and $FFFFFFFF separately.
Also load immediately when a MODE write raises bit 6 while the **readable**
V count is $1F0 or higher, as Geolith does. [SNK] Hardware pp. 5–7
(official for the controls and N−1 recommendation), [Timer],
`ref: Geolith@b165a0df:src/geo.c:771-800`,
`ref: Geolith@b165a0df:src/geo_lspc.c:483-505,1028-1035`,
`ref: Geolith@b165a0df:src/geo_cd.c:1702-1721`,
`ref: MAME@7713cf71:src/mame/snk/neogeo.cpp:750-794,818-847`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2453-2475`,
`ref: neocd_libretro@b1e04c73:src/memory_video.cpp:65-107`,
`ref: neocd_libretro@b1e04c73:src/timergroup.cpp:46-97`
(single-source (Geolith) for demo edge cases), [U-0736].

The following event slots preserve Geolith's ordering within each scanline.
Cycle c is a stock 68000 cycle label with zero at H=0. In Geolith a step
crosses the slot when it spans c and reaches past it. ADR-0016 must turn
these labels into scheduler edges and settle exact ties with CPU and DMA
strobes, timer decrements and interrupt acknowledges. Keep the CPU
instruction batching out of fixture timestamps.
`ref: Geolith@b165a0df:src/geo_lspc.c:996-1046`,
`ref: Geolith@b165a0df:src/geo.c:759-804`
(single-source (Geolith), implementation contract for the labelled edges).

| Cycle c | Master-tick label 2c | Event |
|---:|---:|---|
| 29 | 58 | Animation tick on line 8. VBlank IRQ event on line 249 (V=$1F1). |
| 573 | 1146 | For n=8–247, output and clear the current sprite buffer over the current backdrop, prepare sprites for n+2 if enabled, and draw fix over n if enabled. Preparation on n=6 and 7 primes the buffers. With MODE bit 6 set, reload the timer on n=248 (V=$1F0) at this slot. |
| 712 | 1424 | Advance readable V. The physical line ends after cycle 767. |

MAME schedules VBlank IRQ on V=$1F0 at master tick 58 and the reload on
that line at 1146. NeoCD uses V=$1F0, dots 14 and 285 respectively. SNK
places the reload in the first VBlank line. The precise CD edges are
[U-0735]. $3C000C write bit 1 clears timer pending and bit 2 clears
VBlank pending. Both can be cleared in one write. In Geolith CD bit 0
also clears the level-3 line shared by timer and reset. The demo sends
VBlank as level 1 with vector byte offset $68 and timer as level 3 with
offset $64. The vector offsets alone do not identify the CPU IRQ levels.
Geolith latches a pending VBlank when the CD mask prevents delivery and
forwards it when the mask opens. Its interrupt acknowledge also clears
the delivered line. S-NGCD-SYS owns mask, acknowledge and vector routing
outside the LSPC. [SNK] Hardware p. 7 (official for acknowledge bits 1–2),
`ref: MAME@7713cf71:src/mame/snk/neogeo.h:38-40`,
`ref: MAME@7713cf71:src/mame/snk/neogeo.cpp:750-752,805-815,838-859`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:862-863`,
`ref: neocd_libretro@b1e04c73:src/timer.h:21-30`,
`ref: neocd_libretro@b1e04c73:src/neogeocd.cpp:228-250`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:4045-4051`,
`ref: Geolith@b165a0df:src/geo_cd.c:1233-1239,1712-1719,1817-1825`,
`ref: Geolith@b165a0df:src/geo.c:523-530`,
`ref: Geolith@b165a0df:src/geo_m68k.c:1333-1364`
(consensus for CD levels, single-source (Geolith) for its vector and
delivery behaviour).

## 6. CD graphics RAM, ownership and display gates

The renderer sees 4 MiB of sprite DRAM and 128 KiB of fix PSRAM. A sprite
tile is 128 bytes and the CD display uses tile number modulo 32,768.
A fix tile is 32 bytes and the display sees all 4,096 tiles directly.
Sprite upload bank selection ($FF01A1 bits 1–0) picks a 1 MiB CPU
aperture, with all four banks visible to the renderer through tile
number bits 14–13. Fix uploads select a single store. [DRAM],
`ref: Geolith@b165a0df:src/geo_cd.c:1207-1209,1290-1326,2009-2026`,
`ref: Geolith@b165a0df:src/geo_lspc.c:354-357,873-877,921-928`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:762-789`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:853-860`
(consensus for capacities and tile source, single-source (Geolith) for the
exact upload bank selector given the hardware caveat in [U-0737]).

In CPU/upload byte order the right half of a sprite tile comes first
(bytes 0–63), then the left half (64–127). Within a half, row r starts
at offset 4r. Successive bytes contribute pen bits **1, 0, 3, 2**.
Bit 0 of each byte contributes to the leftmost pixel of that half,
and bit 7 to the rightmost. This order describes data arriving at the
graphics RAM interface. MAME swizzles bytes on transfer for its renderer.
FBNeo decodes [0,1,2,3] from an internal store whose bytes are paired in
reverse guest order. Its word transfers write little-endian pairs and its
byte transfers invert address bit zero. The owner's native FMV encoder and
Hong Kong 97 asset notes use the
same guest byte order. The desk calls the encoder measured and working.
The verification attached to the public owner sources is emulator-based.
[Sprite format], owner and desk checkout references below,
`ref: Geolith@b165a0df:src/geo_cd.c:1362-1370,1391-1401`,
`ref: Geolith@b165a0df:src/geo_lspc.c:762-776,938-957`,
`ref: neocd_libretro@b1e04c73:src/video.cpp:762-794`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:410-452`,
`ref: FBNeo@c6e0c699:src/burn/burn_endian.h:4-23,66-71`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neogeo.cpp:342-377`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:3684-3725`
(consensus for guest plane and bit order).

| CD byte strobe | Effect in demo |
|---|---|
| $FF0121 / $FF0141 | Request / release CPU-side sprite RAM access. Geolith also treats $FF0131 as a sprite release. |
| $FF0129 / $FF0149 | Request / release CPU-side fix RAM access. |
| $FF0111 | Sprite preparation enabled for zero, disabled for any nonzero byte. |
| $FF0115 | Fix rendering enabled for zero, disabled for any nonzero byte. |
| $FF0119 | Video rendering enabled for any nonzero byte. Zero suppresses its render events. |

Requests and releases are strobes and ignore the byte value. Geolith word
writes to the even word containing these odd addresses deliver its low
byte. At initialization neither graphics bus is requested, both layers
are individually enabled, and global video rendering is disabled.
[Registers], `ref: Geolith@b165a0df:src/geo_cd.c:1112-1147,1283-1285,2033-2044`,
`ref: neocd_libretro@b1e04c73:src/memory_cdintf.cpp:204-247`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:3433-3495`
(consensus for the listed primary strobes and enable polarities,
single-source (Geolith) for the alternate release and initial values).

**Access/ownership contract.** CPU access to the selected graphics store
requires its request latch. With it held, the sprite port uses both
byte lanes, and the fix port uses the low byte of each word. With it
released, Geolith reads all ones and discards writes. Its mapped DMA
destination path selects the same storage and byte widths but bypasses
those CPU permission checks, even with its DMA Length Limit option off.
DMA to palette RAM routes to the normal word-write interface. Geolith
does not gate sprite or fix fetches with the upload-request latches.
MAME and FBNeo hide the corresponding layer while the CPU has the bus,
and NeoCD's source records sprite disappearance on an unidentified real
board but does not model it in its renderer. Use Geolith's independent
request and display latches for the demo. Exact contention and DMA
permissions remain [U-0737]. S-NGCD-SYS supplies the selected transfer
target and timestamped writes. [DRAM], [Pipeline] (single-source
(NeoGeo Development Wiki) for the physical switch),
`ref: Geolith@b165a0df:src/geo_cd.c:651-736,1288-1425`,
`ref: Geolith@b165a0df:src/geo_lspc.c:977-994`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:278-315,410-478,1070-1079`,
`ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:3450-3495`,
`ref: neocd_libretro@b1e04c73:src/memory_cdintf.cpp:13-21`,
`ref: neocd_libretro@b1e04c73:src/timergroup.cpp:123-157`
(single-source per model).

**Gate timing contract.** Global video off preserves the previously
published pixels, both sprite buffers and the buffer selector. Beam
and IRQ timing keep running. With video on, the sprite gate suppresses
preparation and the consequent buffer swap, while the usual output
and clear of the selected buffer still runs. This permits an already
prepared line to drain and the other buffer to retain its indices
until the selector advances again. The fix gate takes effect at the
next line-output event. NeoCD draws black with video disabled and
explicitly tracks whether a future sprite line is ready. MAME lacks
the three independent display gates in its CD rendering path and uses
bus ownership instead. For the demo follow Geolith's stale-buffer
behaviour, with deterministic empty buffers and black output before
any pixels have been published. The hardware blank and recovery
sequencing remain [U-0738].
`ref: Geolith@b165a0df:src/geo_lspc.c:339-352,388-398,961-994,1017-1046`,
`ref: Geolith@b165a0df:libretro/libretro.c:1015-1017,1176-1186`,
`ref: neocd_libretro@b1e04c73:src/timergroup.cpp:123-157`,
`ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:271-315,1070-1079`
(single-source (Geolith) for the demo gates).

## 7. Synthetic fixture expectations

These are derived expectations, with no board runs implied. Use digital
`(bank,index,word)` triples and display coordinates from §5.1. Start gates
and banks explicitly, clear fix/sprite inputs, let the sprite pipeline fill,
and use steady mode unless a fixture changes it. Unless a fixture states
its own table, supply a synthetic `000-lo.lo` lookup at the chip interface
in which vertical shrink $FF maps row r to byte r (tile slot r>>4, pixel
row r&15), so every fixture runs without the firmware file. Use [U-0732], [U-0734]
and [U-0735] to label fixtures whose sampling edges are model-specific.

| Fixture | Stimulus | Expected result and evidence |
|---|---|---|
| Distinct pens and layering | On bank 0 set $FFF=$8000, $231=$4F00, $242=$20F0, $033=$100F. Place sprite 1 with constant pen 1 on palette $23, then overlapping sprite 2 on $24 with alternating pens 2 and 0. Put fix palette 3 pen 3 over the first pixel only. Both sprites begin at X=0, SCB3=$F801, SCB2=$0FFF. | First visible row, x=0,1,2,16 give (0,$033,$100F), (0,$231,$4F00), (0,$242,$20F0), (0,$FFF,$8000). Derived from §2.4, §3 and §4 (consensus for order, single-source (Geolith) for line setup). |
| 96 and 97 | Enable sprites 1–97 at y=0, one tile high. Sprites 1–95 cover the line but sit at X=320 or use transparent tiles. Put sprite 96 at X=20 with pen 1 on palette $23, and 97 there with pen 2 on $24. Fix clear. | x=20 shows (0,$231,$4F00). Change sprite 1's height to zero, resample after the two-line preparation lag, and x=20 shows (0,$242,$20F0). A write of a marker to an unused list word stays intact after both preparations. Derived from §2.4 (single-source (Geolith)). |
| Odd horizontal shrink and flip | Take a tile row with pens 1 through 15 in columns 0–14 and pen 0 in column 15. Use H=$3, palette $23, and let entry $230+p contain $0100+p for p=1–15. | Four consecutive pixels have indices $233,$235,$239,$23D with words $0103,$0105,$0109,$010D. Under flip they have indices $23E,$23C,$238,$234 with words $010E,$010C,$0108,$0104. The next pixel is backdrop. A sticky successor starts four pixels after the origin independently of its own H. Derived from §2.2–2.3 (single-source (Geolith) for flipped subsampling). |
| Odd vertical shrink and height 33 | At the isolated chip lookup interface provide a synthetic table for Z=$03 whose rows 0,1,2,3 return $01,$23,$45,$67. Use height 33, X shrink $0, no flips. Assign palette $24 to every tile and set the one kept tap in the source rows listed below to distinct pens 1–8 respectively. Set entries $241–$248 to $0201–$0208. | At relative rows 0–7 expect (tile,row) pairs (0,1), (2,3), (4,5), (6,7), (25,8), (27,10), (29,12), (31,14), hence indices $241–$248 and words $0201–$0208. Relative row 8 repeats the first pair, and 511 repeats the last. Change the SCB3 origin to expose each relative row inside the active field. Derived from §2.3 (consensus for fold and lookup at height 33). |
| CD plane order | Use an otherwise zero sprite tile with left-half row bytes $01,$02,$04,$08 at offsets 64–67 and only byte 1 of the right-half row set to $01. Set bank 0 palette $23 pens p=1–15 to $0100+p and leave X shrink at $F. | Relative x=0,1,2,3,8 give indices $232,$231,$238,$234,$231 and words $0102,$0101,$0108,$0104,$0101. x=4 and 9 show backdrop. Derived from §6 (consensus). |
| Animation substitution | Program tile $000D with both animation attribute bits set and arrange $000B, $000F and $000D to produce pens 1, 2 and 3 of palette $23 respectively. Set pens 1–3 to $4F00, $20F0, $100F. Use MODE speed 1 and sample a sprite line prepared with counter 3. Repeat with only the four-frame bit set and again with substitution disabled. | Both bits set fetch $000B and give (0,$231,$4F00). The four-frame bit alone fetches $000F and gives (0,$232,$20F0). Disabled substitution uses $000D and gives (0,$233,$100F) as the counter continues. Once the speed is loaded, successive counter changes are two fields apart. Derived from §2.5 (single-source (Geolith) for phase and independent progression). |
| Mid-line word write | Prepare an opaque bank-0 sprite line using index $231 across 16 pixels. On target line N write $20F0 over $4F00 at $231, first at cycle 400 and then in a separate run at 700. | The entire strip on line N is (0,$231,$20F0) in the first run, and (0,$231,$4F00) in the second. N+1 uses the new word in both runs. The write lies in nominal active H in the first run and after the output sample in the second. Derived from §4 and §5 (single-source (Geolith)). |
| Mid-line bank select | Set bank 0 $231 to $4F00 and bank 1 $231 to $20F0. Set fix index $033 in bank 1 to $100F and cover an adjacent pixel. Switch 0→1 at cycle 400 of N. | Sprite on N and N+1 keeps (0,$231,$4F00), and on N+2 becomes (1,$231,$20F0). Fix on N already shows (1,$033,$100F). Derived from §4 and §5 (single-source (Geolith)). |
| Mid-line SCB write | Prepare a red sprite at X=20. Change SCB4 to X=40 at cycle 400 on N, with the tile visible on N through N+3. Repeat with the write at cycle 700. | The first run moves (0,$231,$4F00) from x=20 to x=40 on N+2, and the second on N+3. Newly uncovered pixels show (0,$FFF,$8000). Add t−1/t/t+1 tests once ADR-0016 fixes the same-tick order. Derived from §2.4 and §5 (single-source (Geolith)). |
| Timer arithmetic and status | With MODE bits 4+5 set, high word zero, write low $0001 away from any other event. Repeat with low zero, then both halves $FFFF. Separately observe MODE on each side of the cycle-712 slot in line 263. | R=1 expires on the next decrement. R=0 expires at 2^32 decrements with no intervening reload. R=$FFFFFFFF takes 2^32−1. The V field changes $1FF→$0F8. Derived from §5 (single-source (Geolith)). |

## 8. ADR-0016 decisions and outstanding evidence

- Bind the exact board clock and supported display standard to profile
  identity. Keep H/V geometry and host crop as separate parameters.
- Assign an exclusive scheduler boundary to the annotated cycle slots.
  Order CPU and DMA writes, timer decrement/reload, line sample, V increment,
  and IRQ assertion/acknowledge for simultaneous edges.
- Preserve the two prepared sprite buffers, bank-qualified indices, buffer
  selector, raster phase, animation divider and live timer state across
  save/restore. Assign ownership of graphics latches and pending IRQs
  between the LSPC and CD board composition. Bind L0 firmware by hash.
- Choose how the demo's Geolith timing and unresolved CD access behaviours
  are represented in accuracy claims. The unknowns below propose independent
  board probes and name the current contract for each one.

No CD-board-specific capture of palette snow, fast VRAM slots, or gate
recovery was found in the SNK manual, NeoGeo Development Wiki articles,
four emulator trees, desk platform notes or owner-project verification
records. The Toshiba datasheet specifies a 128K×8 mask ROM for the
TC531001 (official for capacity). The LSPC lookup addressing comes from
the video evidence in §2.3. [Toshiba], [L0].

Local corroboration was read at these revisions:

- archived project notes `7928a1d1da4e0d0620e85539629aee9c7418306f`,
  `knowledge/platforms/neo-geo-cd.md:49-65` and
  `knowledge/platforms/neo-geo.md:216-245`. The latter covers the
  direction-dependent MODE register. Also inspected the archived
  `Sprites`, `Sprite_shrinking`, `Sprite_graphics_format`, `Fix_layer`,
  `Fix_graphics_format`, `Memory_mapped_registers` and `Palettes` wiki
  articles against their online counterparts.
- Owner FMV player `0fc8cef97b705b71084c2ef0189ed3e093791dff`,
  `tools/encode_native_stream.py:245-257`, `src/main.asm:775-809` and
  `docs/benchmarks.md:19-34`. The upload loop requests and releases the
  sprite bus around the batch. The benchmark uses MAME CDZ.
- Owner Hong Kong 97 port `bf74576a5fc2f258d3ff4b73f6f3f0464b020cb4`,
  `docs/assets.md:8-28`, `src/neogeo/main.c:159-170` and
  `docs/verification.md:19-42`. The port exercises the CD video path in MAME.

[Geolith]: https://github.com/libretro/geolith-libretro/tree/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43
[NeoCD]: https://github.com/libretro/neocd_libretro/tree/b1e04c738cb48a1dae0574b8877f6a116d270ca1
[MAME]: https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f
[FBNeo]: https://github.com/finalburnneo/FBNeo/tree/c6e0c6995e71524e90757740645c857257cefd44
[SNK]: https://www.neogeodev.org/NG.pdf
[Registers]: https://wiki.neogeodev.org/index.php/Memory_mapped_registers
[VRAM]: https://wiki.neogeodev.org/index.php/VRAM
[Rendering]: https://wiki.neogeodev.org/index.php?title=Rendering_logic&oldid=9273
[Pipeline]: https://wiki.neogeodev.org/index.php/Graphics_pipeline
[GRC]: https://wiki.neogeodev.org/index.php/NEO-GRC
[OFC]: https://wiki.neogeodev.org/index.php/NEO-OFC
[GRZ]: https://wiki.neogeodev.org/index.php?title=NEO-GRZ&oldid=9372
[ZMC2]: https://wiki.neogeodev.org/index.php/NEO-ZMC2
[Sprites]: https://wiki.neogeodev.org/index.php?title=Sprites&oldid=8486
[Shrinking]: https://wiki.neogeodev.org/index.php?title=Sprite_shrinking&oldid=9276
[L0]: https://wiki.neogeodev.org/index.php?title=L0_ROM&oldid=9277
[Animation]: https://wiki.neogeodev.org/index.php/Auto_animation
[Fix]: https://wiki.neogeodev.org/index.php/Fix_layer
[Fix format]: https://wiki.neogeodev.org/index.php?title=Fix_graphics_format&oldid=5713
[Palettes]: https://wiki.neogeodev.org/index.php/Palettes
[Colors]: https://wiki.neogeodev.org/index.php?title=Colors&oldid=6144
[Display timing]: https://wiki.neogeodev.org/index.php/Display_timing
[Frame size]: https://wiki.neogeodev.org/index.php?title=Frame_size&oldid=5568
[Clock]: https://wiki.neogeodev.org/index.php/Clock
[Video PLL]: https://wiki.neogeodev.org/index.php?title=Video_PLL&oldid=5281
[Framerate]: https://wiki.neogeodev.org/index.php?title=Framerate&oldid=5921
[Timer]: https://wiki.neogeodev.org/index.php/Timer_interrupt
[DRAM]: https://wiki.neogeodev.org/index.php?title=DRAM&oldid=4931
[Sprite format]: https://wiki.neogeodev.org/index.php?title=Sprite_graphics_format&oldid=9316
[Toshiba]: https://www.alldatasheet.com/datasheet-pdf/pdf/115078/TOSHIBA/TC531001.html

[U-0730]: ../../unknowns/U-0730-lspc-vram-access-slots.md
[U-0731]: ../../unknowns/U-0731-lspc-vram-address-and-read-decode.md
[U-0732]: ../../unknowns/U-0732-lspc-sprite-and-fix-fetch-slots.md
[U-0733]: ../../unknowns/U-0733-lspc-sprite-range-and-special-heights.md
[U-0734]: ../../unknowns/U-0734-lspc-palette-bus.md
[U-0735]: ../../unknowns/U-0735-lspc-raster-event-phase.md
[U-0736]: ../../unknowns/U-0736-lspc-timer-terminal-count.md
[U-0737]: ../../unknowns/U-0737-ngcd-graphics-bus-ownership.md
[U-0738]: ../../unknowns/U-0738-ngcd-video-gate-recovery.md
[U-0739]: ../../unknowns/U-0739-ngcd-pal-video-timing.md
