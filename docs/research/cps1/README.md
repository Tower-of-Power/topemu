<!-- SPDX-License-Identifier: MPL-2.0 -->
# Capcom CP System and CPS Changer hardware research

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `cps1`
- Home console: `cps_changer` (`Family::CpsChanger`), library label **Capcom - CPS Changer**
- Shared hardware: `crates/top-arcade-cps1`
- Unknown range: U-5600..U-5639
- Scope: original Capcom boards, home adapter and the boundary with CP System Dash (CPS-1.5).
- Recommendation: start with *Final Fight*, then *Street Fighter II* and *Street Fighter Zero*
  for Changer. These exercise three different video decoders with the same sound subsystem.
  See the [implementation plan](plan.md).

## Library and hardware boundary

**Product decision.** List CPS-1 cabinets under **Arcade**. Give **Capcom - CPS Changer**
its own [ADR-0064](../../adr/0064-family-declaration.md) console entry. A home set
such as `sfzch` or `wofch` appears only there, even when its archive uses the same
format as an arcade set. The home runtime selects `Cps1Variant::Changer`, two
Super Famicom / CPS Fighter controller ports and home defaults with no coin chutes.
Section 4 distinguishes the known input bits from the unresolved button legends.

Both entries use the same board, PPU, sound and scheduling code. The home console
has its own library identity, bindings and saves. The name `cps1` in this research
directory identifies the shared hardware.

## Confidence and scope of evidence

Under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md), **documented** here means
`single-source` unless explicitly qualified. **Verified** means a cited `hw-measured`
observation on the named board, or `official` where stated. **Inferred** marks a deduction
from cited inputs. **Unknown** links to a measurement question in §10. The labels on a
paragraph or table cover all its rows. Bracketed letters identify the [references](#references).
All addresses, offsets and masks are hexadecimal byte quantities unless stated otherwise.
Bit numbers and sizes are decimal.

The Conversion Desk notes [N] helped locate the graphics evidence. The book [B] itself
cites MAME for board revisions, so agreement with [V] counts once. I checked the book,
a contemporary report, the existing chip documentation and pinned source, without running
a game, reference emulator or board. No software check here establishes silicon behaviour.

## 1. What changes with the board

**Documented** [B 103–197, 1151–1156, 1953–1998, 2211–2237], [D 21–40],
[V 5–45, 2179–2185]. On a typical stack the A-board carries the 68000, work and graphics
RAM, CPS-A, display and palette storage, sound system and cabinet edge. The B-board supplies
game program, graphics, Z80 and sample ROMs on separate buses. Its programmable logic selects
ROM outputs and I/O. The C-board carries CPS-B, which combines video sources and selects
colours. It can also provide extra inputs and retain configuration on battery power.
The board letter and ASIC suffix describe different things. Early *Forgotten Worlds*
boards have CPS-B-01 without a separate C-board. Dash adds a sound daughterboard and
omits parts of the standard A-board audio circuit.

**Documented** [G], [C], [D 14338–14375, 14427–14468, 15183–15188]. The Changer connects
an enclosed game PCB to a domestic TV and Super Famicom controllers. The adapter provides
the control and A/V interface (composite, S-video and mono line output). The game unit
contains the processing hardware. Changing games can therefore change CPU speed, sound
board, video decoding and software. Use the set to select these and `Cps1Variant::Changer`
to select home I/O. **Inferred** from the [D] inventories above, these sets should
start without an additional adapter boot ROM (U-5603).

## 2. Clocks, raster and interrupts

**Documented** [B 119–128, 241, 548, 587–609, 839–896], [H 39–47], [V 8–12],
[D 11–14, 3941–3997, 4018–4045], [O 115–122, 164–170]. These are nominal clocks.
[D] reports PCB checks for the CPU and FM frequencies but warns about individual set
assignments. The right column is **inferred** arithmetic.

| Domain | Source and division | Consequence |
|---|---|---|
| 68000 | 10 MHz or 12 MHz oscillator, 1:1 | 640 or 768 cycles per line |
| Z80 and YM2151 | shared 3,579,545 Hz, 1:1 on standard audio | 229.09088 clocks per line |
| Raster | 16 MHz divided by 2 | 8 MHz, 125 ns per dot |
| MSM6295 | 16 MHz divided by 4, then 4 | 1 MHz input, 64 clocks per line |
| SS (pin 7) | high divides by 132, low by 165 | 7,575.7576 or 6,060.6061 samples/s |
| Dash Z80 | 8 MHz | 512 clocks per line |

**Inferred** [H 39–47]. Count dots 0..511 and lines 0..261. Crop x = 64..447,
y = 16..239 for **384 × 224**. A line takes 64 µs (15,625 Hz). A frame takes
134,144 dots or 16.768 ms, so the rate is **15,625/262 = 59.637404580… Hz**.
The 38 blank lines wrap through zero. Retain the fraction across frames. The 12 MHz
89626A-4 DASH in `sf2ce` retains FM and ADPCM, as does `sfzch` [V 8–12], [D 15076, 15185].

**Documented** [D 345–420, 3944–3961, 4007–4015], [V 307–315, 2187–2199,
2212–2228, 3108–3124]. Entry to vertical blank at line 240 requests level 2 (INT2)
and captures the next OBJ list. The 68000 interrupt acknowledge cycle clears the request
and takes the autovector. It is a CPU-space cycle, distinct from a work RAM read.
A handler in *Strider* alone does not establish a wired raster interrupt.

On the exceptional *Ganbare! Marine Kun* configuration JP1 routes CPS-B-21 to level 4.
The reference loads two 9-bit line counters (B+10, +12) at line zero, counts down modulo
512 on following lines and requests on zero. Bit 15 on write reloads immediately.
B+0E bits 8..1 select a delay in pairs of dots. Concurrent level 2 and 4 inputs encode
level 6. Keep this option off on ordinary stacks. Exact sampling and IRQ phase remain
**unknown** (U-5601).

## 3. Bus maps

**Documented** [B 357–385, 467–490], [D 257–262, 290–325, 597–662, 3930–3939],
[V 2160–2185]. Ranges are inclusive. On the 68000 the even byte is the upper lane,
the odd byte the lower. The tables describe the baseline decode. All other addresses
and unlisted directions have no established device here. Hole values, missing ROM
sockets and additional mirrors are **unknown** (U-5600).

| 68000 | Access | Device |
|---|---|---|
| 000000..3FFFFF | R | Program aperture. Population and byte lanes depend on the set. |
| 800000..800007 | R | Same player word across four word addresses. P1 low, P2 high. |
| 800018..80001F | R | System, DIP A, B, C at successive even addresses. Upper byte, lower reads FF in [D]. |
| 800030..800037 | W | Upper byte bits 0,1 drive coin counters 1,2. Bits 2,3 low lock their slots. |
| 800040..80005F | subset | *Forgotten Worlds* dial interface only, below. |
| 800100..80013F | W | CPS-A, §5. |
| 800140..80017F | R/W | CPS-B and board-specific ports, §6. |
| 800180..800187 | W | Command latch. Low byte on word or odd write, high byte on even-only write. |
| 800188..80018F | W | Fade latch, lower lane only. |
| 900000..92FFFF | R/W | 192 KiB GFX RAM. Allow instruction fetches here, including *Champion Edition*. |
| FF0000..FFFFFF | R/W | 64 KiB work RAM. |

**Documented** [D 52–53, 601–625, 14587–14594, 15020, 15028], [V 1821–1838].
For `sf2ee` and `sf2ue`, move CPS-B to 8001C0..8001FF and the extra input to B+3C.
The old block disappears. On `forgottn`, writes to 800041 and 800049 reset the
µPD4701A X and Y counts respectively. Read their two low-lane bytes at 800053/55
and 80005B/5D. Reads near 800010 and 800020 do not establish another player port.

| Standard Z80 memory | Access | Device |
|---|---|---|
| 0000..7FFF | R | First 32 KiB of program ROM |
| 8000..BFFF | R | One of two 16 KiB banks following the fixed bytes in the file |
| C000..CFFF | — | No mapped device |
| D000..D7FF | R/W | 2 KiB local RAM |
| D800..EFFF | — | No mapped device |
| F000..F001 | R/W | YM2151 address then data on write, status at F001 |
| F002 | R/W | MSM6295 status / command |
| F004 | W | Bit 0 selects program bank |
| F006 | W | Bit 0 drives MSM6295 SS |
| F008, F00A | R | Command and fade respectively |
| Other Fxxx | — | No mapped device |

The sound ports use memory cycles. The catalogue may place the banked half at 10000
in a staging region [D 5570–5574, 14455–14457]. That gap does not consume bytes
in the physical ROM. Dash replaces both maps as specified in §9.

## 4. Controls and settings

**Documented** [D 849–888, 943–963, 2072–2090, 3694–3756],
[V 1821, 1874–1889, 2179–2185, 2230–2249]. Digital inputs are active low.
The two DIP-independent input words have different meanings on home boards.

| Input, least significant bit first | Cabinet | Changer (`sfzch`, `wofch`) |
|---|---|---|
| Each player byte, bits 0..3 | Right, left, down, up | Same |
| Each player byte, bits 4..7 | Actions 1, 2, 3, spare on three-button panels | Actions 1, 2, 3, 4 |
| System byte, bits 0..3 | Coin 1, coin 2, service credit, unassigned | Action 5 for P1, P2, then Select for P1, P2 |
| System byte, bits 4..7 | Start 1, start 2, test, unassigned | Start 1, start 2, then action 6 for P1, P2 |

On `sf2` and `sf2ce`, the three main actions are punches. B+36 (800176) bits
0..2 and 4..6 are light through heavy kicks for P1 and P2 respectively. On
`captcomm`, B+36/+38 instead read P3/P4. `knights` uses +36 for P3. B+34 drives
extra lockouts on those cabinets. Preserve three raw 8-bit DIP banks with per-set
labels and defaults. [D] supplies FF for each home bank with no identified function.
Home Start and Select are separate inputs. Never turn Select into an automatic credit,
force a free-play DIP or route actions through the kick harness. Let the program handle starts.

**Documented for the pad only** [S 59–75]. The standard controller shifts
B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R and four trailing zero bits. **Unknown**
(U-5602) is the adapter's permutation of B/Y/A/X/L/R onto actions 1..6, its sampling
phase and any cabinet straps. [D] gives only numbers. Expose both players'
numbered actions as bindable inputs until a continuity check or manual establishes
the labels.

**Documented** [D 2701–2708, 3214–3221, 3749–3756, 3999–4005, 4032, 14718–14724].
*Pang! 3* uses a 93C46 in 16-bit organisation at 80017A..80017B. Dash uses 8-bit
organisation at F1C006..F1C007. Read serial output on D0. Drive input, clock and
select on D0, D6 and D7 respectively, active high. Keep each EEPROM with its set.

## 5. CPS-A and GFX RAM

**Documented** [V 241–298, 2040–2057, 2119–2152, 2338–2360, 2564–2570,
3044–3079]. Add these offsets to 800100. Base words count 256-byte units. Decode
the low 18 address bits after alignment. For example, 9040 selects 904000 for
Scroll 2. Only offsets below 30000 have CPU-visible backing here. Do not index past
the 192 KiB allocation for the remaining quarter (U-5600).

| Offset | Meaning | Alignment or units |
|---|---|---|
| 00 | OBJ source | 0800 bytes |
| 02, 04, 06 | Scroll 1, 2, 3 map bases | 4000 bytes each |
| 08 | RowScroll table | 0800 bytes |
| 0A | Palette source and transfer request | 0400 bytes per page |
| 0C/0E, 10/12, 14/16 | X/Y of Scroll 1, 2, 3 | Pixels |
| 18/1A, 1C/1E | X/Y of star planes 1, 2 | Pixels |
| 20 | RowScroll start | Word index modulo 1024 |
| 22 | D15 flips the screen, D0 enables line scroll, D2/D3 gate Scroll 2/3 | Additional to CPS-B enables |

**Verified** [V 249–256, 286–294]. On a *Magic Sword* board the palette starts on a
1 KiB boundary. Clearing D2 or D3 of video control removes the respective layer.
Clearing D1 repeats the final two rows of Scroll 1 in the reported test. Generalising
D1 to a simple enable would lose this effect. Other control bits, invalid bases and the
effect of palette base bit 0 remain **unknown** (U-5600, U-5610).

**Documented** [V 2460–2538, 3060–3079], [B 1219–1249, 1353–1370]. Each map holds
64 × 64 entries of two words, code then attributes. Partition the map into horizontal
bands of height 256 pixels. Within a band store columns consecutively, top to bottom.
For a tile at column c, row r, let h be 32, 16 or 8 tile rows for Scroll 1, 2 or 3.
The entry number is `(floor(r/h) × 64 + c) × h + r mod h`. Wrap the coordinates
at the map edges. Attribute bits 4..0 select one of 32 palettes, 5 and 6 flip X and Y,
8..7 select the priority group. Scroll 3 takes only 14 code bits.

With RowScroll enabled, raw raster row y in 0..255 displays map row
`(y + Scroll2Y) mod 1024`. Its X offset is Scroll2X plus the table word at
`(y + start) mod 1024`, wrapping at 1024 pixels. Changing Scroll2Y moves the map
under the distortion. It does not move the table index. Test the first visible line
with y = 16, including an offset that wraps through entry zero.

## 6. CPS-B register decode

**Documented** [V 315–365, 485–519, 1753–1890, 1954–2016, 2160–2178,
2354–2360, 2542–2557, 2976–3042], [B 1301–1349, 2029–2119]. All ports below
are word accesses relative to the set's CPS-B block. Select a layout by revision.
The same game can move ports between releases. The B-board graphics PAL is an
independent selection (§7).

1. Layer control bits 7..6, 9..8, 11..10 and 13..12 name layers from back to front.
   Selector 0 means OBJ, 1..3 the corresponding scroll. For example, 3840 puts
   Scroll 1 behind OBJ, followed by Scroll 2 and Scroll 3. Check low enable bits
   separately. There is no separate OBJ enable in this model.
2. The scroll immediately behind OBJ can win individual pixels against it. Its tile
   group selects one of four 16-bit masks. A set bit for pen p puts that pen in front.
   Pen 15 normally passes the background through. This explains the staircase in
   *Final Fight*. The reference treats missing mask ports as no priority override.
3. Some chips respond to a fixed identification read. On configured multipliers,
   write two 16-bit operands, then read the low and high halves of their unsigned
   product. Test FFFF times 2 for low FFFE, high 0001.

### Fixed layouts

**Documented** [V 485–497, 1753–1855]. To find the six video ports, start at
the offset in the second column and walk in steps of two bytes in the indicated
direction. L means layer control, P palette control, digits 0..3 the priority
groups. The columns headed “bits” give **decimal bit positions** in Scroll 1/2/3
order. A slash means either bit qualifies in the reference. Overlapping choices
are provisional, especially on B-16 and B-17 (U-5610). A dash records no assigned
function in this evidence. No layouts were found for 06..10 or 19..20.

| CPS-B | Start, direction | Port sequence | Scroll bits | Star bits | ID offset → word |
|---|---|---|---|---|---|
| 01 | 26 up | L0123P | 1,2,3 | 4/5 | — |
| 11 | 26 up | L0123P | 3,4,5 | — | 32 → 0401 |
| 02 | 2C down | L0123P | 1,2,3 | — | 20 → 0002 |
| 12 | 2C down | L0123P | 1,2,3 | — | 20 → 0402 |
| 03 | 30 down | L0123P | 5,4,3 | — | 24 → 0003 |
| 04 | 26 up | 02P–L13 | 1,2,3 | — | 20 → 0004 |
| 05 | 28 up | L0123P | 1,3,5 | 2/4 | 20 → 0005 |
| 13 | 22 up | L0123P | 5,1,2 | — | 2E → 0403 |
| 14 | 12 up | L0123P | 3,5,4 | — | 1E → 0404 |
| 15 | 02 up | L0123P | 2,1,5 | — | 0E → 0405 |
| 16 | 0C down | L0123P | 4,1/3,1/3 | — | 00 → 0406 |
| 17 | 14 down | L0123P | 3,2/4,1 | — | 08 → 0407 |
| 18 | 1C down | L0123P | 4,3,1 | — | 10 → 0408 |

For B-04 skip the dash at +2C. Thus `ffight` writes layer control at 80016E
and priority group 1 at 800170. `ffightua`, `ffightub` and `ffightuc` use 01,
03 and 05 respectively [V 1780–1786].

### Programmable CPS-B-21

**Documented** [B 2155–2171], [V 498–519, 1860–1889, 1954–2016].
Battery loss can discard the C-board configuration (the “suicide battery”).
The default layout also occurs on working sets in [V], contrary to the blanket
claim in [B 2170]. Keep power retention separate from the Kabuki sound CPU.
These are representative set names for each layout. ↑ increases and ↓ decreases by two bytes
from group 0 through group 3. For multiply, the four ports in order are operand,
operand, low result, high result.

| Representative | L / P | Groups | Scroll bits | Multiply | ID offset → word |
|---|---|---|---|---|---|
| Default, including `sf2ce`, `sfzch`, `wofch` | 26 / 30 | 28 ↑ | 1,2,3 | 00 ↑ | 32 → FFFF in [V] |
| `3wonders` | 28 / 30 | 26 ↓ | 5,2,3 | 0E ↓ | 32 → 0800 |
| `knights` | 28 / 30 | 26 ↓ | 5,4,1 | 06 ↓ | — |
| `captcomm` | 20 / 30 | 2E ↓ | 5,1/4,1/4 | 06 ↓ | — |
| `kod` | 20 / 30 | 2E ↓ | 4/5,3,4/5 | 1E ↓ | — |
| `varthj` | 20 / 30 | 2E ↓ | 5,2,1 | 0E ↓ | 32 → FFFF in [V] |
| `cworld2j` | 20 / 30 | 2E ↓ | 5,2/4,2/4 | — | — |
| `qad` | 2C / 12 | — | 2/4,1,2/4 | — | — |
| `wof` | 22 / 2C | 24 ↑ | 4,3,2 | — | — |
| `dino` | 0A / 04 | 0C,0E,00,02 | 1/2/4 for all | — | — |
| `punisher` | 12 / 0C | 14,16,08,0A | 2,1,5 | — | 0E → 0C00 |
| `slammast` | 16 / 2C | 00,02,28,2A | 2,3,4 | — | 2E → 0C01 |
| `mbombrd` | 2A / 1C | 2C ↑ | 2,3,4 | — | 1E → 0C02 |

In [V] either of bits 4/5 enables stars on the default layout and 1/4 on
`3wonders`. The remaining B-21 rows have no assigned star bits. FFFF is a
reference read value, with no established silicon ID behind it. The `dino`
program does not discriminate enables and [V] flags `qad` as uncertain (U-5610).

## 7. From sockets to pixels

**Documented** [D 3862–3911, 4119–4145, 5556–5577, 7094–7125, 10016–10042, 14427–14461],
[R 20–27, 295–314], [V 370–421, 2410–2450, 2460–2538]. These are single-source MAME
loader conventions. Assemble graphics as 64-bit fetches in increasing byte-address
order. Four word lanes contribute pairs at offsets 0, 2, 4 and 6. Each lane can
also come from two byte-wide parts, as in the mixed layout of `forgottn`.
In each four-byte group the first byte supplies pen bit 0, the last bit 3. Read
bit 7 first across each byte. Thus a single high bit in the third byte lights
only the leftmost pixel with pen 4. Adjacent nibbles of one byte are not pixels.

| Consumer | Pixels | Bytes per code | Bytes per row | Groups used in each row |
|---|---|---|---|---|
| Scroll 1, even map column | 8 × 8 | 64 | 8 | First |
| Scroll 1, odd map column | 8 × 8 | 64 | 8 | Second |
| Scroll 2 or OBJ | 16 × 16 | 128 | 8 | Both |
| Scroll 3 | 32 × 32 | 512 | 16 | All four, left to right |

### B-board address selection

**Inferred** from [V 370–421, 2410–2450] and the PAL evidence below. The table
uses **native tile codes**, inclusive, before any graphics bank offset. Each bank
here is 2 MiB. An entry `a..b@n` selects bank n. Within it use the byte offset
`(code × bytes per code) mod 2 MiB`. A bare range maps linearly from graphics
byte zero, crossing banks as needed. Unselected outputs give transparent pens.
Apply the consumer's code width first. For example, the highest Scroll 3 code
is 3FFF. No row implies a universal mapper for the ASIC.

| Set and PAL | OBJ | Scroll 1 | Scroll 2 | Scroll 3 | Evidence in [V] |
|---|---|---|---|---|---|
| `ffight` S224B | 0..21FF | 4400..4BFF | 3000..3FFF | 0980..0BFF | 774–795, 1780 |
| `sf2` STF29 and `sf2ce` S9263B | 0..8FFF | 4000..4FFF@2 | 2800..3FFF@2 | 0400..07FF@2 | 1095–1113, 1270–1290, 1821, 1889 |
| `captcomm` CC63B | 0..7FFF | 8000..FFFF | 0..7FFF | 1000..1FFF | 1207–1224, 1874 |
| `knights` KR63B | 0..67FF | 8000..9FFF | 0..67FF | 1A00..1FFF | 1227–1244, 1881 |
| `sfzch` SFZ63B candidate | 0..FFFF | 0..FFFF | 0..FFFF | 0..3FFF | 1485–1500, 2013–2015 |
| `wofch`, `wof` TK263B | 0..7FFF | 0..FFFF | 0..7FFF | 0..1FFF | 1358–1370, 1959, 2016 |
| `forgottn` LW621 | 0..3FFF | 0..FFFF@0 | 0..FFFF@1 | 0..3FFF@1 | 545–575, 1753 |
| `strider` ST24M1 | 0..27FF | 7000..7FFF@1 | 2000..3FFF | 0..0FFF@1 | 645–661, 1767 |

For example, Scroll 1 code 4000 on STF29 starts at 500000 while OBJ code 4000
starts at 200000. **Unknown** (U-5603) is the original Changer PAL population.
[D 14463–14467] associates SFZ63B by analogy to another board. A matching
graphics size alone does not confirm the decoder.

## 8. Composition and display storage

### Palette transfer

**Documented** [B 1001–1019, 1052–1070], [V 249–256, 335–365, 2142–2151,
2640–2680, 3082–3103]. The 8 KiB palette SRAM is distinct from GFX RAM. Six
addressable pages of 512 words give 3,072 entries. Each page contains 32 groups of
16 pens. Palette control bits 0..5 select OBJ, Scroll 1, Scroll 2, Scroll 3,
star 1 and star 2. A write to A+0A requests a copy. Editing a source word alone
does not change the displayed colour.

The first selected page takes its data from the supplied base. Subsequent pages keep
their distance from that first page, including holes. Thus mask 0A writes page 1
from base and page 3 from base + 0800. Pages 0, 2, 4 and 5 retain their contents.
The reference makes the transfer visible on the write. Completion time and contention
are **unknown** (U-5601).

A word is `IIII RRRR GGGG BBBB` from most to least significant, with intensity I.
**Inferred** [V 2661–2669], provisional `single-source (MAME)`. For comparison,
expand a channel to eight bits by repeating its nibble. Scale linearly from one
third at I = 0 to unity at I = 15, rounding down. Full red goes from 85 to 255.
Zero intensity alone cannot produce a fade to black in this model.
The backdrop uses index BFF. Keep the digital word available to the debugger.
The actual DAC curve needs measurement (U-5610).

### OBJ

**Documented** [B 1508–1561, 1610–1617], [V 2565–2568, 2690–2908, 3117–3124].
A frame displays objects prepared one frame earlier. The 2 KiB list holds at most
256 eight-byte records in increasing address order. Read X, Y, code and attribute
as consecutive words. Stop **before** the first record with attribute high byte FF
(including FF00 and FF1F). A full list needs no marker.

- Bits 4..0 select a palette. Bits 5 and 6 flip X and Y. Bits 11..8 and 15..12
  encode width and height minus one in 16 × 16 cells. The terminator takes precedence
  over dimensions. No CPS-1 priority group is established for bit 7.
- Map the starting code as OBJ. Across a block the low code nibble wraps without
  carry. Each row advances 16 codes. Reverse cell order and pixels on a flipped
  axis. A two-column block starting at code 002F uses 002F then 0020.
- Place cells 16 pixels apart on 9-bit coordinates, clip to the active raster, and
  treat pen 15 as transparent. Screen flip reflects a cell origin about
  `(512 − 16 − x, 256 − 16 − y)` and inverts both flips.

[B] reports a budget of 256 **tiles**. List capacity alone establishes a bound on
**records**. A block can expand to many tiles. Overflow, overlap and the exact
frame boundary need a capture (U-5611).

### Stars

**Documented** [B 1250–1258], [D 4111–4145, 4794–4813], [V 320–325,
2570, 2910–2973, 3098–3103]. *Forgotten Worlds* and *Strider* draw two scrolling
point planes behind the selectable layers. Their 32 KiB windows start at graphics
byte 200000 and 000000 respectively. Each of 16 columns of width 32 contains
256 rows. For column c and row r the record starts at byte `8 × (256 × c + r)`.
Use byte 0 for plane 1 and byte 4 for plane 2. Low five bits give the displacement
within the column, with 0F suppressing a point. Subtract the plane scroll values
and wrap at 512 × 256. The upper three bits select a 16-colour group in the plane's
page. [V] advances a counter every 16 frames modulo 15 for D7 set, 16 otherwise.
It draws plane 1 over plane 2. Verify collision order and twinkle phase (U-5611).

## 9. Audio

### Standard board

**Documented** [B 453–490, 548–569], [Z 181–189], [D 290–312, 651–662,
3966–3979], [L 114–165], [Y]. The 68000 writes two independent single-byte
latches. The Z80 can read the last value repeatedly. A second write replaces an
unconsumed byte. No command FIFO, write-triggered NMI or automatic volume change is
evident. The Z80 program interprets the fade byte. YM2151 timer IRQ drives Z80 INT.
Timestamp writes and reads on the same board timeline. Mix both FM outputs and
ADPCM to mono. Relative analogue gains and simultaneous bus events are **unknown**
(U-5620).

**Documented** [O 23–37, 115–122, 164–170, 212–313, 334–356], [D 295–298,
3977–3978]. The reference starts SS high and accepts changes through F006.
The MSM6295 has four voices. Status bits 0..3 report playing voices. A command
with bit 7 set selects a seven-bit sample. The next byte supplies a voice mask in
the high nibble and attenuation in the low nibble. With no pending sample, a clear
bit 7 denotes stop, using bits 6..3 as the mask. A busy voice ignores a new start
in this model. At eight times the sample number, two big-endian three-byte fields
give 18-bit start and inclusive end byte addresses in the private 256 KiB sample
space. Play high nibble first. Test SS changes mid-sample separately from bank
switching on the Z80, which only selects program bytes.

### CP System Dash and QSound

**Documented** [B 2211–2237], [D 38–40, 327–335, 430–477, 664–697, 3936–3939,
4018–4045, 14338–14361], [Q 10–26, 147–178, 198–213], [F 21]. Dash retains the
video path. Its 12 MHz main CPU communicates via two shared RAMs with an 8 MHz
Kabuki Z80-compatible audio CPU. The Kabuki's battery-backed state for protected
audio instructions is separate from the C-board battery. Preserve the distinction
between instruction fetches and data reads. Treat protected media as a separate
capability. This note contains no keys or recovery procedure.

| 68000 change from §3 | Device |
|---|---|
| 000000..1FFFFF | Program window. Remove both standard sound latches. |
| F00000..F0FFFF | Optional sound ROM byte per word on the low lane for relevant sets |
| F18000..F19FFF | Shared 4 KiB A, low lane, high reads FF |
| F1C000, F1C002 | P3 and P4 words where fitted |
| F1C004 | Low bits 0/2 drive counters 3/4, 1/3 low lock them |
| F1C006 | Serial EEPROM, §4 |
| F1E000..F1FFFF | Shared 4 KiB B, same lanes as A |

| Dash Z80 | Device |
|---|---|
| 0000..7FFF | Fixed program |
| 8000..BFFF | 16 KiB bank, six populated in `wofch` |
| C000..CFFF | Shared A |
| D000, D001, D002 | Write high data, low data, then address to submit a DSP command |
| D003 | Write program bank in low nibble |
| D007 | Read bit 7 high when ready |
| F000..FFFF | Shared B |

Other audio addresses have no documented device. The reference uses a 60 MHz
DSP16A and stereo output at 60 MHz / 2496, about 24,038.46 Hz. Its 250 Hz Z80
interrupt assumption comes from CPS-2. Verify the Dash cadence, ready latency
and invalid banks separately (U-5620). `wofch` shares the default B-21 layout
with `sfzch` but requires this entire audio path.

## 10. Known unknowns

| Ledger | Evidence still needed |
|---|---|
| [U-5600](../../unknowns/U-5600-cps1-decode.md) | Bus holes, mirrors, power-up and unpopulated GFX addresses |
| [U-5601](../../unknowns/U-5601-cps1-phase.md) | Clock assignments, IRQ edges, bus stalls and palette transfer |
| [U-5602](../../unknowns/U-5602-cps1-changer-input.md) | Controller legends, sampling and cabinet wiring |
| [U-5603](../../unknowns/U-5603-cps1-changer-boards.md) | Home set identities and board logic |
| [U-5610](../../unknowns/U-5610-cps1-video-control.md) | Ambiguous video bits, IDs and DAC |
| [U-5611](../../unknowns/U-5611-cps1-composition.md) | Expanded OBJ budget, overlap, star phase and ordering |
| [U-5620](../../unknowns/U-5620-cps1-audio.md) | Sound edges, gain and Dash timing |

## References

Numbers after a letter refer to lines in the named source. All MAME citations use tag
`mame0280`, commit `ec9abd86c6c9029f67e9cf4908ef5426b78d3eab`.
Source observations describe that revision only.

- [B] Fabien Sanglard, *The Book of CP-System*,
  [hardware.tex](https://github.com/fabiensanglard/cpsb/blob/a01f77fc63a623d4b261b7c5b99a2f72d75a7b4a/src/hardware.tex).
- [Z] Same edition, [prog_z80.tex](https://github.com/fabiensanglard/cpsb/blob/a01f77fc63a623d4b261b7c5b99a2f72d75a7b4a/src/prog_z80.tex).
- [G] *Game Machine* no. 489, 15 February 1995, p. 22,
  [Capcom Ships “CP Changer”](https://onitama.tv/gamemachine/pdf/19950215p.pdf#page=12).
- [C] Wikipedia, [CP System, Capcom Power System Changer](https://en.wikipedia.org/w/index.php?title=CP_System&oldid=1393180004#Capcom_Power_System_Changer),
  secondary description of adapter ports.
- [S] SourMesen, Mesen2, [SnesController.cpp](https://github.com/SourMesen/Mesen2/blob/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/SNES/Input/SnesController.cpp#L59-L75).
  [TopEmu's pad note](../../../crates/top-snes/src/sys.rs#L316-L324) was a lead only.
- [Y] TopEmu, [YM2151 ports and timers](../../../crates/top-ym2151/src/lib.rs#L31-L75).
- [N] Conversion Desk, `knowledge/platforms/cps1.md:5–25,67–77` and
  `knowledge/platforms/cps2.md:169–173`, consulted 2026-12-26 as leads only.
- [D] Paul Leaman and MAME contributors, [capcom/cps1.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps1.cpp).
- [H] MAME contributors, [capcom/cps1.h](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps1.h).
- [V] MAME contributors, [capcom/cps1_v.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps1_v.cpp).
- [R] MAME contributors, [emu/drawgfx.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/emu/drawgfx.cpp).
- [L] MAME contributors, [machine/gen_latch.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/machine/gen_latch.cpp).
- [O] MAME contributors, [sound/okim6295.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/okim6295.cpp).
- [Q] MAME contributors, [sound/qsound.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/qsound.cpp).
- [F] MAME contributors, [sound/qsound.h](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/qsound.h).
