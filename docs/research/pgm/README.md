<!-- SPDX-License-Identifier: MPL-2.0 -->
# IGS PGM (PolyGame Master) hardware study

2026-12-29 · First generation · Arcade · [Implementation plan and set matrix](plan.md)

## 1. Scope and evidence

The reference cabinet has a NO-0133-2 motherboard and replaceable cartridge.
A second class of boards integrates the game and motherboard logic on one PCB.
Begin with the physical board, revision and region when identifying a game.
A program title alone cannot select the reset vector source, clock or ARM
interface. PGM2 moves the main program to an IGS036 (ARMv5T, likely ARM9).
It is a separate generation outside this contract. [D:4–29,107–193,5597–5744, G2:4–19]

Citations use the [source keys](#references) and one-based lines. **Every
hardware claim below defaults to `single-source`**, including the rows under
a cited table heading and arithmetic derived from the given clocks. Reports,
software and FPGA models share research [T:1068–1077, M:53–68]. Agreement
alone gives little independent confirmation. `hw-measured` below applies
only to the cited analyser observations. `unknown` identifies questions
for hardware, with ledger numbers. No new board measurements here.

Following [clean room](../../process/CLEAN-ROOM.md), the proposed PGM baseline
is the pinned MAME board model where no better observation exists. Prefer
recorded signals for their measured cases, then specific board test reports
for details the model approximates. Keep differences reproducible. These
are local research decisions pending implementation. No game data is part
of this specification.

## 2. Motherboard and clocks

[D:107–193,452–519, T:12–53,391–398,903–1066]

| Domain | Input and derivation | Connection |
|---|---|---|
| MC68HC000FN20 | 20 MHz | 24 address bits, 16 data bits, big endian. Owns cabinet, program and video accesses |
| IGS023 | 50 MHz, one pixel per five clocks | Fetches T tiles and A/B objects independently of CPU program reads |
| IGS026 pair | Board glue | Address decoding, sound bus control and cabinet I/O |
| ICS2115 WaveFront | 33.8688 MHz | Reads M samples, drives serial stereo DAC |
| Z80 | 33.8688 MHz / 4 = 8.4672 MHz (often rounded to 8.468) | Executes entirely from uploaded RAM |
| V3021 | 32.768 kHz crystal | Serial calendar and backup domain |
| Optional cartridge processor | Board dependent, see section 7 | Local firmware, RAM, external bus on some revisions |

Raster totals are **640 × 264** at 10 MHz. Use visible-origin coordinates
x = 0…447, y = 0…223. Preserve the 448 × 224 buffer and present the cabinet
at 4:3. Each line takes 64 µs or 1,280 main clocks. A frame takes 168,960
dots, 337,920 main clocks or 16.896 ms (15,625 / 264 ≈ 59.185606 Hz).
The ratio also fits a dot clock derived from the main clock divided by two.
These rates alone do not identify oscillator phase at reset. [D:452–519,
T:391–398, L:1–29]

### 2.1 Interrupts and stalls

[V:232–281,812–829, FV:429–487, P:529–555, T:166–181]

- IRQ6 rises at the start of vertical blank (line 224) if enabled. IRQ4
  comes from a free-running divider with a period of **62 horizontal
  syncs**, 3.968 ms. It keeps counting through blank and while disabled.
  Thus the phase advances by 16 lines modulo 62 each frame. Expect four
  or five opportunities per frame. No raster compare register is required.
- Reset disables both. Control word `B0E000` gates IRQ4 with D2 and IRQ6
  with D3. Clearing a gate acknowledges its pending level. Software sets
  it again to arm the next event. CPU interrupt acknowledge selects the
  highest active autovector (vector offsets `70` and `78` hex). Track
  device levels separately from CPU masking.
- Sound has its own Z80 INT and NMI. The documented cart notifications
  target ARM FIQ or a polled mailbox. No common sound or protection IPL
  on the 68000 appears in the base map [D:228–359, A1:80–172, A2:49–156,
  A3:60–156].
- Older MAME placed IRQ4 at line zero [D0:455–496]. FBNeo schedules
  interrupts at slices 218 and 224 of 262 and cites Dragon World II
  [F:75–79,847,1160–1177]. Use the continuous divider. `700006` has
  competing acknowledge and watchdog interpretations [T:55–73,166–172,
  D:324–329]. Its function and reset phase remain **unknown** (U-5940).
- Sprite DMA can hold the CPU. IGS023 RAM contention stretches individual
  accesses (section 4). Z80 bus grant has a separate handshake (section 3). Fixed ROM,
  SRAM and peripheral wait counts and undriven lane values remain
  **unknown** (U-5941). A frame budget alone cannot reproduce those waits.

### 2.2 Main bus contract

Hex byte addresses, inclusive ends. Even byte on the upper lane, odd on
the lower. The last column gives candidate ignored address bits from the
programmer report. Decode populated cart selects before applying aliases.
[D:324–359,535–558, T:55–137,204–214,292–340]

| Address | Target | Mirror mask or qualification |
|---|---|---|
| `000000–01FFFF` | 128 KiB BIOS, boot vectors | `0E0000`. D reserves a full MiB |
| `100000–3FFFFF` | Usual P aperture | Changes with cartridge. Add-ons can occupy space through `7FFFFF` and in `D00000–FFFFFF` |
| `700006–700007` | Observed write | U-5940 |
| `800000–81FFFF` | 128 KiB battery-backed work SRAM | `0E0000` |
| `900000–907FFF` | Video RAM | `0F8000` |
| `A00000–A01FFF` | Palette aperture | `0FE000`. D implements through `A013FF` |
| `B00000–B0FFFF` | IGS023 registers and buffers | `0F0000` |
| `C00000–C0000F` | Sound latches, RTC, reset and bus request | `0E7FF0` |
| `C08000–C08007` | Players, system, DIP and counters | `0E7FF8` |
| `C10000–C1FFFF` | Sound CPU memory | `0E0000` |

With an empty slot T reports BIOS repeats across the first 8 MiB and
a test menu. With a normal cart the BIOS looks for its header at
`100000` and initialization pointer at offset `23A`. Preserve guest vector
dispatch. The first `A00` bytes of work SRAM hold the dense sprite list.
BIOS reservations extend through `8037FF`. They are software conventions.
Persist **all** 128 KiB across power cycles. D initializes empty storage
to zero and some PCB sets have factory data. A seed applies to first use
only. A NiCd battery and SW3 clear/reset control are present. Physical
erase extent and alias boundaries need verification (U-5941).
[T:55–129, D:107–193,324–359,452–519,5346–5372]

### 2.3 Cabinet and calendar

[D:107–193,220–225,366–447,5791, T:204–290, O:46–84]

The JAMMA edge serves players 1 and 2. The 34-pin expansion connects
players 3 and 4 or another cabinet. Sample active-low contacts on reads.

| Word | Read, in increasing bit order | Write |
|---|---|---|
| `C08000` | P1 low byte, P2 high. Each has Start, Up, Down, Left, Right, A, B, C | — |
| `C08002` | P3 low, P4 high in the same format | — |
| `C08004` | D0–3 coin 1–4, D4–5 test/service 1–2, D6–7 test/service 3–4, D8–11 button D per player | — |
| `C08006` | D0–7 test, music, voice, free play, stop, two unused, debug/QC | D0–3 coin meter lines, count rising edges |

SW1 gives test access, SW2 is the eight-switch bank. Start with D's raw
bits for enabled options (low for test/free play/stop/debug, high for
music/voice). Preserve raw reads for diagnostics including the P1 A+B
boot check. T differs on polarity and suggests a reset input on D12.
Region can come from board straps or firmware. It is not a universal DIP.
Dragon World II uses the normal panel in D. No scanned mahjong matrix
was established for this connector. Cabinet variants need wiring evidence
before adding keys (U-5942).

At `C00007` a low-byte access clocks one serial bit on D0. Send a four-bit
register number least significant bit first. For an ordinary register,
transfer eight data bits in the same order. Commands F and E finish at
the fourth bit. F snapshots the counters into accessible registers.
E commits writes unless register 0 bit 4 locks them. Register
1 holds change flags. Registers 2–9 cover BCD seconds, minutes, hours,
day of month, month, year, weekday and week. The week value in R is
provisional. Save the command phase, bit count, shift data, snapshot,
live calendar, flags and crystal remainder. Start from an explicit
persistent seed and advance only by emulated time. Verify week numbering,
rollover and backup behaviour separately (U-5943). [D:336, R:52–96,123–132,
155–193,197–268,289–344]

## 3. Sound bus and Z80

[T:292–389, X:87–96,113–151,197–229, D:228–320,334–346,452–455]

There is no fixed Z80 program ROM. Its entire `0000–FFFF` is 64 KiB of
RAM. An upload through `C10000` places the high byte at the even Z80
address and the low byte at the next address. Distinguish reset, ownership
and IRQ state even when the CPU cannot execute.

| 68000 word | Direction and effect | Z80 I/O |
|---|---|---|
| `C00008` | `A659` holds Z80 reset, `5050` releases it and resets the ICS | — |
| `C0000A` | `45D3` requests the bus, `0A0A` returns it | — |
| `C00002` | First bidirectional latch, main write requests NMI | `82xx` |
| `C00004` | Second bidirectional latch | `84xx` |
| `C0000C` | Third bidirectional latch | `81xx` |
| — | WaveFront indirect ports | `8000–8003` |

Reset allows immediate RAM ownership. Otherwise let the Z80 finish its
current machine cycle before BUSAK and suspend it until release. T and X
support retaining word latches with the Z80 exchanging the low byte.
A read of the first latch releases the NMI request (entry `0066`).
The ICS drives level INT (IM 1 entry `0038`). A pending timer survives
a command interrupt. D models odd-byte ports and a pulsed NMI. Test high
lanes, two writes before one read and access before BUSAK (U-5944).

## 4. IGS023 display pipeline

### 4.1 Storage and registers

[V:35–70,113–158,185–201,232–256,733–795,834–856, FV:345–378,
T:131–190,391–465,546–568, D:330–332,452–519]

| Byte address | Function |
|---|---|
| `900000–900FFF` | BG map, 64 × 16 entries, repeated four times up to `903FFF` |
| `904000–905FFF` | TX map, 64 × 32 entries. First half repeats at `906000–906FFF` |
| `907000–907FFF` | Row offsets, first 224 words for the visible lines. T documents only the first 2 KiB |
| `A00000–A013FF` | 16-bit xRGB555, red D14–10, green D9–5, blue D4–0 |
| `B00000–B00FFF` | 256 object slots, 16 bytes each |
| `B01000–B0103F` | 16 zoom patterns of 32 bits, high word first |
| `B02000`, `B03000` | BG Y, X scroll |
| `B04000` | BG scale, horizontal D4–0, vertical D9–5. T reports unity at `0210` |
| `B05000`, `B06000` | TX Y, X scroll |
| `B07000` | Current scanline, read |
| `B0E000` | D0 object transfer, D2/D3 interrupt enables, D10 CPU priority on VRAM, D11/D12/D13 suppress TX/BG/above-BG objects respectively |

Each map is row-major with two words per cell. The first selects a T code.
The second gives palette bank D5–1, X flip D6 and Y flip D7. Read the same
T bus two ways. A 32 × 32 BG tile occupies 640 bytes, 20 per row of packed
five-bit pixels, starting at the low end and crossing word boundaries
[FB:109–135,155–233]. An 8 × 8 TX tile occupies 32 bytes, four per row with
the low nibble to the left. At unity BG scale the source Y is screen Y
plus BG Y modulo 512. Add BG X and the word indexed by **screen Y** to
screen X modulo 2,048. TX wraps on a 512 × 256 plane. T:438 describes a
larger map than T:135. Use V's mirrored page geometry.

Palette indices `000–3FF` are objects, `400–7FF` BG, `800–9FF` TX.
All three have 32 banks. BG pen 31 and TX pen 15 pass the lower pixel.
The backdrop uses `3FF`. A full TX bank array needs 1,024 bytes, hence
the last byte at `A013FF` in D, beyond `A011FF` in T:147 and D0.
Readback of zoom and object memory, scale quantization, unused flags
and effective scroll sample points remain **unknown** (U-5950).

### 4.2 VRAM arbitration

The published PGM analyser run [L:1–29,197–222,253–271,282–306,347–373]
shows **`hw-measured`** line periods near 64 µs, pairs of write strobes
about 40 ns apart (upper then lower byte), stretched address strobes,
a roughly 17.8 µs exclusion interval varying with BG alignment and a
repeating 800 ns access pattern. The probe did not directly establish
the CPU's wait mechanism. The probed DTACK signal asserted about 8 ns
after AS even on stalled cycles, with the CPU clock still running.

Working interpretation (`single-source` [L:347–373, T:139–150]) —
fetch TX during horizontal blank, sample row data around sync and
arbitrate with BG during active display. Divide the repeating window
into eight 100 ns slots. BG normally gets the first four, a waiting CPU
has priority in the last four. A fresh request near the first boundary
(within about 40 ns) can win slot zero. A late second byte may instead
have to wait. L's last analysis refines its earlier fixed-window models.
Use actual request phase and a retained byte subcycle. CPU priority and
visible palette writes can disturb displayed data. Exact collisions,
including reads and forced priority, need paired bus and video captures
(U-5951).

### 4.3 Object refresh and limits

[V:49,650–731,812–829,881–911, D:458–476,509–515, FV:471–487,
FS:525–580, T:166–172,466–496]

At line **220**, dot **511** in visible-origin coordinates, sample D0.
When enabled, hold the main CPU, fetch consecutive words from `800000`
every four IGS023 clocks and release one clock after the last word.
Each five-word group occupies the first five words of an eight-word
slot. Clear W1 D10 and W2 D15 on transfer. End after W4 when its low
15 bits are zero, including `8000`, or after slot 255. A full list costs
5,121 clocks or 102.42 µs, short enough to finish before line 224.
Use buffered objects at blank for the following display. T describes a
rising-edge trigger. The timed enable in V is the provisional contract.
No verified per-line fetch limit follows from the 256-slot capacity
(U-5952).

| Source word | Meaning |
|---|---|
| W0 | Signed X in D10–0, zoom selector D14–11, D15 grow |
| W1 | Signed Y in D9–0, independent vertical selector and grow in the same high bits |
| W2 | D14 Y flip, D13 X flip, D12–8 palette, D7 behind BG, D6–0 high B address |
| W3 | Low 16 bits of B **word** address |
| W4 | D14–9 width in groups of 16 source pixels, D8–0 height in rows. D15 unresolved |

### 4.4 Sparse colour stream, scaling and priority

[V:297–393,405–518,535–595,620–648,710–726, T:498–544,570–592,
FS:317,971–1030]

The compression often called sprite RLE uses a **coverage bitmap** and
a separate dense stream of colours. There is no length byte per run.
At the object's B address, combine two little-endian words, low first.
Divide the pointer by four to obtain the initial A word index. Continue
through B in 16-pixel groups from bit zero. A one is transparent. A zero
consumes one A colour. Three successive five-bit indices fit in an A
word from the low end, with bit 15 unconnected. Keep the colour cursor
across row boundaries. For example, a mask of `FFFA` consumes two
colours, at positions 0 and 2, and leaves the third for the next group.
T:577 describes the opposite polarity. Use V and FS for this test.

Advance source state through clipped and suppressed pixels. Repeated
output pixels reuse the same colour. A repeated row must leave the
stream positioned as if decoded once. In V a shrink selector n chooses
pattern n, grow chooses 16 − n. Effective 16 contributes no set bits,
15 provisionally contributes the value one. Scan cyclically from bit
zero per source axis. A clear bit emits once. A set bit emits twice in
grow mode and skips in shrink mode. Flip the resulting coordinates and
clip to the visible rectangle. T reports reverse fetching via a trailing
B pointer, a different pattern bit order and a height-dependent vertical
flip phase. Distinguish visual equivalence from ROM bus order (U-5953).

Resolve overlapping opaque objects in favour of the later list entry.
Its position remains claimed even if BG covers it. Compare that winner's
D7 with BG opacity, then overlay TX. This differs observably from drawing
two independent sprite passes separated by BG.

## 5. ICS2115 WaveFront

### 5.1 Host interface and rates

[T:594–697,824–856, FI:615–664,678–789,815–880,890–930,1322–1364,
I:545–700,735–922,939–995]

One time-multiplexed engine visits voices zero through N inclusive,
32 input ticks per visit. Emit one stereo pair per complete pass at
`33,868,800 / (32 × (N + 1))` Hz. Thus N = 31 yields 33,075 Hz and
N = 23 yields 44,100 Hz. Pitch changes with N. Silent slots still take
time. Sample memory is external and the PGM does not use host DMA.

Z80 `8000` reads status (D7 IRQ, D1 voice, D0 timer, D6 unreliable
busy). `8001` selects a register until changed. `8002` is low data,
`8003` high. For the synthesizer bank below `40` use the reported
low-byte staging latch, commit on the high write and clear the staged
low byte. `20–3F` alias `00–1F`. Global byte registers at `40` and up
use low data directly. H below denotes high byte, W both bytes. I models
individual byte writes and differs on the envelope endpoint lanes.
Test split transactions and read side effects (U-5960).

| Selector | Scope | Data and effect |
|---|---|---|
| `4F` | global | D4–0 select voice for subsequent accesses |
| `0E` | global H | Highest serviced voice N |
| `00` | voice H | D1–0 format, D3 loop, D4 reflect, D5 boundary IRQ enable, D6 reverse, D7 pending |
| `01` | voice W | Frequency control, bit zero ignored |
| `02/03`, `04/05` | voice W pairs | Start and end, high word then low |
| `0A/0B` | voice W pair | Current position, independently writable |
| `10`, `11` | voice H | Playback control (D1 stop, D0 done, `00` play, `0F` key off), sample bank respectively |
| `06`, `07`, `08` | voice H | Ramp increment, lower and upper endpoints |
| `09` | voice W | Current envelope level |
| `0C` | voice H | Pan from `00` left through `7F` centre to `FF` right |
| `0D` | voice H | D0 done, D1 stop, D2 rollover, D3 loop, D4 reflect, D5 IRQ enable, D6 descending, D7 pending |
| `12` | voice H | D1–0 ramp law |
| `0F` | global H | Consuming voice interrupt report |
| `40/41`, `42/43` | global | Timer presets and scale/control. Read `43` for pending timers |
| `4A/4B` | global | Interrupt gate / non-consuming voice indication |
| `4C/4D` | global | Configuration/revision / system control. D0 and D2 of `4D` jointly enable operation |

### 5.2 Oscillator and M bus

[T:640–654,699–733, FO:131–138,182–196,350–365,419–481,493–553,
I:250–419, H:69–107,131–136]

The phase has 20 integer and nine fractional bits in host bits 31–3.
Loop limits have coarser alignment (bits 31–8). On PGM the bank supplies
the high four address bits above a 1 MiB window. Wrapping the index
does not increment the bank. Resolve M sockets at the board boundary.

Fetch at the current phase and interpolate adjacent samples with weights
512 − fraction and fraction over 512. Advance or retreat by half the even
frequency word in units of 1/512 sample. `0400` advances one sample per
visit. On crossing a limit, report the enabled event. A one-shot stops
at the boundary. A loop carries excess distance into the opposite end
or reflects it and reverses direction. Keep current position distinct
from programmed loop start. Neighbour selection at the seam and large
overshoots need verification (U-5961).

| D1–0 | Interpretation and evidence |
|---|---|
| 0 | Signed linear 8-bit, scale by 256 |
| 1 | Expand µ-law before interpolation |
| 2 | Signed 16-bit linear. I uses adjacent bytes low first. FO reports the PGM eight-bit bus feeds the same byte to both halves. Start with that PGM wiring |
| 3 | T reports pitched noise, I's format test treats it as µ-law. Source, sequence and reset state remain unknown (U-5961) |

### 5.3 Envelope and output

[T:735–819,895–901, FO:182–196,350–365,472–481,493–606,
I:172–206,250–374,427–482, D:107–193]

Use a 26-bit logarithmic level. The host sees its upper 16 bits and the
endpoint bytes cover the upper eight. The upper 12 form a four-bit
exponent e and eight-bit mantissa m. The reported gain scale is roughly
`(256 + m) × 2^e / 512`. Keep the low phase bits between visits. For
increment k, mode 2 adds or subtracts k × 1,024. The reported mode 0
fit is `2^(k/32)`, with 256 times that step in modes 1 and 3. These
fits do not establish silicon rounding (U-5962).

At an endpoint apply stop, wrap or reverse, latch the enabled event
and clear rollover. The BIOS can poll for this even with equal limits.
Apply pan and gain per voice, sum with headroom and saturate the stereo
output to signed 16 bits. Keep the chip's native output separate from
the cabinet's mono sum. T reports MSB-first serial output with bit clock
one quarter of the input clock. D identifies a µPD6379 DAC and TDA1519A
amplifier. No inferred host fade belongs in key-off timing.

### 5.4 Timer and interrupt ordering

[T:824–893, FI:615–664,733–789,815–856,1369–1420,1429–1482,
I:545–700,939–995,1074–1109]

Number timers 0 and 1 by preset ports `40` and `41`. Count master ticks
while running. Each timer uses shift s from the top three bits of its
respective scale byte `42` or `43`. Base period is
`(preset + 1) × 2^(4 + s)`. Only timer 0 multiplies this by one plus
the low five bits of `42`. A zero multiplier field inhibits timer 0.
A zero preset stops its timer. In `43` D3 enables delivery from timer 0,
D4 enables timer 1 counting and delivery. Reload periodically. Reading
`43` reports pending D0–1. Reading either byte of a preset acknowledges
that timer alone. FI:758–769 reports an open-bus value on `40–42`, so
the acknowledgement need not return the programmed preset.

Use FI's reported voice gate (nonzero `4A`) and round-robin service
after the last reported voice. In `0F` D4–0 identify the voice, D5 is
one and D7/D6 are **active low** oscillator/envelope causes. Reading
either lane consumes that voice's pending causes. Clearing a voice enable
inhibits new events but leaves a latched request pending in FI:625–631.
Idle retains the last index with both cause bits high. A continuing enabled boundary condition
can immediately reassert. Recompute level INT including the other voices
and timers. I uses a simpler selection, both multipliers and different
gate handling. T describes `4A` as a timer gate and `FF` as idle.
Resolve gate combinations and same-tick acknowledge versus expiry with
a port trace (U-5963).

## 6. Cartridge and protection taxonomy

### 6.1 Physical media

[T:12–53,566–592,903–1066, D:535–588,1384–1390,2861–2872,
4657–4683, A3:843–865]

The upper PROG PCB carries P (68000 program), T (tile and text), and
optional cart logic and its local storage. P and T are 16-bit paths.
The lower CHAR PCB carries M (8-bit sample data), B (16-bit coverage
and pointers) and A (15 connected colour bits). Treat each as a separate
address space with socket offsets, connected lines and bus width. A
16-bit dump in socket order and two 8-bit lane dumps can describe the
same CPU view. Lane arrangement alone says nothing about encryption.

The standard BIOS choices include two 128 KiB programs with common
2 MiB T and 2 MiB M resources. For Oriental Legend, P occupies 2 MiB
from `100000`, the 4 MiB cart T starts at `180000` **overlapping** the
last 512 KiB of common T, A comprises six 4 MiB parts, B three 4 MiB
parts and 2 MiB of M starts at `400000`. Preserve gaps and record
priority per socket. Do not concatenate archives in discovery order.

Classify these properties independently for each set.

1. **Plain program** — normal CPU reads can coexist with a separate
   input/protection ASIC, as on Oriental Legend [O:4–36,46–84].
2. **Protected program or data path** — Dragon World II has an encrypted
   P and an overlay. Later boards may also have encrypted external ARM
   storage, as on Knights of Valour 2 [C12:116–157, D:2861–2872].
3. **Graphics and sample wiring** — Happy 6 has additional scrambling
   of T, A, B and M [A3:843–865]. Do not extend that classification
   to normal tile packing, object compression or all ARM cartridges.
4. **Active coprocessor** — commands, RAM changes, interrupts and region
   readback have timing independent of how bytes are stored. A usable P
   image alone cannot supply these effects [A1:4–55, A2:49–156, A3:60–156].

Preserve original media identities. A profile requiring an unmodelled
protected path remains unsupported. Scope here is the external hardware
contract and firmware availability. No keys, reconstructed firmware or
game-specific response data are inputs to this study.

### 6.2 Earlier devices

| Cart | 68000 view and connected parts | Evidence |
|---|---|---|
| Oriental Legend | ASIC3 / IGS003 at `C04000–C0400F`. Indexed I/O, port loopbacks, region on A3 and C7. Straps alone do not distinguish every chip revision | O:4–36,46–84,129–139 |
| Dragon World II | IGS012 selects P or an overlay in `100000–1FFFFF` with RAM from `804000`. Writes at `D00000–D00FFF`. IGS025 low-byte index/data at `D80001/03` | C12:116–157 |
| Dragon World 3 and EX | P through `2FFFFF`, 16 KiB shared at `300000`, IGS025 pair based at `DA5610`. Port 1 D1 starts IGS022 work | C22:353–450, D:1214–1222,1384–1390 |
| The Killing Blade | Same shared window. IGS025 pair at `D40000`, port 2 D0 starts IGS022 work. Counter handshake differs | C22:353–450, D:2350–2358,2406–2417 |
| Oriental Legend Super | P through `3FFFFF`, 16 KiB shared at `400000`, IGS025 pair at `DCB400`. ASIC28 / IGS028 command at shared offset `3026`. Port 2 D1 request, D7 ready, port 3 acknowledgement and error | C28:176–224, J28:5–27,180 |

IGS025 exposes four port registers at indices 0–3 and direction at 4–7.
The pairs above select index on the lower byte of the base word and
data on the lower byte of the next. Keep per-PCB pin connections outside
the port model. IGS022 has reset-time transfer activity, command word at
shared byte offset `200` and parameters around `284–29E`. Paired 32-bit
fields can place the low word first despite the host byte order.
[J25:5–27, J22:5–23,74–112,316–409]

These observations support register, transfer and handshake tests.
They do not establish device internals or complete command timing.
Track IGS003/012/025 wiring and 022/028 busy/error behaviour separately
(U-5970, U-5971). Keep the numeric ASIC28 label distinct from IGS027A.

## 7. IGS027A (ASIC27A) and integrated boards

### 7.1 Three bus interfaces

[A1:4–55,80–172,181–235,252–267, A2:4–31,49–156, A3:4–42,60–156,
197–229, FA:128–156,201–217,321,362–364,480–484,611–638, M:53–68]

Model a little-endian ARM7TDMI (ARMv4T, ARM and Thumb). The common
**mapped** internal ROM spans `00000000–00003FFF`, private SRAM
`10000000–100003FF`, device space `50000000–500003FF`. A board note
[D:3687] suggests a larger physical ROM. The 16 KiB window is what
the maps support. Preserve instruction versus data accesses. The
interface numbers below describe wiring. Package markings overlap.

| Interface | 68000 | ARM side | Communication |
|---|---|---|---|
| 1, early 55857E examples | P `100000–4EFFFF`, 64-byte aperture `4F0000`, mailbox `500000/2` | No external program fitted, shared view `50800000`, mailbox `40000000`, changing counter `4000000C` | Polled. Base word is low half of 32-bit message, next word high. ARM response clears consumed request lanes |
| 2, 55857F | P `100000–5FFFFF`, 64 KiB shared `D00000`, command `D10000` | External window 4 MiB at `08000000`, 64 KiB private at `18000000`, shared `48000000`, latch `38000000` | Main write asserts FIQ, ARM latch read releases it in A2 |
| 3, 55857G examples | P `100000–1FFFFF`, shared `500000`, latch `5C0300`, separate notify `5C0000` | External window 8 MiB at `08000000`, 256 KiB private at `18000000`, shared `38000000`, latch `48000000` | Two 64 KiB banks. D0 at `40000018` selects ARM bank, main sees the other. Notify requests FIQ |

Treat byte enables, ownership and the time of each transaction as
observable. Swapping the two words of every access would corrupt the
type 1 mailbox. Its shared RAM stride and counter source remain uncertain
(U-5972). A2 marks FIQ handling provisional. A3 pulses FIQ while FA
holds it until vector fetch. Test masked delivery and simultaneous bank
changes (U-5973). Use 20 MHz provisionally for type 1, 20 or 22 MHz for
type 2 and the board-specific crystals in the [matrix](plan.md#5-protection-coverage)
for type 3. Firmware provenance, region and reset visibility remain
per-revision questions (U-5974).

### 7.2 Cave and other single boards

[A1:16–28,181–235,1834–1855, D:3897–3906,3984–3994,4013–4026,
4139–4148,4523–4534,4623–4634,4784–4808,5154–5162,5207–5240,
5316–5342,5346–5372,5669]

Ketsui and Espgaluda use integrated program space starting at zero
with a reported command aperture at `400000–400005`. Production
DoDonPachi DaiOuJou uses a local 512 KiB BIOS, P at `100000` and
`500000–500005` for commands. Keep Black Label factory SRAM identity
separate. The location test has its own BIOS and program recipe.
The production parts are associated with 55857G yet A1 presents a
type 1 style simulated interface. Those ranges document software
accesses. Actual ARM-side decoding is **unknown** (U-5975). The three
production internal ROMs are absent in D. Bee Storm / DoDonPachi II
is a type 2 cartridge [D:3280–3341]. Demon Front, The Gladiator and
Spectral vs Generation each have both cart and integrated variants.

## 8. Numbered quirks for regression tests

1. IRQ4 walks through the frame even with delivery masked [V:812–820].
2. A BUSRQ pause preserves the uploaded program and CPU progress.
   Releasing reset also touches the synth [T:330–358].
3. A BG Y change leaves the row-offset index tied to display Y [V:840–848].
4. An object end marker of `8000` still incurs all five reads [V:881–911].
5. A hidden opaque object can block an earlier one [V:297–311,620–648].
6. A clipped opaque pixel consumes colour, a transparent one consumes
   only mask position [V:340–393].
7. A zero-span volume ramp can complete a BIOS handshake [T:807–813].
8. An IRQ report read can change which voice is next. A debugger peek
   must leave that state alone [FI:733–789,829–851,1429–1438].
9. On type 3 a bank selection changes **both** CPU views [A3:60–94].

## References

The keys below apply to this study, the plan and the linked unknowns.
Each path is pinned. Line spans next to the claims refer to these revisions.

MAME contributors, mamedev/mame, `163c0f30944484b8689670514e2d4e06ffbf1f40`.

- **D** [src/mame/igs/pgm.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgm.cpp)
- **V** [src/mame/igs/igs023_video.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/igs023_video.cpp)
- **O** [src/mame/igs/pgmprot_orlegend.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgmprot_orlegend.cpp)
- **C12** [src/mame/igs/pgmprot_igs025_igs012.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgmprot_igs025_igs012.cpp)
- **C22** [src/mame/igs/pgmprot_igs025_igs022.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgmprot_igs025_igs022.cpp)
- **C28** [src/mame/igs/pgmprot_igs025_igs028.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgmprot_igs025_igs028.cpp)
- **J25** [src/mame/igs/igs025.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/igs025.cpp)
- **J22** [src/mame/igs/igs022.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/igs022.cpp)
- **J28** [src/mame/igs/igs028.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/igs028.cpp)
- **A1** [src/mame/igs/pgmprot_igs027a_type1.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgmprot_igs027a_type1.cpp)
- **A2** [src/mame/igs/pgmprot_igs027a_type2.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgmprot_igs027a_type2.cpp)
- **A3** [src/mame/igs/pgmprot_igs027a_type3.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgmprot_igs027a_type3.cpp)
- **G2** [src/mame/igs/pgm2.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/igs/pgm2.cpp)
- **I** [src/devices/sound/ics2115.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/sound/ics2115.cpp)
- **H** [src/devices/sound/ics2115.h](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/sound/ics2115.h)
- **R** [src/devices/machine/v3021.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/machine/v3021.cpp)

Other revisions and programmer reports.

- **D0** [src/mame/igs/pgm.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/igs/pgm.cpp) — earlier MAME timing model
- **F** [src/burn/drv/pgm/pgm_run.cpp](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/pgm/pgm_run.cpp) — FinalBurn Neo contributors
- **T** [README.md](https://github.com/laoo/PGMTech/blob/c0c552913c37d61c671b345d8d16f5937b65038d/README.md) — laoo, IGS PGM Tech Scroll

MiSTer-devel, Arcade-IGSPGM_MiSTer, `6f757e42779a93e940134018c25f08aafaf95b93`.

- **M** [README.md](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/README.md)
- **L** [util/vram_bench/results/LA_FINDINGS.md](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/util/vram_bench/results/LA_FINDINGS.md)
- **P** [rtl/PGM.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/PGM.sv)
- **X** [rtl/igs026_x.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/igs026_x.sv)
- **FV** [rtl/igs023.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/igs023.sv)
- **FB** [rtl/igs023_bg.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/igs023_bg.sv)
- **FS** [rtl/igs023_sprite.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/igs023_sprite.sv)
- **FI** [rtl/ics2115/ics2115.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/ics2115/ics2115.sv)
- **FO** [rtl/ics2115/ics2115_osc.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/ics2115/ics2115_osc.sv)
- **FA** [rtl/igs027a.sv](https://github.com/MiSTer-devel/Arcade-IGSPGM_MiSTer/blob/6f757e42779a93e940134018c25f08aafaf95b93/rtl/igs027a.sv)
