<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari System 2 Hardware Research

- Date: 2027-01-01
- Ticket: #5293
- Cabinet family: `arcade` ([ADR-0075](../../adr/0075-arcade-family.md))
- Games: *Paperboy* (1984), *720 Degrees* (1986), *Super Sprint* (1986), *Championship Sprint*
  (1986), *APB* (1987)
- New chip crates: `top-t11`, `top-tms5220`, `top-slapstic`
- Existing chip crates: [`top-6502`](../../../crates/top-6502/src/lib.rs),
  [`top-pokey`](../../../crates/top-pokey/src/lib.rs),
  [`top-ym2151`](../../../crates/top-ym2151/src/lib.rs)
- Board crate: `top-arcade-atarisy2`
- Unknown range: `U-6540..U-6579` in [RANGES.md](../../unknowns/RANGES.md)
- Implementation: [plan.md](plan.md)

## 1. Scope and confidence

The five games run on one board. They differ in the protection chip, the amount of ROM, the controls,
and the speech chip, which the two Sprint games leave out. This document states how the board behaves,
in our own words, under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). Chip-level detail is in the header
of each chip crate. This document has what belongs to the board and what the chips must agree on.

Confidence labels:

- **official**: stated by the maker of the chip.
- **single-source**: stated by the pinned MAME revision and by nothing else we have. MAME says that
  both memory maps come from the schematics, so the addresses deserve more trust than the timing.
- **inferred**: derived here from official or single-source facts. The text says how.
- **unknown**: open, with a `U-` record.

Addresses are hexadecimal with a `0x` prefix. The DEC manuals and MAME print T-11 addresses in octal.
Each bit range names the most significant bit first. Citations use the keys of
[References](#references), with line numbers.

## 2. Overview

```text
20 MHz ──┬─ /2 ── T-11 main CPU, 16-bit bus
         ├─ /32 ─ ADC0809
         └─ /4 ── TMS5220C clock divider
32 MHz ─── /2 ── 16 MHz dots, 640 x 416 total, 512 x 384 visible
14.318 MHz ┬ /8 ─ 6502, two POKEYs
           └ /4 ─ YM2151
```

| Part | Role | Clock |
|---|---|---|
| DEC DC310 (T-11) | Main program, video lists, pots | 10 MHz |
| Atari 137412-105, 107, 108, 109, 110 (slapstic) | Video memory window and protection | none, follows bus accesses |
| MOS 6502 | Sound, speech, coins, switches, EEPROM | 1.789773 MHz |
| 2 x POKEY (C012294) | Effects, one per speaker. Each reads one DIP bank | 1.789773 MHz |
| YM2151 and YM3012 | Music, stereo | 3.579545 MHz |
| TMS5220C | Speech. Absent on both Sprint games | 625 or 833.3 kHz |
| LETA (Atari 137304) | Four quadrature counters | not modelled at pin level |
| ADC0809 | Yoke and pedals | 625 kHz |
| 2804 EEPROM, 512 bytes | High scores and settings | none |

Single-source [B 1179–1252]. The dot clock and raster give 60.096 fields per second.

## 3. Main processor

The T-11 is a PDP-11 on one chip. The mode word read at reset is `0x36FF`: start at `0x8000`, restart at
`0x8004`, 16-bit static bus, standard microcycle [B 1186]. In that mode one microcycle is three clocks
(official, [U §2.2.2, §4.3.2], [S]).

What the board needs from the chip, all official unless noted:

1. Instruction times are whole microcycles and come from published tables. No instruction can be
   interrupted, so a model that executes one instruction at a time and returns its clocks loses no
   interrupt timing. Only the position of each bus cycle within the instruction is lost ([§9](#9-timing-model)).
2. Four coded request lines select a fixed priority and vector. The board drives one source on each
   line, so several sources at once select a vector of their own ([§4.4](#44-interrupts)).
3. **Every instruction that ends in a memory write reads the same word first**, `MOV` and `CLR`
   included. This matters here: the slapstic counts both accesses and a read of `0x1C00` clears an
   interrupt.
4. `JMP` and `JSR` to a register trap through vector 4. Every other undefined opcode traps through
   vector 8. `MARK` is undefined on this chip. MAME agrees on both.
5. When the source register is also the auto-modified destination register, the source is the
   modified value.

## 4. Main memory map

Single-source [B 743–776]. Unmapped reads return ones. Mirrors are listed as the address bits that the
decoder ignores.

| Address | Mirror | Access | Function |
|---|---|---|---|
| `0000–0FFF` | | RW | Work RAM, 4 KiB. Holds the vectors and the stack |
| `1000–11FF` | `0200` | RW | Palette, 256 words |
| `1400` | `007E` | R | ADC result |
| `1400`, `1402` | `007C` | W | ROM bank of window 1, window 2 |
| `1480–148F` | `0070` | W | Select ADC channel `A3..A1` and start. Low byte only |
| `1580` | `001E` | W | Clear the command-read interrupt |
| `15A0` | `001E` | W | Sound processor reset, bit 0 |
| `15C0` | `001E` | W | Clear the 32V interrupt |
| `15E0` | `001E` | W | Clear the vertical blank interrupt |
| `1600` | `007E` | W | Interrupt enables, bits 3–0 |
| `1680` | `007E` | W | Sound command |
| `1700` | `007E` | W | Horizontal scroll and playfield bank 0 |
| `1780` | `007E` | W | Vertical scroll and playfield bank 1 |
| `1800` | `03FE` | R | Switches |
| `1800` | `03FE` | W | Watchdog |
| `1C00` | `03FE` | R | Sound response, upper byte ones |
| `2000–3FFF` | | RW | Window chosen by the slapstic |
| `4000–5FFF` | | R | ROM window 1 |
| `6000–7FFF` | | R | ROM window 2 |
| `8000–FFFF` | | R | Program ROM |

### 4.1 Video window

The two bank outputs of the slapstic select what answers at `2000–3FFF` [B 767–771]:

| Bank | Contents |
|---:|---|
| 0 | Alphanumerics at `2000–37FF`, motion objects at `3800–3FFF` |
| 1 | Nothing |
| 2 | Playfield, rows 0–31 |
| 3 | Playfield, rows 32–63 |

### 4.2 ROM windows

Each window sees 8 KiB out of 64 banks. Data bits 15–10 of the written word form the bank number
after two changes: bits 11 and 10 are inverted, and the order from the most significant bit becomes
15, 14, 11, 10, 13, 12. Bank 0 is the first 8 KiB of the banked ROMs, and a written 0 selects bank 12
[B 311–338].

The banked ROMs are four 128 KiB blocks. A game with smaller chips repeats them within each block:
four times on *Paperboy*, twice on both Sprint games [B 3271–3330].

### 4.3 Slapstic connection

The chip has the 14 address pins A13–A0, a chip select, a clock and two bank outputs. MAME gives it
CPU address bits 14–1 and selects it over `0x8000–0x81FF`, but its comparison ignores that range and
requires only bit 15 and the full 14-bit value [SL 756–811, 1036–1055]. We therefore feed it every main bus
access as the pair (address bits 14–1, select = address bit 15). Inferred. The wiring is U-6541.

**Every access matters.** One of the two unlock sequences demands consecutive accesses, so an unrelated
fetch between them must break it. The model feeds instruction fetches, operands, the read before each
write, and stack traffic, in bus order.

| Game | Part | Banks start at |
|---|---|---|
| *Paperboy* | 137412-105 | 3 |
| *720 Degrees* | 137412-107 | 3 |
| *Super Sprint* | 137412-108 | 3 |
| *Championship Sprint* | 137412-109 | 3 |
| *APB* | 137412-110 | 3 |

### 4.4 Interrupts

Single-source [B 146–307, 649–686] for the sources, official for the vectors [U Table 1-2].

| Line | Source | Set when | Cleared by |
|---|---|---|---|
| CP0 | Command read | The 6502 reads the command, if enable bit 0 is set | `1580` |
| CP1 | Response written | The 6502 writes a response, if enable bit 1 is set | Reading `1C00` |
| CP2 | 32V | The beam reaches a line that is a multiple of 64, if enable bit 2 is set | `15C0` |
| CP3 | Vertical blank | Vertical blank begins, if enable bit 3 is set | `15E0` |

The enable bits gate the latch input. Clearing an enable does not drop a pending request. When the
CPU reads a command with enable bit 0 clear, the latch takes a 0, which does drop it. The same holds
for bit 1 and a response.

With all four lines idle there is no request. Otherwise:

| CP3 CP2 CP1 CP0 | Priority | Vector |
|---|---:|---:|
| 1 1 1 1 | 7 | `60` |
| 1 1 1 0 | 7 | `64` |
| 1 1 0 1 | 7 | `68` |
| 1 1 0 0 | 7 | `6C` |
| 1 0 1 1 | 6 | `40` |
| 1 0 1 0 | 6 | `44` |
| 1 0 0 1 | 6 | `48` |
| 1 0 0 0 | 6 | `4C` |
| 0 1 1 1 | 5 | `50` |
| 0 1 1 0 | 5 | `54` |
| 0 1 0 1 | 5 | `58` |
| 0 1 0 0 | 5 | `5C` |
| 0 0 1 1 | 4 | `30` |
| 0 0 1 0 | 4 | `34` |
| 0 0 0 1 | 4 | `38` |

A request is taken between instructions when its priority is above bits 7–5 of the status word.

### 4.5 Switches at `1800`

Active low, except bits 4 and 5 [B 808–1118].

| Bit | *Paperboy* | *720* | *Super Sprint* | *Championship Sprint* | *APB* |
|---:|---|---|---|---|---|
| 15 | Self-test | Self-test | Self-test | Self-test | Self-test |
| 7 | Left button, start 1 | Kick | Start 1 | Start 1 | |
| 6 | Right button, start 2 | Jump | Start 2 | Start 2 | |
| 5 | Command pending | same | same | same | same |
| 4 | Response pending | same | same | same | same |
| 3 | | | Start 3 | | Siren |
| 1 | | | | | Gun |

The source numbers the buttons and does not name them. The names come from the self-test of each game on
our board. *Paperboy* answers bit 7 with "PLAYER 1 START" and takes bit 6 as "START TWO"; both also throw
a paper. *720* answers bit 6 with "JUMP SWITCH" and goes on with the kick button, bit 7. The menu of *APB*
asks for the siren and moves on bit 3. That start 1 is the left button of *Paperboy* is an assumption.

## 5. Sound processor

### 5.1 Map

Single-source [B 780–800]. Address bit 13 is ignored below `0x4000`. The other ignored bits are in the
table.

| Address | Mirror | Access | Function |
|---|---|---|---|
| `0000–0FFF` | | RW | RAM, 4 KiB |
| `1000–11FF` | `0600` | RW | 2804 EEPROM |
| `1800–180F` | `0780` | RW | POKEY 1, left speaker. `ALLPOT` is DIP bank 6/7A |
| `1810–1813` | `078C` | R | LETA counters 0–3 |
| `1830–183F` | `0780` | RW | POKEY 2, right speaker. `ALLPOT` is DIP bank 5/6A |
| `1840` | `078F` | R | Coins and handshakes |
| `1850–1851` | `078E` | RW | YM2151 |
| `1860` | `078F` | R | Command |
| `1870` | `0781` | W | Speech data latch |
| `1872`, `1873` | `0780` | W | Speech `/WS` low at the odd address, high at the even address |
| `1874` | `0781` | W | Response |
| `1876` | `0781` | W | Coin counters, bits 1–0 |
| `1878` | `0781` | W | Clear the periodic interrupt |
| `187A` | `0781` | W | Mixer levels |
| `187C` | `0781` | W | Lamps (bits 3–2), LETA resolution (bit 4), speech clock (bit 5) |
| `187E` | `0781` | W | Sound enable, bit 0 |
| `4000–FFFF` | | R | ROM, 48 KiB |

The speech strobe polarity follows from MAME: the strobe level is one minus address bit 0 [B 703–709].
So a write to `1873` drives `/WS` low.

### 5.2 Interrupts and handshakes

- A pending command holds NMI. The read at `1860` releases it.
- IRQ comes at 20 MHz / 81,920, which is 244.14 Hz, and holds until `1878`. MAME marks the source as
  periodic. The real source may be the line counter (U-6543).
- The port at `1840` has command pending (bit 0), response pending (bit 1), speech ready (bit 2, active
  low), self-test (bit 4) and three coin contacts (bits 5–7). Coins and self-test are active low.

| Bit | *Paperboy*, *720* | *Super Sprint* | *Championship Sprint* | *APB* |
|---:|---|---|---|---|
| 5 | Coin 3 | Coin 1 | | Service |
| 6 | Coin 1 | Coin 2 | Coin 1 | Coin 1 |
| 7 | Coin 2 | Coin 3 | Coin 2 | Coin 2 |

### 5.3 Reset

Bit 0 of `15A0` holds the 6502 in reset. Releasing or asserting it also clears the sound enable, the
coin counters and the latch at `187C` [B 269–284]. A 0-to-1 change of `187E` starts the YM2151, clears the
speech chip and selects the lowest mixer levels. On the board, a disabled sound section leaves the speech
chip reading ones instead of resetting it. MAME and we use a reset.

### 5.4 Mixer

Each group of bits at `187A` switches resistors to ground at the centre of a divider, active low. With
`Rb` as the parallel value of the selected resistors, the gain is `Rb / (50k + Rb)`, or 1 with none
selected [B 389–620].

| Source | Resistors |
|---|---|
| YM2151, both speakers | bit 0: 100k, bit 1: 47k, bit 2: 22k |
| POKEY 1 left, POKEY 2 right | bit 3: 47k, bit 4: 22k |
| TMS5220C, both speakers | bit 5: 100k, bit 6: 47k, bit 7: 22k |

The relative weights before this stage are 0.60 for the YM2151, 1.35 for each POKEY and 0.75 for
speech [B 1222–1251]. The circuit notes in MAME describe clipping stages that MAME itself leaves out
(U-6547).

## 6. Video

Single-source [V 19–265], [M 375–520], [B 1130–1175] in the whole section.

### 6.1 Raster

512 x 384 visible dots in 640 x 416. The cabinet of *APB* turns the picture by 90 degrees counterclockwise.

### 6.2 Layers

| Layer | Map | Cell | Pens | Palette words |
|---|---|---|---|---|
| Playfield | 128 x 64 | 8 x 8, 4 bits | 8 sets of 16 | 128–255 |
| Motion objects | 256 entries | 16 x 16 cells, 4 bits | 4 sets of 16 | 0–63 |
| Alphanumerics | 64 x 48, fixed | 8 x 8, 2 bits | 8 sets of 4 | 64–95 |

Playfield word: bits 15–14 priority (inverted), 13–11 colour set, 10 selects one of two bank registers,
9–0 tile. The tile code is the four bits of the chosen bank register followed by those ten bits.

Alphanumeric word: bits 15–13 colour set, 9–0 tile. Pen 0 is transparent.

### 6.3 Scroll registers

- `1700`: bits 15–6 horizontal scroll, bits 3–0 playfield bank 0. A new value shows from the next line.
- `1780`: bits 14–6 vertical scroll, bits 3–0 playfield bank 1. With bit 4 clear the write restarts the
  vertical counter now: the value is for the line being drawn. With bit 4 set the value waits for the
  top of the picture.

Playfield banks take effect at once. The exact dot is unknown (U-6544).

### 6.4 Motion objects

Each entry has four words. The list starts at entry 0 and follows the link field. It ends when it reaches
an entry that it has already drawn.

| Word | Bits | Meaning |
|---:|---|---|
| 0 | 14–6 | Vertical position. The top line is minus this value minus the height |
| 0 | 2–0 | Tile code bits 13–11 |
| 1 | 15 | Hold: take the horizontal position of the last entry plus 16 |
| 1 | 14 | Horizontal flip |
| 1 | 13–11 | Height in cells, minus one |
| 1 | 10–0 | Tile code bits 10–0 |
| 2 | 15–6 | Horizontal position |
| 3 | 15–14 | Priority |
| 3 | 13–12 | Colour set |
| 3 | 10–3 | Next entry |

Pen 15 is transparent. Horizontal positions wrap at 1,024 and vertical positions at 512. A later entry
covers an earlier one. The cells of a tall object use consecutive codes downwards.

MAME draws the list every 64 lines and each time the link of entry 0 changes. The board must build one
line at a time from the list, but how many cells fit in a line is unknown (U-6545).

### 6.5 Priority

Add the priority of the object pixel to the priority of the playfield cell. If bit 1 of the sum is set,
the object shows only where the playfield pen is below 8. If it is clear, the object shows. The
alphanumerics cover both.

### 6.6 Palette

Each word is red (15–12), green (11–8), blue (7–4) and intensity (3–0). The intensity selects a sum of
four resistor weights (78, 37, 17 and 9) over a base of 115, and intensity 0 is black. The result
multiplies a colour step between 0 and 15, whose top two pairs of steps are equal [V 158–179]. The levels
are U-6546.

## 7. Controls

| Game | ADC (main CPU) | LETA (sound CPU) |
|---|---|---|
| *Paperboy* | 0: yoke horizontal, 1: yoke vertical. `10..F0`, centre `80` | |
| *720* | | 0: centre disc, 2 teeth. 1: rotation disc, 72 teeth |
| *Super Sprint* | 0–2: pedals. `FF` released, `C0` pressed | 0–2: wheels |
| *Championship Sprint* | 0–1: pedals | 0–1: wheels |
| *APB* | 1: pedal | 0: wheel |

Single-source [B 347–471, 808–1118]. An unused ADC or LETA input reads `FF`.

**Calibration in the program.** *Paperboy* and *APB* do not trust the travel of a potentiometer. They keep
the lowest and the highest value that they have read from each channel, and they scale a new value between
those two. *Paperboy* also moves both limits towards each other by one from time to time, so that they
follow an old part. After a start, the centre of the yoke therefore counts as the centre only when each
axis has been to both ends once, and the *APB* pedal works only after it has been up once. A player does
this without a thought; a script must do it. Confidence: high (program of the sets in our corpus and play
on our board).

**Wheels.** The Sprint wheels and the *APB* wheel turn without an end and have no centre. The board sees a
free 8-bit count. The program takes the difference between two reads, so only the speed of the wheel
matters. MAME counts one step for four units of its dial.

**720 stick.** The handle turns around a circle. One turn is 144 counts of the rotation disc. The centre
disc gives two counts on each side of the top position, and the program uses them to find the absolute
angle again. A host stick that reports an angle can drive both counters: the rotation counter follows the
angle and the centre counter moves when the angle crosses counts 2, 3, 141 and 142.

The inputs of `top-host-api` have no free-turning control yet. The plan adds one ([plan §6](plan.md#6-host-controls)).
CPS-2 has the same gap ([U-5670](../../unknowns/U-5670-cps2-panels.md)).

## 8. EEPROM

The 512-byte part is on the sound bus. MAME fits each game with a default image. *720* does not start
without it, because its two processors then lose each other during start-up [B 1265–1267]. MAME reports that a
faster 6502 also avoids this, so the cause is a race that a correct model may or may not show (U-6548).

## 9. Timing model

The T-11 runs one instruction at a time. The 6502 runs one bus cycle at a time. The board always runs the
processor that is further behind, so the order of accesses through the latches is exact to one T-11
instruction. This needs no tuned interleave. MAME needs a tight one: revision 3 of *APB* fails its self-test
if the sound processor answers more than 100 microseconds late [B 1214–1216].

Video memory is shared with the display. The T-11 has a `READY` input that can lengthen a bus cycle.
Nothing we have says whether the board uses it (U-6542).

## 10. Unknowns

| Record | Question |
|---|---|
| [U-6540](../../unknowns/U-6540-t11-interrupt-entry.md) | Clocks that the T-11 takes to enter an interrupt and to run `RTT` |
| [U-6541](../../unknowns/U-6541-atarisy2-slapstic-wiring.md) | Slapstic select and address wiring, and its loss of state |
| [U-6542](../../unknowns/U-6542-atarisy2-ready-slips.md) | Wait states on video memory |
| [U-6543](../../unknowns/U-6543-atarisy2-sound-irq.md) | Source and phase of the periodic 6502 interrupt |
| [U-6544](../../unknowns/U-6544-atarisy2-scroll-latch.md) | When scroll and bank writes take effect |
| [U-6545](../../unknowns/U-6545-atarisy2-motion-objects.md) | Motion object line limit and when the list is read |
| [U-6546](../../unknowns/U-6546-atarisy2-palette-levels.md) | Output level of each colour and intensity step |
| [U-6547](../../unknowns/U-6547-atarisy2-mixer.md) | Absolute mixing levels, filters and clipping |
| [U-6548](../../unknowns/U-6548-720-empty-eeprom.md) | Start of *720* with an empty EEPROM |
| [U-6549](../../unknowns/U-6549-atarisy2-leta.md) | LETA resolution bit and count rate of each wheel |
| [U-6550](../../unknowns/U-6550-tms5220-handshake.md) | TMS5220C `READY` timing and the first frame of Speak External |

## References

- **[B]** MAME contributors, [`7b4d4c14e943847628522d5b9ea053600ac4faf1`](https://github.com/mamedev/mame/commit/7b4d4c14e943847628522d5b9ea053600ac4faf1)
  (release 0.284), `src/mame/atari/atarisy2.cpp`. Memory maps, interrupts, inputs, mixer notes, ROM sets.
- **[V]** Same revision, `src/mame/atari/atarisy2_v.cpp`. Scroll registers, layers, priority, palette.
- **[M]** Same revision, `src/mame/atari/atarimo.cpp` and `atarimo.h`, with the field layout at [V 43–76].
- **[SL]** Same revision, `src/mame/atari/slapstic.cpp` and `slapstic.h`.
- **[T]** Same revision, `src/devices/cpu/t11/`.
- **[TMS]** Same revision, `src/devices/sound/tms5220.cpp` and `tms5110r.hxx`.
- **[U]** Digital Equipment Corporation, *DCT11-AA User's Guide*, EK-DCT11-UG,
  [bitsavers](http://bitsavers.trailing-edge.com/pdf/dec/pdp11/t11/T11_UsersMan.pdf).
- **[S]** Digital Equipment Corporation, *DC310 (T-11) Engineering Specification*, revision E, March 1982,
  [bitsavers](http://bitsavers.trailing-edge.com/pdf/dec/pdp11/t11/T11_Engineering_Specification_Rev_E_Mar82.pdf).
