<!-- SPDX-License-Identifier: MPL-2.0 -->
# Konami Frogger, two-Z80 board (1981)

The [board specification](../../../crates/top-arcade-frogger/src/lib.rs) defines
the executable contract. This note distinguishes schematic evidence from
set identification and model choices. No commercial media are needed.

## Evidence

1. [Gremlin/Sega drawings](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Frogger%20Schematics.pdf),
   printed pp. 86–87 (834-0069, 834-0068), 89 (834-0074) and 90–92
   (834-0085 sheets 1–3). Official for the depicted nets. These are
   different assemblies. In particular the 8255 pair is on p. 86, not the
   alternative CPU circuit on p. 92. A set's name cannot identify its PCB.
2. [MAME hardware and media evidence](https://github.com/mamedev/mame/tree/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/galaxian),
   revision `ec9abd86c6c9029f67e9cf4908ef5426b78d3eab`. References below
   are relative to `src/mame/galaxian/`. Single-source wherever the drawings
   leave the specific set or timing uncertain.
3. Zilog *Z80 CPU User Manual*, UM008011-0816, pp. 5–17, CPU Timing and
   Interrupt Response. Intel *Peripheral Design Handbook* (1979),
   [8255A](https://bitsavers.trailing-edge.com/components/intel/_dataBooks/1979_Intel_Peripheral_Design_Handbook.pdf#page=60),
   Mode Selection, Bit Set/Reset and Mode 0. General Instrument
   *AY-3-8910/8912 Programmable Sound Generator Data Manual*, bus control,
   register 7 and I/O registers 14–15. Official for chip operation.

## Time and buses

The 18.432 MHz source feeds the horizontal chain at 6.144 MHz and the
main CPU at 3.072 MHz. A 384 × 264 period lasts 16.5 ms (2000/33 Hz).
Display H=0..255, V=16..239. The 74LS74 interrupt latch asserts on VBlank
entry when enabled. Clearing enable releases it. Count eight blanking edges
without a watchdog read before reset. [1] pp. 87,90–92 and [2]
`galaxian.h:32-56`, `galaxian.cpp:762-786,7484-7503` (eight edges single-source).
Use 14,318,180 Hz / 8 = 1,789,772.5 Hz for both sound devices. This is
the requested nominal rate. Y1 on p. 89 says 14.318 MHz and [2] uses
14,318,181 Hz. Phase and reset are [U-5800](../../unknowns/U-5800-frogger-reset.md).

| CPU | Addresses (hex) | Function |
|---|---|---|
| Main | 0000–3fff, 8000–87ff, 8800–8fff | Program, work RAM, watchdog read |
| Main | a800–afff, b000–b7ff | 1 KiB tile RAM, 256 bytes object RAM, repeated |
| Main | b800–bfff | A4..2 select D0 outputs 2 NMI, 3 Y flip, 4 X flip, 6/7 meters |
| Main | c000–ffff | A12 selects sound PPI, A13 cabinet PPI, A2..1 select A/B/C/control |
| Sound | 0000–1fff, 4000–5fff, 6000–7fff | Program, repeated 1 KiB RAM, filter address latch. Ignore A15 |
| Sound I/O | A6, A7 | AY data read/write, address write. Data wins on overlap |

[1] pp. 86–87 and [2] `galaxian.cpp:1142-1185,2416-2429,2878-2889,7525-7561,8054-8061`.
Dxxx and Exxx select one PPI each. Fxxx writes both and reads their AND.
For active-low contacts PA7,6,5,4,2,0 carry coins 1/2, left/right, service,
second up. PB7,6,5,4 carry starts 1/2 and second left/right. PC6,4,0 carry
down, up and second down. Raw DIP bits 0..1 drive PB0..1 and 2..4 drive
PC1..3. Upper bits are retained for identity. [1] p. 86, [2]
`galaxian.cpp:5228-5268` (logical switch packing is local).

## Sound

The output PPI drives AY port A. PB3 falling sets the sound interrupt
until the Z80 acknowledges it. PB4 high mutes the amplifier. Count
sound T-states in two groups of 2560. Port B7 distinguishes the second
group. Within either group B6, B3 and B4 follow count bits 11, 10 and 8.
B5, B2 and B1 read high. The other bit reads low. This follows the
393/93/90 divider outputs on [1] pp. 86,89 and the strapped-pin assumption
in [2] `galaxian.cpp:855-926,1180-1185` (single-source for unused pins).
A6..11 select 220 nF and 47 nF independently for channels A, B and C.
See [U-5814](../../unknowns/U-5814-frogger-mix.md) for analog approximations.

## Video and socket wiring

Object offsets 00–3f pair a vertical offset and a color per horizontal
character. Exchange the offset nibbles before adding V. Offsets 40–5f
hold eight four-byte objects. Exchange the Y nibbles there too. Color
input 0 drives group bit 2 and inputs 1,2 drive bits 0,1. CPU readback
is unchanged. Each plane stores eight scanline bytes per tile, MSB first.
Each sprite consumes a two-by-two group of consecutive tiles. Prioritize
the lowest numbered opaque sprite over tile ink over background.
Transparent background is blue below H=128 in counter order and black
otherwise. X flip reverses this. PROM D0..2 and D3..5 feed 1 kΩ, 470 Ω,
220 Ω branches. D6..7 feed 470 Ω and 220 Ω. [1] pp. 89–91, [2]
`galaxian.cpp:7391-7412`, `galaxian.h:429`,
`galaxian_v.cpp:238-268,514-535,555-620,959-985,1076-1081,1275-1284`.
See [U-5807](../../unknowns/U-5807-frogger-video.md) for offsets and levels.

The inventory comparison uses [2] `galaxian.cpp:14096-14153,17007-17009`.
CRC32 values below identify sockets in increasing address order. Main
sockets are 4096 bytes each. Sound and pattern sockets are 2048 bytes each.

| Set | Main | Sound | Patterns | 32-byte PROM |
|---|---|---|---|---|
| frogger | 597696d6 b6e6fcc3 aca22ae0 | e8ab0256 7380a48f 31d7eb27 | 05f7d883 f524ee30 | 413703bf |
| froggers1 | 597696d6 b6e6fcc3 ed866bab | e8ab0256 7380a48f 31d7eb27 | 05f7d883 f524ee30 | 413703bf |
| froggers2 | efab0c79 aeca9c13 dd251066 bf293a02 | e8ab0256 7380a48f 31d7eb27 | 05f7d883 f524ee30 | 413703bf |

SHA-1 also agrees for all common sockets. For all three sets exchange D0
and D1 on sound 0000–07ff and patterns 0800–0fff only. Single-source
[2] `galaxian.cpp:8685-8711,9515-9524,17007-17009`. The schematic collection
does not authenticate each set's socket population. Do not extend the rule
to conversions. The reference's clockwise quarter-turn puts low H at
the top. Host orientation must preserve this after cabinet rotation.

## Driver and verification

The [driver](../../../crates/top-machine-arcade/src/drivers/frogger.rs)
registers these sets under board ID 3. A cabinet presents the 256 × 224
scan in portrait as 224 × 256. Each 101376-dot frame produces 792 mono
samples duplicated to both outputs at 48 kHz. The raw DIP byte defaults
to zero as a project setting. There is no battery image.

The separate `frogger_diag` set exercises the same loader and machine.
Its two synthetic Z80 programs pet the watchdog and sustain a single
AY test tone. Empty graphics leave the blue and black split visible.
The [headless test](../../../apps/top-app/tests/arcade_headless.rs) constructs
the members, loads their folder through `topemu --mcp`, inserts a coin,
steps frames and checks the screenshot dimensions and audio. No reference
game data are required for any of the tests.
