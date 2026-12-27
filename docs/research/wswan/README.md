# Bandai WonderSwan, WonderSwan Color and SwanCrystal — hardware research

Status: research, 2026-12-23, updated for TEST1 on 2026-12-27. Slug `wswan`.
Unknown range `U-4360..U-4419`.

The initial survey used the WSdev wiki (CC0) and the READMEs of the public
hardware test programs. Section 14 links the later checks and source evidence.
Every claim names its source by the
keys in [References](#references) and carries a confidence level as defined in
[`docs/process/CLEAN-ROOM.md`](../../process/CLEAN-ROOM.md): `official`,
`consensus`, `single-source (<name>)`, `test-measured`, `inferred`.

The wiki marks many details as unfinished. They are listed under
[Open questions](#open-questions) and are never guessed here.

## 1. Models

| Model | System chip | Display | Internal RAM | Internal EEPROM | Boot ROM |
|---|---|---|---|---|---|
| WonderSwan (mono) | ASWAN | reflective STN, 8 shades out of 16 | 16 KiB | 128 bytes | 4 KiB |
| WonderSwan Color | SPHINX | colour STN, 4096 colours | 64 KiB | 2048 bytes | 8 KiB |
| SwanCrystal | SPHINX2 | colour TFT, 4096 colours | 64 KiB | 2048 bytes | 8 KiB |

`single-source (WSdev)` \[W-SOC]\[W-MEM]\[W-IEEP]\[W-BOOT]. The mono RAM size
follows from the placement limits of \[W-MEM] (highest screen base `0x3800`,
highest sprite table base `0x3E00`): `inferred`.

- One hardware region. The library was sold in Japan only, so there is no
  NTSC or PAL split and no regional lock-out: the panel is the only display.
- The system chip contains the processor, video, sound, timers, interrupt
  controller, serial port, key matrix and internal RAM \[W-SOC].
- A fourth chip, CAIRO, is described as never released \[W-SOC]. Out of scope.
- The Pocket Challenge V2 (an educational handheld built on ASWAN, with its own
  key layout and no internal EEPROM \[W-KEY]\[W-IEEP]) is a later, optional
  machine variant.
- Library: roughly two hundred cartridges across mono and colour (count not
  verified against a catalogue: `inferred`).

## 2. Clock tree

All rates derive from one crystal. `single-source (WSdev)` \[W-TIME].

| Clock | Exact value | Derivation |
|---|---|---|
| Master | 12 288 000 Hz | crystal |
| Processor, display and sound access slots | 3 072 000 Hz | master / 4 |
| Cartridge clock pin | 384 000 Hz | processor / 8 |
| Line | 12 000 Hz | processor / 256 |
| Frame | 12 000 / 159 Hz = 75.4717 Hz | line / 159 |
| Sound output sample | 24 000 Hz | processor / 128 |
| Channel 3 sweep tick | 375 Hz | processor / 8192 |
| Serial port | 9 600 or 38 400 baud | processor / 320 or / 80 |

The master clock is split into four access slots of 3.072 MHz each: processor,
display, sound, and on the colour chips a fourth slot for palette reads. Only
the processor slot reaches the cartridge bus, so every DMA stalls the processor
\[W-TIME].

The frame rate as an exact rational is `12 288 000 / (4 × 256 × 159)` =
`4000 / 53` Hz. A frame is 40 704 processor clocks.

## 3. Processor: NEC V30MZ

`single-source (WSdev)` \[W-CPU]\[W-CPUI] unless noted.

- 16-bit, 8086 family, 20-bit physical address (`segment × 16 + offset`),
  3.072 MHz. A redesigned core with far fewer clocks per instruction than the
  V30: most register operations take one clock.
- Instruction set: the documented 80186 set. The V20 / V30 extensions
  (`0F xx` bit-field and BCD-string operations, 8080 emulation mode) are
  absent. NEC names differ from Intel names (`AW/BW/CW/DW`, `IX/IY`, `PS`,
  `DS0/DS1`, `PSW`); this project uses the Intel names in code.
- Registers: `AX BX CX DX SP BP SI DI`, `ES CS SS DS`, `IP`, `FLAGS`.
- `FLAGS`: bit 15 `MD` (no function here), 11 `OF`, 10 `DF`, 9 `IF`, 8 `TF`,
  7 `SF`, 6 `ZF`, 4 `AF`, 2 `PF`, 0 `CF`. Bits 14..12 and bit 1 read as one,
  bits 5 and 3 read as zero. Reset value `0xF002` \[W-CPUF]\[W-BOOT].
- Reset: `CS = 0xFFFF`, `IP = 0`, other segments zero \[W-BOOT].
- Processor exceptions: 0 divide error, 1 single step, 2 NMI, 3 breakpoint,
  4 overflow (`INTO`), 5 bound (`BOUND`). Vectors 6 and 7 are not raised:
  undefined opcodes and the coprocessor escapes act as no-operations
  \[W-CPUX]\[T-CPU].
- Interrupt recognition is delayed by one instruction after a move or pop into
  `SS`, after any prefix, after `STI` / `POPF` that turns `IF` on, and after an
  instruction that turns `TF` on (single step only) \[W-CPUX].
- The NMI input is the low-battery detector, enabled by port `0xB7` bit 4
  \[W-INT].
- `WAIT` (`POLL`): the poll pin is tied so the instruction completes
  \[W-CPUI].

Timing rules, `test-measured` on a WonderSwan Color \[T-TIME]:

- base clocks per instruction as in the table of \[W-CPUI];
- one extra clock for a word access at an odd address;
- two extra clocks when the effective address adds two registers
  (`BX+SI`, `BX+DI`, `BP+SI`, `BP+DI`);
- one extra clock for a branch to an odd address;
- wait states on the cartridge bus add to each access (section 9);
- prefetch refill after a taken branch is included in the branch counts.

Model differences, `test-measured` \[T-CPU]: the zero flag after an unsigned
multiply is cleared on ASWAN and set on SPHINX and SPHINX2. The flags that the
manuals call undefined therefore need a per-chip table.

Selected clock counts from \[W-CPUI] (entries the wiki flags as differing from
the NEC data sheet are marked `!`):

| Instruction | Clocks |
|---|---|
| `MOV` reg,reg / reg,imm / mem,reg; `ADD` reg,reg; `PUSH`/`POP` reg; `LEA`; `NOP` | 1 |
| `ADD` reg,mem | 2 |
| `ADD` mem,reg; `POP` mem | 3 |
| `MUL` reg / mem | 3 / 4 |
| `DIV` reg8 / reg16 | 15 / 23 |
| `IDIV` reg8 / reg16 | 17 / 24 |
| `JMP` near | 4 |
| `Jcc` not taken / taken | 1 / 4 |
| `LOOP` not taken / taken | 2 / 5 |
| `CALL` near / `RET` / `RETF` / `IRET` | 5 / 6 / 8 / 10 |
| `INT n` / `INT 3` / `INTO` taken | 10 / 9 / 13 |
| `BOUND` in range / out of range | 13 / 20 |
| `MOVSB` `LODSB` `STOSB` `CMPSB` `SCASB` | 5 3 3 6 4 |
| `XLAT` | 5 |
| `HLT` | 9 |
| `DAA` / `DAS` | 10 / 11 `!` |
| `AAM` / `AAA` / `AAS` / `AAD` | 16 `!` / 9 / 9 / 6 |
| `IN` / `OUT` through `DX` / immediate port | 5 `!` / 7 `!` |
| `PUSHA` / `POPA` | 9 / 8 |
| `ENTER` level 0 / 1 / n ≥ 2 | 8 / 14 / 15 + 4n |
| segment and `LOCK` prefixes | 0 or 1 `!` |

## 4. Memory map

20-bit physical space. `single-source (WSdev)` \[W-MEM]\[W-IO].

| Range | Device | Bus width | Access time |
|---|---|---|---|
| `0x00000-0x0FFFF` | internal RAM (16 KiB mono, 64 KiB colour) | 16-bit | 1 clock |
| `0x10000-0x1FFFF` | cartridge save RAM window (or flash) | 8-bit | 1 clock colour, 2 clocks mono, configurable |
| `0x20000-0x2FFFF` | cartridge ROM window 0 | 8 or 16-bit | 1 or 2 clocks |
| `0x30000-0x3FFFF` | cartridge ROM window 1 | 8 or 16-bit | 1 or 2 clocks |
| `0x40000-0xFFFFF` | cartridge ROM, linear window | 8 or 16-bit | 1 or 2 clocks |
| `0xFF000-0xFFFFF` (mono) / `0xFE000-0xFFFFF` (colour) | boot ROM, until locked out | | |

Internal RAM use:

| Area | Mono | Colour, 2 bits per pixel | Colour, 4 bits per pixel |
|---|---|---|---|
| Interrupt vectors | `0x0000-0x03FF` | same | same |
| Tile data | `0x2000-0x3FFF` (512 tiles × 16 bytes) | `0x2000-0x5FFF` (2 banks) | `0x4000-0xBFFF` (1024 tiles × 32 bytes) |
| Palette RAM | none | `0xFE00-0xFFFF` | `0xFE00-0xFFFF` |
| Screen maps | 2 KiB each, base multiple of `0x800`, below `0x4000` | below `0x8000` | below `0x8000` |
| Sprite table | 512 bytes, base multiple of `0x200`, below `0x4000` | below `0x8000` | below `0x8000` |
| Wave tables | 64 bytes, base multiple of `0x40`, below `0x4000` | same | same |

I/O space: only the low 8 address bits select a port in practice. `0x00-0xB7`
are system chip registers (16-bit, 1 clock), `0xB8-0xBF` the internal EEPROM
interface, `0xC0-0xFF` go to the cartridge (8-bit, 1 or 2 clocks). A 16-bit
access at an odd port is split in two with one extra clock. Unmapped ports read
`0x90` on the mono chip and on the colour chips in mono mode \[W-IO].

## 5. System control

`single-source (WSdev)` \[W-SOC]\[W-IO].

| Port | Bits |
|---|---|
| `0xA0` system control | 7 cartridge check passed; 3 ROM wait (+1 clock); 2 ROM bus width (1 = 16-bit); 1 colour model; 0 boot ROM lock-out. The page gives no access type per bit: that 7 and 1 ignore writes and that 0 can only be set is `inferred` |
| `0x60` system control 2 (colour) | 7 colour mode; 6 four bits per pixel; 5 packed tile format; 3 cartridge I/O wait; 1 save RAM wait; 0 cartridge clock speed (uncertain, U-4371) |
| `0x62` system control 3 (colour) | 7 SwanCrystal (read); 0 power-off request |
| `0xA3` system test | 3 serial test (192 000 baud); 1 vertical timer test; 0 horizontal timer test (U-4362) |
| `0xAC` | bit 0 power off, unverified (U-4366) |
| `0xB7` | bit 4 NMI on low battery |

Bit 7 of `0x60` also gates the colour-only resources: the upper 48 KiB of RAM,
both DMA units, Hyper Voice and the palette RAM.

## 6. Interrupts

`single-source (WSdev)` \[W-INT], with the latch behaviour `test-measured`
\[T-HW].

| Bit | Source | Kind |
|---|---|---|
| 7 | horizontal blank timer | edge |
| 6 | vertical blank (line 144) | edge |
| 5 | vertical blank timer | edge |
| 4 | display line match | edge |
| 3 | serial receive ready | level |
| 2 | cartridge | level |
| 1 | key press | edge |
| 0 | serial send ready | level |

| Port | Function |
|---|---|
| `0xB0` write | vector base in bits 7..3 |
| `0xB0` read | vector base, with bits 2..0 = number of the highest pending source |
| `0xB2` | enable mask; a disabled source does not set its pending bit at all |
| `0xB4` read | pending bits |
| `0xB6` write | writing one clears a pending bit |

The vector number is `base + source`. The highest numbered pending source wins.
A level source sets its bit again immediately after an acknowledge while the
condition holds. Disabling a source does not clear an already pending bit.

## 7. Timers

`single-source (WSdev)` \[W-TMR], quirks `test-measured` \[T-HW].

- Horizontal blank timer: one count per line (every 256 clocks). Vertical blank
  timer: one count at the start of line 144.
- `0xA2` control: bit 0 horizontal enable, bit 1 horizontal repeat, bit 2
  vertical enable, bit 3 vertical repeat.
- `0xA4` / `0xA6`: 16-bit reload values. Writing a reload also loads the
  counter. `0xA8` / `0xAA`: counters, read-only.
- The interrupt is raised when the counter steps from one to zero. With repeat
  on, the counter reloads and never reads zero.
- The enable bit gates only write-back. A disabled timer held at one
  requests an interrupt on every tick \[T-HW] (`consensus`, [U-4362](../../unknowns/U-4362-wswan-timer-test-mode.md)).

## 8. Video

`single-source (WSdev)` \[W-DISP]\[W-DIO]\[W-TILE]\[W-PAL]\[W-SCR]\[W-SPR]\[W-WIN]\[W-FT].

### 8.1 Timing

- 256 clocks per line, 224 of them visible. 159 lines per frame (port `0x16`
  holds the last line, default 158), 144 visible.
- Vertical blank interrupt and vertical timer tick at the start of line 144.
  Line match interrupt at the start of the line equal to port `0x03`.
- Lines reach the panel one line late: a palette change made while the current
  line is 1 shows on line 0 \[W-DIO].
- At line 144 the 512-byte sprite table is copied to a buffer inside the chip,
  one word per clock; the next frame draws from the buffer \[W-SPR]\[W-FT].
- The per-clock fetch schedule in \[W-FT] is incomplete and "may be off by
  one" by its own words: mid-line register effects are an open question
  (U-4363).

### 8.2 Registers

| Port | Function |
|---|---|
| `0x00` | display control: 0 screen 1, 1 screen 2, 2 sprites, 3 sprite window, 4 screen 2 window outside mode, 5 screen 2 window enable |
| `0x01` | background colour: mono bits 2..0 = shade table entry; colour bits 7..4 palette, 3..0 index |
| `0x02` | current line (read) |
| `0x03` | line match value |
| `0x04` | sprite table base, unit `0x200` (5 bits mono, 6 bits colour) |
| `0x05` | first sprite (7 bits) |
| `0x06` | sprite count |
| `0x07` | screen bases, unit `0x800`: bits 2..0 (+ bit 3 colour) screen 1, bits 6..4 (+ bit 7 colour) screen 2 |
| `0x08-0x0B` | screen 2 window left, top, right, bottom (inclusive) |
| `0x0C-0x0F` | sprite window left, top, right, bottom (inclusive) |
| `0x10-0x13` | scroll: screen 1 X, Y; screen 2 X, Y |
| `0x14` | panel control: bit 0 panel on; bit 1 high contrast (Color) |
| `0x15` | panel icons: 0 sleep, 1 vertical, 2 horizontal, 3..5 three circles |
| `0x16` | last line of the frame (default 158) |
| `0x17` | back porch line (Color only, default 155) |
| `0x18` | write: next line to draw (U-4364) |
| `0x1A` | icon latch status and panel block disable |
| `0x1C-0x1F` | mono shade table: eight 4-bit shades, two per byte, low nibble first |
| `0x20-0x3F` | mono palettes 0..15: four 3-bit shade-table indexes at bits 2..0, 6..4, 10..8, 14..12 |
| `0x70-0x77` | SwanCrystal panel timing, loaded by the boot ROM from the EEPROM; unknown meaning |

### 8.3 Layers

- Two screens of 32 × 32 cells of 8 × 8 pixels, each a 16-bit word: bits 8..0
  tile, 12..9 palette, 13 tile bank (colour, tile bit 9), 14 horizontal flip,
  15 vertical flip. Both scroll and wrap at 256 pixels.
- 128 sprites of 8 × 8 pixels, 4 bytes each: word 0 = tile (bits 8..0), palette
  (bits 11..9, selects palettes 8..15), window side (bit 12), priority over
  screen 2 (bit 13), flips (14, 15); byte 2 = Y; byte 3 = X. At most 32 per
  line, chosen in table order by Y only; earlier entries are drawn on top.
- Order, front to back: priority sprites, screen 2, other sprites, screen 1,
  background colour.
- Screen 2 can be clipped to the inside or the outside of its window. With the
  sprite window on, each sprite's window bit selects inside or outside.

### 8.4 Tiles and palettes

- 2 bits per pixel planar: 16 bytes per tile, two bytes per row (plane 0, then
  plane 1), bit 7 leftmost.
- 4 bits per pixel planar (colour): 32 bytes, four plane bytes per row.
- 4 bits per pixel packed (colour): 32 bytes, high nibble is the left pixel.
- Mono: pixel → palette port → shade table → one of 16 panel shades (0 is the
  lightest). In palettes 4..7 and 12..15 colour 0 is transparent.
- Colour: 16 palettes of 16 words at `0xFE00 + palette × 32 + index × 2`,
  `0x0RGB`, 4 bits per channel. In the 2 bits per pixel mode palettes 0..3 and
  8..11 are opaque and 4..7 and 12..15 have a transparent colour 0. In the
  4 bits per pixel modes colour 0 is transparent in every palette.
- Screens may use all 16 palettes, sprites only 8..15.

### 8.5 Orientation

The console has two sets of direction keys and is held horizontally or
vertically. The picture is always scanned as 224 × 144; the cartridge footer
carries the starting orientation (section 9.4) and the icon port `0x15` shows
it. Rotation is therefore a presentation choice plus a control mapping, never a
different video mode.

## 9. Cartridge

`single-source (WSdev)` \[W-2001]\[W-2003]\[W-HDR]\[W-IO].

### 9.1 Mapper chips

| Chip | Adds |
|---|---|
| Bandai 2001 | four bank registers, optional serial EEPROM, ROM up to 16 MiB |
| Bandai 2003 | the same plus 16-bit bank registers (ROM up to 64 MiB), real-time clock port, four output pins, flash write enable |
| KARNAK | believed to be a 2003 revision without the clock, plus a timer and an ADPCM decoder at `0xD6-0xD9`; used only by Pocket Challenge V2 cartridges \[W-KARNAK] |

### 9.2 Ports

| Port | Function |
|---|---|
| `0xC0` | bank of the linear window `0x40000-0xFFFFF` (high bits of the ROM address; 4 bits on 2001, 6 on 2003) |
| `0xC1` | save RAM bank (`0x10000`) |
| `0xC2` | ROM bank at `0x20000` |
| `0xC3` | ROM bank at `0x30000` |
| `0xC4` | cartridge EEPROM data (16-bit) |
| `0xC6` | cartridge EEPROM command and address (16-bit) |
| `0xC8` | write: 7 abort, 6 short, 5 write, 4 read; read: 1 ready, 0 done |
| `0xCA` | real-time clock command (`0x10 + n`) and status (7 ready, 4 busy) |
| `0xCB` | real-time clock data byte |
| `0xCC` / `0xCD` | output pin direction / level (4 bits) |
| `0xCE` | bit 0: map the flash ROM at `0x10000` for programming |
| `0xCF` | mirror of `0xC0` |
| `0xD0` / `0xD2` / `0xD4` | 16-bit forms of `0xC1` / `0xC2` / `0xC3` |
| `0xD6` | KARNAK timer: 7 enable, 6..0 period |
| `0xD8` / `0xD9` | KARNAK ADPCM nibble pair in / decoded sample out |

The boot ROM leaves `0xC2 = 0xFF` and `0xC3 = 0xFF` \[W-BOOT], and the mono
console expects `0xC3` to power up as `0xFF` \[W-MAP]. The linear register
selects a 1 MiB bank of which only the top 768 KiB is visible \[W-MAP]. A file
that is not a power of two is padded at the front \[W-HDR]. From these and the
reset vector at `0xFFFF0`, bank numbers are taken to address the ROM aligned to
its end (bank `0xFF` is the last 64 KiB): `inferred`, the pages do not state
the rule.

KARNAK timer: when enabled it raises the cartridge interrupt every
`(period + 1) × 2` cartridge clocks (384 kHz). Its ADPCM decoder follows the
NEC uPD775x family algorithm with a 10-bit accumulator, saturating output and
one nibble decoded per write to `0xD8` \[W-KARNAK].

### 9.3 Saves, clock and flash

- Save RAM: 32 KiB up to 512 KiB, battery backed.
- Serial EEPROM (93LCx6 compatible Microwire, 16-bit words): 1 kbit (93LC46,
  6 address bits), 8 kbit (93LC76) or 16 kbit (93LC86, 10 address bits). The
  port interface sends a whole 16-bit command word (start bit, 2-bit opcode,
  address) and then moves 16 data bits; the control port starts a read, a
  write or a short operation, and setting more than one of them is invalid
  \[W-EEP]. No busy time is documented.
- Real-time clock: Seiko S-3511A behind the 2003 ports. Commands `0x10 + n`:
  reset (0, 1), write / read configuration (2, 3; one byte), write / read date
  and time (4, 5; seven BCD bytes: year, month, day, weekday, hour with a PM
  bit, minute, second), write / read time (6, 7; three bytes), alarm (8; two
  bytes). The first payload byte is written to `0xCB` before the command. The
  configuration byte selects 12 or 24 hours and the interrupt mode (alarm,
  selected frequency, once per minute), which drives the cartridge interrupt.
  Power-on: date 00-01-01, configuration `0x82`, alarm `0x8000` \[W-RTC].
- Flash: the development cartridge of the official homebrew kit is a 2003
  board with the clock and a Fujitsu MBM29DL400TC NOR flash, visible through
  the save window when `0xCE` bit 0 is set \[W-WW]. The command set comes from
  the part's data sheet and is described in `top-wswan`, module `flash`.

### 9.4 Footer

The last 16 bytes of the ROM \[W-HDR]:

| Offset | Content |
|---|---|
| 0 | far jump `0xEA` + offset + segment: the entry point |
| 5 | maintenance: bit 7 skips the custom splash; bits 3..0 must be zero |
| 6 | publisher |
| 7 | bit 0: colour capable |
| 8 | game number |
| 9 | bit 7: internal EEPROM write protection off; bits 6..0 version |
| 10 | ROM size code |
| 11 | save type: `0x00` none, `0x01` `0x02` `0x03` `0x04` `0x05` save RAM sizes, `0x10` 1 kbit, `0x50` 8 kbit, `0x20` 16 kbit EEPROM |
| 12 | flags: 0 vertical start, 2 ROM bus 16-bit, 3 ROM wait |
| 13 | mapper: 0 = 2001 (or KARNAK), 1 = 2003; high nibble must be zero |
| 14 | 16-bit sum of all other ROM bytes |

## 10. Sound

`single-source (WSdev)` \[W-SND], LFSR sequences and start values
`test-measured` \[T-HW].

- Four channels, each playing a 32-step, 4-bit wave from RAM (16 bytes per
  channel at `port 0x8F × 64 + channel × 16`, low nibble first).
- Step rate `3 072 000 / (2048 − n)` Hz for the 11-bit value at
  `0x80/0x82/0x84/0x86`; tone `96 000 / (2048 − n)` Hz.
- Volume ports `0x88-0x8B`: left in the high nibble, right in the low nibble.
- Channel 2 voice mode (`0x90` bit 5): port `0x89` is an unsigned 8-bit sample;
  `0x94` selects full or half level per side.
- Channel 3 sweep (`0x90` bit 6): signed step `0x8C` added to the frequency
  every `0x8D + 1` ticks of 375 Hz, wrapping at 11 bits. A write to `0x8D`
  restarts the counter \[W-SND]\[T-HW]. See [U-4386](../../unknowns/U-4386-wswan-sweep-first-step.md)
  for the first interval with a nonzero period.
- Channel 4 noise (`0x90` bit 7): 15-bit shift register, new bit =
  `NOT (bit 7 XOR tap)`, tap chosen by `0x8E` bits 2..0 from
  `14, 10, 13, 4, 8, 6, 9, 11` (sequence lengths 32767, 1953, 254, 217, 73, 63,
  42, 28); `0x8E` bit 3 resets it, bit 4 enables it; `0x92` reads it.
- `0x90` bits 3..0 enable channels 4..1. `0x91`: 0 speaker on, 2..1 speaker
  shift, 3 headphones on, 7 headphones present (read).
- Mixing: the four 8-bit products sum to 10-bit left and right and an 11-bit
  mono sum (readable at `0x96`, `0x98`, `0x9A`). The speaker gets the mono sum
  shifted and cut to 8 bits; the headphones get 16-bit stereo. No adder clamps.
  Output rate 24 000 Hz.
- Hyper Voice (colour, headphones only) \[W-HV]: `0x64` / `0x66` are the
  16-bit left and right output samples; `0x69` takes an 8-bit sample, normally
  from sound DMA. Control word `0x6A`: 14..13 channel layout (stereo
  alternating, left, right, both), 12 restart at the left channel, 7 enable,
  6..4 rate divisor of 24 kHz (1, 2, 3, 4, 5, 6, 8, 12), 3..2 extension of the
  8-bit sample (unsigned, unsigned negated, signed, raw), 1..0 volume shift
  (0..3). The sample is placed 8 bits up, extended, then shifted right.
- Sound DMA (colour), ports `0x4A-0x52`: copies one byte to channel 2 or to
  Hyper Voice at 4, 6, 12 or 24 kHz, with repeat and hold. It takes `6 + n`
  processor clocks each time, starting at clock 117 of every 128 \[W-DMA].
- General DMA (colour), ports `0x40-0x48`: word copy from ROM or RAM into
  internal RAM, `5 + 2 × words` clocks with the processor stopped. It aborts
  on an 8-bit or slow source \[W-DMA].

## 11. Controls, serial port, EEPROM, firmware

- Keys \[W-KEY]: a 3 × 4 matrix at port `0xB5`. Writing bits 6..4 selects a
  group, reading bits 3..0 returns it: group bit 4 = Y1..Y4 (bits 0..3),
  bit 5 = X1..X4, bit 6 = Start, A, B. The page's drawing and its bit-mask
  convention disagree on the exact bits of Start, A and B, and the polarity is
  not stated (U-4373). A new press raises interrupt 1. The volume and power
  buttons are not readable.
- Serial port \[W-UART]: `0xB1` data, `0xB3` control (7 enable, 6 speed,
  5 clear overrun; read 2 send ready, 1 overrun, 0 receive ready). 8 data bits,
  no parity. Used by the link cable and by the infrared and mobile adapters.
- Internal EEPROM \[W-IEEP]: Microwire, ports `0xBA` data, `0xBC` command,
  `0xBE` control (7 protect, 6 erase, 5 write, 4 read; read 1 ready, 0 done).
  The part is a 93LC46 (mono) or 93LC86 (colour) \[W-EEP]. The protect bit
  cannot be cleared once set and blocks writes from word `0x30` up.
  Bytes `0x00-0x5F` are free for programs; from `0x60` the owner's name, birth
  date, sex and blood type, boot counters and, on colour, the volume, contrast
  and custom splash. The region from `0x60` is write-protected unless the
  cartridge footer says otherwise.
- Boot ROM \[W-BOOT]: checks the cartridge footer, updates the EEPROM counters,
  shows the splash with the owner's name, then locks itself out through `0xA0`
  bit 0 and jumps to the cartridge. The register and port state it leaves is
  documented in \[W-BOOT], so the machine can start a cartridge without the
  boot ROM from that documented state. The three images are identified by
  SHA-1 only; no hash is printed in the documentation read here (U-4370). No
  free replacement is named in the wiki or in the community's curated list
  \[L-AWE]; that list names an MIT-licensed dumping tool for owners.

## 12. Accessories

| Accessory | Interface | Proposed scope |
|---|---|---|
| Link cable | serial port | yes, on the bench (two machines) |
| Headphone adapter | sound output | yes (it is what makes stereo and Hyper Voice audible) |
| Infrared and mobile network adapters | serial port | later, research first |
| Sonar, robot controllers | cartridge or serial | no page in the documentation read; later |

## 13. What TopEmu already has

| Need | Existing crate | Note |
|---|---|---|
| Serial EEPROM 93Cxx (internal and cartridge) | `top-cart` (`microwire`) | pin-level model; the WonderSwan ports wrap it with a word-level sequencer |
| NOR flash for the development cartridge | `top-cart` (`flash`) | command set to be compared with the part |
| State, snapshots | `top-state`, `top-state-derive` | `Pod` derive |
| Time base | `top-time` | a new domain for 12.288 MHz, assigned at integration |
| Audio output | `top-audio` | 24 kHz stereo source |
| Machine contract, sessions | `top-core`, `top-session`, `top-machine-*` pattern | follows `top-machine-a8` |
| Link between two machines | bench (ADR-0040) | serial link as a connection |

New: the V30MZ processor (`top-v30mz`, the project's first 8086-family core),
the system chip video and sound, the interrupt controller and timers, the two
DMA units, the mapper chips, the S-3511A clock and the KARNAK decoder.

The FM Towns Marty work needs a 386. What the two could share later: the
ModRM register and memory decode for 16-bit addressing, the flag arithmetic
helpers, the string-instruction repeat frame and the disassembler tables. The
timing models, prefetch and protected mode have nothing in common, so the
cores stay separate crates for now.

## 14. Test programs

| Suite | Tests | Licence |
|---|---|---|
| `ws-test-suite` \[T-SUITE] | timing, memory and port behaviour, mono and colour sets | MIT |
| `WSCpuTest` \[T-CPU] | every instruction's flags, undefined opcodes, multiply and divide edge cases, per chip | not stated |
| `WSTimingTest` \[T-TIME] | clocks per instruction | not stated |
| `WSHWTest` \[T-HW] | interrupts, timers, sound, start-up port values | not stated |
| FPGA core test programs | sprite priority and window cases (named in \[T-SUITE]) | not checked |
| `rtctest` \[L-AWE] | 2003 mapper and S-3511A protocol | not checked |
| `KarnakTest` \[W-KARNAK] | KARNAK timer and ADPCM decoder | not checked |

Programs without a stated licence are run from a local copy and referenced by
hash; they are never committed.

### TEST1 verification

The [cartridge tests](../../../crates/top-machine-wswan/src/run_tests/programs.rs)
assemble original V30MZ programs in memory. Each boots from the reset vector
without firmware. Polls have a deadline of one frame, or two for successive
vertical blanks. The tests check the length of the guest's report as well
as its contents so a stalled program cannot pass on cleared RAM.

| Check | Expected observation |
|---|---|
| Startup and multiply \[T-HW]\[T-CPU] | SP = 2000h and DS = FF00h on ASWAN or FE00h on both colour chips. 17 × 16 gives 272 on all three. Only the colour chips set ZF. |
| Timing \[T-TIME] | The guest counts 54 ± 1 lines for 1000 empty rounds. The published measurement is on Color. The other models use it as a regression check. |
| Timers and interrupt controller \[T-HW] | After masked horizontal blanks, the first two enabled requests wake the CPU on successive blanks. Acknowledge clears each pending bit. Vertical requests recur across a file restore, with identical final files. |
| Sweep \[T-HW] | Period writes 16 lines apart hold pitch at 7FEh. With writes stopped, it advances to 7FFh and wraps to zero. |
| Display and sound DMA | The same four bytes feed a palette entry and channel 2. A full scan and 318 stereo samples distinguish ASWAN's direct output from the two colour chips' DMA output. |
| Storage and clock | Different words at address 2 read back independently on console and cartridge. Polling the 2003 clock returns ready, power-on status, then ready clear. |
| [Bench link and orientation](../../../crates/top-runtime/tests/wswan_link.rs) | An ASWAN sends direction icons to a SwanCrystal. The receiving panel turns while the two native scans with a visible colour boundary remain byte-identical. |

These are media-free CI checks. The [identity test](../../../crates/top-systems/tests/standalone_ids/wswan.rs)
pins all three launches at behaviour epoch 3. The timer and sweep corrections
use the existing saved fields.

**External programs.** The [manifest](../../../corpus/testroms/wswan.sha1)
pins the releases used by the [public runner](../../../crates/top-machine-wswan/tests/cpu_programs.rs).
The original runs of WSCpuTest 0.7.1 and WSTimingTest 0.2.0 are recorded in
`646bdce12` and `7c1f8267d`. The latter reports 400 of 401 timing rows
within tolerance. One `LDS` row remains four lines short
([U-4360](../../unknowns/U-4360-v30mz-unlisted-clock-counts.md)).
On a corpus host, [verify both hashes](../../../corpus/README.md#wonderswan-test-programs)
and run the command in the runner header. Use `--include-ignored` for the
long multiply and divide groups. Check the output for skips and the row
counts for all 29 pages. CI has no external images. TEST1 uses the published
observations and makes no new full-ROM pass claim for any of the suites above.

## 15. Reference emulator candidates

Chosen from their public documentation. Mesen2 was then pinned in
[CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) and read for the open questions.

| Emulator | Licence | Trusted for |
|---|---|---|
| Mesen2 (and its successor MesenCE) | GPL-3.0 | reference: debugger-grade core by the same author as the NES / SNES / PCE references already used here |
| ares | ISC | second voice; reference for how systems compose |
| MiSTer WonderSwan core | open HDL | third voice, verified against hardware with its own test programs |
| Mednafen `wswan` | GPL-2.0 | legacy comparison only: its documentation states that it lacks prefetch emulation and patches one title for it |
| MAME | GPL-2.0+ / BSD-3-Clause files | comparison for mapper and accessory coverage |

What the reference does for each open question is in the file of that
unknown, with its lines.

## Open questions

| Unknown | Question |
|---|---|
| U-4360 | Clocks taken by interrupt entry, and the exact prefetch refill cost |
| U-4361 | Behaviour of opcode `0xF1` and of the other undefined opcodes not covered by \[T-CPU] |
| U-4362 | Timer test mode (`0xA3` bits 0, 1 and 2) |
| U-4363 | When the sprite base, first and count registers are sampled; mid-line effects of video registers |
| U-4364 | Effects of the line counter write (`0x18`) and of non-default `0x16` / `0x17` |
| U-4365 | Speaker main volume levels (`0x9E`) |
| U-4366 | Power-off through `0xAC` |
| U-4367 | The Bandai 2003 power-up handshake that unlocks ROM access |
| U-4368 | Save RAM size for footer type `0x01` (64 kbit by tradition, 256 kbit by observed boards) |
| U-4369 | Hyper Voice scaling and the unexplained shift stage in the headphone mixer |
| U-4370 | SHA-1 of the three boot ROMs from a citable catalogue; whether the boot ROM verifies the checksum |
| U-4371 | Cartridge clock speed bit (`0x60` bit 0) |
| U-4372 | Per-chip values of the officially undefined flags (the multiply zero flag is known) |
| U-4373 | Key matrix polarity and the exact bits of Start, A and B |
| U-4374 | Cost of the repeat prefixes per iteration (the section is empty in \[W-CPUI]) |
| U-4375 | Busy time of the serial EEPROM operations and its power-on write-enable state |

## References

- \[W-SOC] WSdev wiki, "SoC", <https://ws.nesdev.org/wiki/SoC>
- \[W-TIME] WSdev wiki, "Timing", <https://ws.nesdev.org/wiki/Timing>
- \[W-FT] WSdev wiki, "Frame timing", <https://ws.nesdev.org/wiki/Frame_timing>
- \[W-MEM] WSdev wiki, "Memory map", <https://ws.nesdev.org/wiki/Memory_map>
- \[W-IO] WSdev wiki, "I/O port map", <https://ws.nesdev.org/wiki/I/O_port_map>
- \[W-CPU] WSdev wiki, "NEC V30MZ", <https://ws.nesdev.org/wiki/NEC_V30MZ>
- \[W-CPUF] WSdev wiki, "NEC V30MZ flags", <https://ws.nesdev.org/wiki/NEC_V30MZ_flags>
- \[W-CPUX] WSdev wiki, "NEC V30MZ interrupts", <https://ws.nesdev.org/wiki/NEC_V30MZ_interrupts>
- \[W-CPUI] WSdev wiki, "NEC V30MZ instruction set", <https://ws.nesdev.org/wiki/NEC_V30MZ_instruction_set>
- \[W-INT] WSdev wiki, "Interrupts", <https://ws.nesdev.org/wiki/Interrupts>
- \[W-TMR] WSdev wiki, "Timers", <https://ws.nesdev.org/wiki/Timers>
- \[W-DMA] WSdev wiki, "DMA", <https://ws.nesdev.org/wiki/DMA>
- \[W-KEY] WSdev wiki, "Keypad", <https://ws.nesdev.org/wiki/Keypad>
- \[W-UART] WSdev wiki, "UART", <https://ws.nesdev.org/wiki/UART>
- \[W-IEEP] WSdev wiki, "Internal EEPROM", <https://ws.nesdev.org/wiki/Internal_EEPROM>
- \[W-BOOT] WSdev wiki, "Boot ROM", <https://ws.nesdev.org/wiki/Boot_ROM>
- \[W-DISP] WSdev wiki, "Display", <https://ws.nesdev.org/wiki/Display>
- \[W-DIO] WSdev wiki, "Display/IO Ports", <https://ws.nesdev.org/wiki/Display/IO_Ports>
- \[W-TILE] WSdev wiki, "Display/Tile Data", <https://ws.nesdev.org/wiki/Display/Tile_Data>
- \[W-PAL] WSdev wiki, "Display/Palette", <https://ws.nesdev.org/wiki/Display/Palette>
- \[W-SCR] WSdev wiki, "Display/Screens", <https://ws.nesdev.org/wiki/Display/Screens>
- \[W-SPR] WSdev wiki, "Display/Sprites", <https://ws.nesdev.org/wiki/Display/Sprites>
- \[W-WIN] WSdev wiki, "Display/Windows", <https://ws.nesdev.org/wiki/Display/Windows>
- \[W-SND] WSdev wiki, "Sound", <https://ws.nesdev.org/wiki/Sound>
- \[W-2001] WSdev wiki, "Bandai 2001", <https://ws.nesdev.org/wiki/Bandai_2001>
- \[W-2003] WSdev wiki, "Bandai 2003", <https://ws.nesdev.org/wiki/Bandai_2003>
- \[W-MAP] WSdev wiki, "Mapper", <https://ws.nesdev.org/wiki/Mapper>
- \[W-KARNAK] WSdev wiki, "KARNAK", <https://ws.nesdev.org/wiki/KARNAK>
- \[W-EEP] WSdev wiki, "EEPROM", <https://ws.nesdev.org/wiki/EEPROM>
- \[W-RTC] WSdev wiki, "Real-Time Clock", <https://ws.nesdev.org/wiki/Real-Time_Clock>
- \[W-WW] WSdev wiki, "WonderWitch" and "WonderWitch/Flash",
  <https://ws.nesdev.org/wiki/WonderWitch>,
  <https://ws.nesdev.org/wiki/WonderWitch/Flash>; Fujitsu, *MBM29DL400TC/BC*
  data sheet (linked there)
- \[W-HV] WSdev wiki, "Hyper Voice", <https://ws.nesdev.org/wiki/Hyper_Voice>
- \[L-AWE] `awesome-wsdev` curated list, <https://github.com/WonderfulToolchain/awesome-wsdev>
- \[W-HDR] WSdev wiki, "ROM header", <https://ws.nesdev.org/wiki/ROM_header>
- \[T-SUITE] `ws-test-suite` README, <https://github.com/asiekierka/ws-test-suite>
- \[T-CPU] `WSCpuTest` README (v0.7.6), <https://github.com/FluBBaOfWard/WSCpuTest>
- \[T-TIME] `WSTimingTest` README (v0.4.0), <https://github.com/FluBBaOfWard/WSTimingTest>
- \[T-HW] `WSHWTest` v0.2.3, [README.md:11-55](https://github.com/FluBBaOfWard/WSHWTest/blob/41f94fdab20d706b4ed17d3677e84862d45a6b6e/README.md#L11-L55)
