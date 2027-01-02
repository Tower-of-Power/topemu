<!-- SPDX-License-Identifier: MPL-2.0 -->
# Irem M52 and its relatives (1982–1988)

Six games on four closely related Z80 boards that share one sound board design: Moon Patrol and
Alpha One (M52), 10-Yard Fight (M58), Tropical Angel (M57), Traverse USA and Shot Rider. The
[plan](plan.md) gives the order of work. This note records what is known in our own words. The
executable contract moves to the module headers of each crate as it is implemented.

## Evidence

1. [MAME 0.289](https://github.com/mamedev/mame/tree/f34f02505e32c1993c6a782b6814232cbfc74e36/src/mame/irem),
   revision `f34f02505e32c1993c6a782b6814232cbfc74e36`. Board files are relative to
   `src/mame/irem/`. Single-source for everything below unless a second source is named. Its
   comments say that the M57 Z80 clock was read on a board, that the raster comes from schematics
   and that a Moon Patrol board measured 56.75 Hz.
2. OKI *MSM5205 ADPCM Speech Synthesis LSI* data sheet: clock divider, VCK, capture and the 10-bit
   converter. Official, cited through `src/devices/sound/msm5205.cpp` of [1]; the sheet itself was
   not read for this note.
3. Our own [6801 core](../../../crates/top-m6801/src/lib.rs),
   [AY core](../../../crates/top-ay/src/lib.rs) and the
   [ADPCM decoder comparison](../shared-audio-decoders.md).

No schematic was read directly. Claims that rest on [1] alone are therefore single-source.

## Common part

| Item | Value | Source |
|---|---|---|
| Crystal | 18.432 MHz; pixels at /3 = 6.144 MHz | `m52.cpp:945`, `m57.cpp:534`, `m58.cpp:543`, `travrusa.cpp:701` |
| Main CPU | Z80 at /6 = 3.072 MHz, one T-state every two pixels. Shot Rider is configured at 6 MHz as a guess ([U-6581](../../unknowns/U-6581-shot-rider-cpu-clock.md)) | same, `travrusa.cpp:724` |
| Raster | 384 × 282 pixels: 56.74 Hz, 54 144 T-states per frame | same |
| Interrupt | VBlank entry pulls INT. M52, M57 and M58 hold it until the acknowledge cycle. Traverse USA holds the level for all of VBlank | same |
| Inputs | D000 system, D001 player 1, D002 player 2, D003 and D004 DIP banks. All active low | `m52.cpp:616`, `m57.cpp:373`, `m58.cpp:378`, `travrusa.cpp:445` |
| Outputs | D000 sound command. D001: bit 0 flip (exclusive-or with the flip DIP), bits 1 and 5 coin meters | same |
| Coin | The program needs the coin contact closed for about 19 frames | input comments of each file |

System byte: bit 0 start 1, bit 1 start 2, bit 2 service coin, bit 3 coin 1. Player byte: bits 0–3
right, left, down, up; bit 5 button 2; bit 7 button 1. Coin 2 is bit 4 of the player 2 byte. Shot
Rider has coin 2 on system bit 7 and another cocktail layout (`travrusa.cpp:586`). Traverse USA
calls bit 5 its first button (`travrusa.cpp:473`).

| Board | Visible H | Visible V | Program | Video memory | Sprites | Work RAM |
|---|---|---|---|---|---|---|
| M52 | 136..375 | 22..273 (Alpha One 16..271) | 0000–3fff (Alpha One to 6fff) | 8000–83ff codes, 8400–87ff colours | c800–c8ff, write only (Alpha One to c9ff) | e000–e7ff (Alpha One to efff) |
| M58 | 0..255 | 42..265 | 0000–5fff | 8000–8fff pairs, 9000–9fff panel | c820–c87f | e000–efff |
| M57 | 8..247 | 8..247 | 0000–7fff | 8000–87ff pairs, 9000–91ff scroll | c820–c8ff, write only | e000–e7ff |
| Traverse USA | 8..247 | 0..255 | 0000–7fff | 8000–8fff pairs | c800–c9ff, write only | e000–efff |

A sprite is four bytes: vertical position, attribute (bit 7 flip Y, bit 6 flip X, low bits colour),
code, horizontal position. A colour table of 256 four-bit entries maps sprite pixels to 16 colours.
The resistor networks are 1 kΩ, 470 Ω, 220 Ω for three-bit and 470 Ω, 220 Ω for two-bit channels.

## M52: Moon Patrol, Alpha One

- **Text.** 32 × 32 cells of 8 × 8, two bits per pixel. Colour bit 7 extends the code. Cell rows
  0–6 hide what is behind them. Only the last quarter of the screen scrolls on Moon Patrol; on Alpha
  One the first quarter is fixed and the others scroll (`m52.cpp:264,295,314,336,351`).
- **Landscape.** Three 256-pixel strips of two bits per pixel, 64 lines tall, repeat horizontally.
  Two scroll pairs exist: the mountains use the second, hills and city share the first. Control bit
  5 hides everything, bit 4 the mountains; bit 1 clear shows the hills, otherwise bit 2 clear shows
  the city. Below the strip its last colour continues down for 128 lines, except on Alpha One
  (`m52.cpp:425,460,579,863-910`).
- **Alpha One.** The source infers the changes of this board from the program
  ([U-6583](../../unknowns/U-6583-alpha-one-board.md), `m52.cpp:314-368,972-979`).
- **Ports.** A7..5 decode the writes: 00 text scroll, 40 and 60 first strip X and Y, 80 and a0 second
  strip X and Y, c0 control (`m52.cpp:650`).
- **Sprites.** 16 × 16. Groups of 64 bytes are drawn in ascending order, each from its last entry to
  its first. The reference knows that the board assigns halves of the list to halves of the screen,
  but leaves that off ([U-6585](../../unknowns/U-6585-irem-sprite-limits.md), `m52.cpp:524,579`).
- **Read at 8800–8fff.** Returns a value computed from the first strip's X register: the number of
  ones in bits 0–6, exclusive-or bit 7 ([U-6582](../../unknowns/U-6582-m52-scroll-check.md),
  `m52.cpp:396`).
- **Colour.** 512 text entries, 32 landscape entries, 32 sprite entries and the sprite table. Sprite
  channels have an extra 470 Ω pull-down. Sprite colour 0 fills the screen first (`m52.cpp:164,226`).

## M58: 10-Yard Fight

- **Field.** 64 × 32 cells of 8 × 8 at three bits, two bytes per cell: code, then attribute (bits
  7–6 code high, bit 5 flip X, bits 4–0 colour). The right half of the map follows the left half in
  memory. A000 and A200 give scroll X, A400 scroll Y, for the whole screen (`m58.cpp:206-240,360`).
- **Sprites.** Pairs of 16 × 16 stacked vertically: the second tile is 64 codes later, and flip Y
  exchanges the two. Attribute bit 5 selects the bank. Code bit 6 is ignored (`m58.cpp:274`).
- **Side panel.** 9000–9fff is a bitmap of two bits per pixel, 16 bytes per line of which 12 show:
  48 pixels at the right edge with their own palette, one group of four colours for each four lines.
  A800 non-zero hides it ([U-6588](../../unknowns/U-6588-m58-side-panel.md), `m58.cpp:183,333`).
- **Flip.** The source moves the field and the panel by some pixels when the picture is flipped
  ([U-6589](../../unknowns/U-6589-m58-flip-offsets.md), `m58.cpp:333`).
- Two US sets need the 16 sprite colours in reverse order (`m58.cpp:707,741`).
- Two Vs. sets test bit 4 of D001, which has no contact, and expect 0 (`m58.cpp:503-506`).

## M57: Tropical Angel

- **Sea.** 32 × 32 cells of 8 × 8 at three bits, two bytes per cell: attribute (bits 7–6 code high,
  5 flip X, 4 flip Y, 3–0 colour), then code. Lines 0–63 are fixed and 64–127 share byte 40 of the
  scroll memory, wrapping at 256. From line 128 each line has a signed 16-bit offset, low bytes in
  9000–90ff and high bytes in 9100–91ff. There the line does not wrap: past either edge the edge
  pixel repeats ([U-6586](../../unknowns/U-6586-m57-line-scroll-edges.md), `m57.cpp:212,273`).
- **Sprites.** 16 × 32, three bits. Attribute bit 5 and code bit 7 select one of four banks of 64.
  The table output is inverted before it selects the colour. A pixel whose table result is the last
  colour is transparent (`m57.cpp:137,316,507`).

## Traverse USA and Shot Rider

- **Road.** 64 × 32 cells of 8 × 8 at three bits: code, then attribute (bits 7–6 code high, 5 flip
  X, 4 flip Y, 3–0 colour). 9000 and A000 hold a nine-bit scroll for the first 192 lines. The last
  64 lines do not scroll (`travrusa.cpp:294,316,396`).
  The axes of the two flip bits were first written here the other way round. The helper that the
  reference uses takes bit 1 of its argument as X and bit 0 as Y (`src/emu/tilemap.h:813`), and it
  gets attribute bits 5–4. The pictures agree: with the axes exchanged, the left edge of the road,
  the Shot Rider logo and the Tropical Angel title differ from the reference (confidence: high).
- **Priority.** Pens 6 and 7 of colour 15 cover sprites, which gives the tunnels. All else is behind
  them ([U-6587](../../unknowns/U-6587-travrusa-tunnel-priority.md)). Sprites only show on the first
  192 lines and pen 0 is transparent (`travrusa.cpp:316,337,373`).
- **Sets.** Two sets have a scrambled first program ROM. `motorace` permutes address and data
  lines. `shtridera` exchanges D3 with D4 and D5 with D6. `shtriderb` has no scrambling, but reads
  port 11 and expects 88 under the mask A8 (`travrusa.cpp:430,981,995`).
- Shot Rider has another sprite tile order and its colour PROM split in two (`travrusa.cpp:217,670`).
  Monitors stand vertically; Shot Rider also mirrors the picture.

## Sound board

| Item | Small board (M52, M57, Traverse USA) | Large board (M58) |
|---|---|---|
| CPU | MC6803 on a 3.579545 MHz crystal, 894 886 Hz bus | same |
| Tone | two AY-3-8910 at 894 886 Hz | same |
| Speech | one MSM5205 at 384 kHz | two; the second takes VCK from the first |
| 0000–0fff (large 0000–1fff), write | ADPCM data. A0 selects chip 1, A1 chip 2 | same |
| 1000–1fff (large 2000–3fff), write | interrupt acknowledge | same |
| ROM | 2000–7fff with A15 ignored | 4000–ffff |

Sources: `irem.cpp:84-240,360-376,466-540`.

- A command with bit 7 clear stores seven bits and asserts the CPU's IRQ1. A command with bit 7 set
  only changes the latch. The acknowledge write releases IRQ1 only when the latch has bit 7 set, so
  the main program ends each command by sending it again with that bit. Reset also asserts IRQ1.
- Port 1 is the AY data bus. On port 2, bit 0 falling performs the write, bit 2 selects address or
  data, bits 3 and 4 select the two AY chips.
- AY 45M port A reads the command latch. Its port B drives the MSM5205 resets (bits 0 and 1) and the
  divider and width pins (bits 2–4).
- AY 45L port A triggers four analogue drums on the later M62 board. Here nothing listens
  ([U-6591](../../unknowns/U-6591-irem-sound-analogue.md)).
- VCK of the first MSM5205 drives the CPU's NMI, inverted: one sample nibble for each interrupt.
- The MSM5205 divides its clock by 96, 48 or 64, giving 4, 8 or 6 kHz. It takes the nibble shortly
  after VCK falls. The accumulator saturates at twelve bits and the converter shows ten of them.
  The PC Engine CD decoder in `top-pce` wraps instead
  ([U-6590](../../unknowns/U-6590-msm5205-accumulator.md)).

## Media

Set contents are identified by CRC32 and SHA-1 in the ROM definitions of [1]: `m52.cpp:989-1175`,
`m57.cpp:562-620`, `m58.cpp:571-773`, `travrusa.cpp:755-978`. Each driver will carry the hashes of the
sets it registers. Nothing else from the media enters the repository.
