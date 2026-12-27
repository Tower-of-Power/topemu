<!-- SPDX-License-Identifier: MPL-2.0 -->
# Magnavox Odyssey² / Philips Videopac: research

- **Date:** 2026-12-23
- **Slug:** `odyssey2`. Unknowns: U-4180..U-4239.
- **Status:** research note for the plan in [plan.md](plan.md). No code.
- **Scope:** the console family: Magnavox Odyssey² (North America), Philips
  Videopac G7000 and its rebadged European models, the Brazilian Philips
  Odyssey, and the Videopac+ G7400 as a later console model. The C7420 Home
  Computer Module is a computer add-on and is out of scope (owner rule:
  consoles only).

**Provenance.** This note uses documentation-class sources only: the Intel
MCS-48 manual and data sheets, Daniel Boris's hardware notes, enthusiast
hardware documentation, encyclopedias and emulator *documentation* pages. Its
author opened no emulator source, no HDL, no vendor source and no firmware
listing. A few facts (the chess module's processor and memory sizes, a list of
opcode differences of other MCS-48 family members, a claim about which video
registers stay writable) reached the research only as search-engine extracts
of comments in an emulator's source. They are marked **extract only** or left
out, are not used as evidence, and must be confirmed from service manuals, data
sheets or the source itself before they are relied on. Two of the enthusiast sources say
that their authors studied the firmware or an emulator's notes before testing
on hardware (\[2], \[15]); their statements are used as hardware observations.

**Confidence levels** follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):
`official` (manufacturer document), `corroborated` (two independent
documents), `single-source (<name>)`, `inferred` (follows from the cited facts,
reasoning given) and `unverified` (recalled or seen only as a search extract;
a ticket must confirm it before code depends on it).

References are numbered in [References](#references).

## 1. Console models and regions

| Model | Region, year | Video | Differences that matter to an emulator | Confidence |
|---|---|---|---|---|
| Magnavox Odyssey² | North America, 1978 | NTSC, 8244 | Base machine | corroborated \[1]\[6] |
| Philips Videopac G7000 | Europe, 1978–79 | PAL, 8245 | 312 lines, different clock ratio between CPU and video chip | corroborated \[2]\[6] |
| Philips Videopac C52 | France | PAL-timed, RGB (Péritel) output | Its own firmware dump (`c52`) with a French character order | corroborated \[6]\[9] |
| Radiola Jet 25, Schneider 7000, Siera G7000 | Europe | as G7000 | Rebadged. Which firmware each carries is `unverified`; treat as G7000 (Jet 25 probably as C52) | single-source \[6] |
| Philips G7200 | Europe, 1983 | as G7000 | Built-in monochrome monitor; same board behaviour | single-source \[6] |
| **Philips Odyssey (Brazil)** | Brazil (also Peru), May 1983 | PAL-M colour, 60 Hz | See [section 1.1](#11-the-brazilian-philips-odyssey) | corroborated \[7]\[8] |
| Odyssey² (Japan) | Japan, 1982 | NTSC | Imported US machines with local labels; no hardware difference known | single-source \[10] |
| Philips Videopac+ G7400 | Europe, 1983 | PAL, 8245 + EF9340/EF9341, RGB | Second video layer behind the 8245 picture, more RAM, distinct 1 KiB firmware | corroborated \[11] and §2.7 |
| Brandt Jopac JO7400 | France, 1983 | as G7400 | Licensed G7400 with its own firmware dump (`jopac`) | corroborated \[9]\[11] |
| Odyssey³ Command Center | North America, shown 1983, never sold | NTSC G7400 relative | Prototype only. Out of scope | corroborated \[6]\[12] |

### 1.1 The Brazilian Philips Odyssey

The owner asked for the Brazilian machine by name. What the documents say:

- Philips do Brasil sold the console as **Odyssey** (no "2": the first
  Magnavox Odyssey was never sold there) from 1983, built in the Manaus free
  trade zone. `corroborated` \[7]\[8].
- The hardware is described as nearly identical to the North American
  machine: two black hardwired joysticks, the raised logo without the "2"
  and a different power supply. The model with removable controllers was not
  sold in Brazil. `corroborated` \[7]\[10].
- Brazil's colour system is PAL-M: NTSC scanning (525 lines, 60 Hz fields)
  with PAL colour encoding on a 3.575611 MHz subcarrier. `official` (ITU-R
  BT.470) for the standard; that the console follows it is `inferred`.
- **Not documented:** the crystal frequency (an NTSC 7.15909 MHz crystal with
  a separate PAL-M encoder, or a crystal derived from the PAL-M subcarrier,
  which would change every clock by −0.11 %), the marking of the video chip
  (8244 expected because of the 262-line raster), the encoder circuit, and
  whether the firmware differs from the North American dump. Filed as
  **U-4180**.
- **Contract until U-4180 is settled:** the Brazilian model is the North
  American machine (8244, 262 lines, North American firmware hash) with its
  own model tag, its own name in the product text and the Brazilian library
  names in the database. The model tag exists from the first machine ticket
  so a measured clock can be added without a state-format change.

### 1.2 The Brazilian library

- About 60 cartridges were released by Philips do Brasil between 1983 and
  1985, with catalogue numbers that follow the European Videopac numbers.
  `corroborated` \[7]\[8].
- Titles were localised into Portuguese on the box and manual. A source says
  only the names changed, which implies ROM images identical to another
  region's; no hash comparison was found. `unverified`: the database ticket
  compares hashes and records Brazilian dumps that differ.
- A few cartridges are known only from Brazil (one night-flight game
  programmed in Europe and one skeet-shooting game are the documented
  examples), and Brazil received the third-party conversions that were rare
  elsewhere. `single-source (odyssey2.info)` \[7].
- Never sold in Brazil: the Voice (a local third-party version was shown in
  1984 and not released), the educational Voice titles and the chess module.
  `corroborated` \[7]\[8]. A Brazilian model therefore accepts the Voice as an
  optional part like every other model; it is simply absent from the
  Brazilian catalogue view.
- The game database carries one row per regional release with the regional
  name, so that a Brazilian user finds a game under the name on their box.

## 2. Hardware inventory

### 2.1 Processor: Intel 8048 (MCS-48)

| Item | Value | Confidence |
|---|---|---|
| Part | Intel 8048 (NMOS, 1 KiB mask ROM, 64 bytes RAM, 27 I/O lines) | official \[3] |
| Program memory | 12-bit program counter, 4 KiB, in two 2 KiB memory banks selected by `SEL MB0/MB1` | official \[3] |
| Data memory | 64 bytes internal (registers, 8-level stack, 32 general bytes); 256 bytes external through `MOVX` | official \[3] |
| Timing | Oscillator ÷3 = state clock; 5 states per machine cycle; **one machine cycle = 15 oscillator periods**; instructions take 1 or 2 machine cycles | official \[3] |
| Timer | 8-bit up counter. Timer mode: one count per 32 machine cycles. Counter mode: one count per high-to-low edge on T1 | official \[3] |
| Interrupts | External `INT` (level, vector 3) and timer overflow (vector 7); one level, no nesting until `RETR` | official \[3] |
| Test inputs | T0, T1 (conditional jumps), plus `INT` through `JNI` | official \[3] |

Points the manual leaves open, each of which the processor crate records:
the decimal-adjust corner cases, `MOVP3` executed from the upper memory bank,
the page used by a conditional jump whose operand is the last byte of a page
(the manual states it for `DJNZ` and `MOVP` only), whether `ANL`/`ORL` on a
port combine with the latch or the pins, the cycle count of interrupt entry,
the position of the read and write strobes inside the cycle (in a timing
figure that was not readable as text), and the undefined opcodes. U-4199 to
U-4203.

The firmware lives in the 8048's mask ROM at program addresses `$000–$3FF`.
Cartridge code is fetched through the 8048's external program-memory mode at
`$400` and above. `corroborated` \[1]\[2].

### 2.2 Clock tree

| Clock | NTSC (Odyssey²) | PAL (G7000) | Confidence |
|---|---|---|---|
| Crystal | 7.159090 MHz (exactly 315/44 MHz, twice the colour subcarrier) | 17.734475 MHz (four times the PAL subcarrier) | single-source \[5], with the same dividers in a forum post |
| Video chip clock | crystal ÷ 2 = 3.579545 MHz | crystal ÷ 5 = 3.546895 MHz | single-source \[5] |
| 8048 oscillator input | 5.369318 MHz = crystal × 3/4 | 5.911492 MHz = crystal ÷ 3 | single-source \[5]; how the NTSC board produces 3/4 is U-4181 |
| Machine cycle | oscillator ÷ 15 = 357,954.5 Hz = **10 video-chip clocks** | oscillator ÷ 15 = 394,099.4 Hz = **9 video-chip clocks** | inferred from the two rows above and \[3] |
| Scan line | 228 video-chip clocks (horizontal counter `$00–$E3`) = 342 oscillator periods = 22.8 machine cycles | 228 video-chip clocks = 380 oscillator periods = 25.33 machine cycles | single-source \[2], consistent with the sound rates; Boris gives "23 cycles, approximate" \[1] |
| Lines per frame | 262 (non-interlaced), 22 of them vertical blank | 312, 72 of them vertical blank | corroborated \[1]\[2]; exact count and any field-to-field variation is U-4182 |
| Machine cycles per frame | 5,973.6 | 7,904 | inferred |
| Frame rate | 3,579,545 / (228 × 262) = 59.92 Hz | 3,546,895 / (228 × 312) = 49.86 Hz | inferred |

Notes.

1. The integer ratios make one tick grid per region enough: with the crystal
   period as the unit, NTSC has video clock = 2, oscillator = 4/3 (see
   U-4181), machine cycle = 20; PAL has oscillator = 3, video clock = 5,
   machine cycle = 45. A grid of crystal ÷ 1 for PAL and crystal × 3 for NTSC
   (so the oscillator period is 4 ticks, the state clock 12, the video clock
   6 and the machine cycle 60) keeps every edge an integer.
2. A scan line is not a whole number of machine cycles in either region, so
   the phase between the 8048 and the raster drifts line by line and repeats
   every 5 lines (NTSC) or 3 lines (PAL). Mid-screen effects in the library
   are written against this drift. `inferred`.
3. Boris's "1.79 MHz divided by 5" \[1] is the same machine cycle seen from
   the state clock (5.369318 ÷ 3 = 1.789773 MHz).
4. The SP0256 in the Voice has its own crystal (section 2.9).
5. On the G7400 the processor and the video chip have separate clock sources
   with the same nominal frequencies and no fixed phase. `single-source` \[2].

### 2.3 Video and sound: Intel 8244 (NTSC) / 8245 (PAL)

One custom Intel chip generates the picture, the sound, the interrupts and
the line pulses. The 8048 reaches it with `MOVX` at addresses `$00–$FF` while
P1 bit 3 is low. `corroborated` \[1]\[2].

| Address | Function | Access |
|---|---|---|
| `$00–$0F` | Four sprites, 4 bytes each: Y, X, attributes, unused | write (see note 3) |
| `$10–$3F` | Twelve single characters, 4 bytes each: Y, X, character-ROM pointer low, colour and pointer bit 8 | write |
| `$40–$7F` | Four quad characters, 16 bytes each (four characters of 4 bytes) | write |
| `$80–$9F` | Sprite shapes, 8 bytes per sprite, one row per byte | write |
| `$A0` | Control: b0 line-interrupt enable, b1 beam position (1 = registers follow the beam, a 1→0 change latches them; measured \[15], against the wording of \[1]), b2 sound-interrupt enable, b3 grid on, b4 external overlap enable (unused on the base console), b5 foreground on, b6 dot grid, b7 grid fill | read/write |
| `$A1` | Status: b0 horizontal-active flag, b1 position-strobe state (mirrors `$A0` b1 \[15]), b2 sound needs service, b3 vertical-blank flag, b6 external overlap, b7 character overlap | read |
| `$A2` | Collision: write selects the objects to test, read returns what they met. b0–b3 sprites 0–3, b4 vertical grid, b5 horizontal grid and dots, b6 external input, b7 characters | read/write |
| `$A3` | Colour: b0–b2 grid colour (blue, green, red), b3–b5 background colour (blue, green, red), b6 grid luminance. May be written mid-frame | write |
| `$A4`, `$A5` | Beam Y and X; follow the beam, or hold the value latched by `$A0` b1 | read |
| `$A7–$A9` | 24-bit sound shift register | read/write |
| `$AA` | Sound control: b0–b3 volume, b4 noise, b5 shift rate (0 = 983 Hz, 1 = 3933 Hz), b6 recirculate, b7 enable | write |
| `$C0–$C8` | Horizontal grid segments: one register per column (9), bits 0–7 = horizontal lines 0–7 from the top (\[2]; \[1] words it the other way round) | write |
| `$D0–$D8` | Horizontal grid segments of the ninth line, one register per column, bit 0 only | write |
| `$E0–$E9` | Vertical grid segments: 10 lines, bits 0–7 = rows 0–7 | write |

Notes, each a behaviour the implementation needs:

1. **Objects.** Sprites are 8×8, one colour, with a double-size bit and two
   half-pixel shift bits (whole sprite, and even rows only); shape bit 0 is
   the leftmost pixel and attribute bits 3–5 are red, green, blue. Characters come
   from a 64-character ROM inside the chip, 8 pixels wide and 7 lines high.
   A quad shows four characters 16 pixels apart and takes its position from
   its last character. The grid has 9 columns and 8 rows of cells, with
   optional dots at the intersections and a fill mode. `corroborated` \[1]\[2].
   The priority order between sprites, characters, quads and the grid, the
   cell size and the screen origin are not in the documents read: U-4183.
2. **Character pointer.** A character entry holds a 9-bit pointer into the
   character ROM, not a character number. The chip adds the line counter to
   it, so the program stores `8 × character − Y / 2` (modulo 512), and a
   character stops when the low three bits of the running pointer wrap. This
   is the "confusing interaction" Boris mentions \[1]; the formula is
   `single-source` \[2]. A quad draws all four characters for the number of
   lines of its last one, and a character that runs past its end continues
   into the next ROM entry after one blank line \[2]. Edge cases: U-4183.
3. **Write protection.** Sprite and character registers can only be changed
   while `$A0` bit 5 is 0, and grid registers while bit 3 is 0. Programs turn
   the display off, write, and turn it on again. With bit 5 set, writes are
   ignored and reads of character registers return garbage \[2]. Whether
   vertical blank alone unlocks them, and whether sprite shapes follow the
   same rule, is U-4184. `corroborated` \[1]\[2] for the rule.
4. **Colours.** Eight hues by two luminance levels. Sprites and characters
   use a 3-bit colour with a fixed (high) luminance and a bit order (red low)
   different from the grid and background fields (blue low). The background
   is always dark and the grid follows `$A3` bit 6; clearing port 1 bit 7
   makes the dark colours bright \[2]. No measured RGB values were found for
   either chip: U-4185.
5. **Collisions.** For each pixel the chip knows which object classes are
   drawn. `$A2` holds a mask of objects to test; while the frame is drawn,
   whenever a selected object shares a pixel with another object, the bit of
   the other object is set in the result. The result is valid in vertical
   blank and cleared by reading it. The exact clear moment, whether a write
   of the mask clears the result, and collisions of objects that are behind
   the visible priority are U-4186. `corroborated` \[1]\[2] for the outline.
6. **Overlap.** Characters and quads that overlap in the same lines corrupt
   each other (the chip reuses one ROM address path), and status bit 7
   reports it. The picture this produces is U-4187.
7. **Sound.** A 24-bit shift register is clocked at line rate ÷ 16 or ÷ 4
   (983 Hz and 3933 Hz on NTSC: 15,699.8 Hz ÷ 16 = 981.2 Hz, so the names are
   nominal). The bit shifted out drives the output at the 4-bit volume; with
   recirculation it re-enters at the top; with noise on, a pseudo-random
   source replaces or modulates the recirculated bit. The polynomial, where
   the noise enters and when "sound needs service" is raised are U-4188.
   `corroborated` \[1]\[2] for the outline.
8. **Beam registers.** `$A5` reads the horizontal counter (`$00–$E3`, one
   count per chip clock) and `$A4` the line counter, which increments when
   the horizontal counter passes `$CE`→`$CF`, is 0 at the end of vertical
   blank, counts to `$F7` and holds `$F7` through vertical blank. In follow
   mode Y reads correctly only after X has been read. Measured on hardware
   \[15]. Their offset against the visible picture is U-4189.

### 2.4 Interrupts and the lines between the 8244 and the 8048

| 8048 pin | Driven by | Use | Confidence |
|---|---|---|---|
| `INT` | 8244 interrupt output | Vertical blank (always), horizontal blank when `$A0` b0 is set, sound service when `$A0` b2 is set. Acknowledged by reading `$A1` | corroborated \[1]\[2] |
| `T1` | 8244 blanking output | Pulses once per line during the picture and stays high from vertical sync through vertical blank. In counter mode the 8048 timer counts lines (one count at the end of each horizontal blank), and its overflow interrupt is the programmable line interrupt | corroborated \[1]\[2] |
| `T0` | Cartridge connector pin 1 | Free on the base console; the Voice drives it with the speech chip's "load request" | single-source \[1] |
| `RESET` | Keyboard RESET key | Not in the key matrix | single-source \[1] |

This is where accuracy is decided: the dot at which each pulse rises and
falls, when the 8048 samples `INT` and T1 inside its 5-state machine cycle,
and the latency between a `MOVX` write strobe and the pixel where the chip
uses the new value. Boris gives only approximate figures (vertical blank
flag high for 40 µs at the start of blanking; 22 lines of blanking; 12 µs of
horizontal blank) \[1]. Filed as **U-4190** (pulse geometry) and **U-4191**
(write latency); the MCS-48 side (sample points of `INT` and T1, and the
strobe position of `RD`/`WR` in the cycle) is `official` \[3] and goes into the
processor crate's header.

### 2.5 Memory map and port wiring

Program memory (12-bit address, `PSEN` fetches):

| Range | Content |
|---|---|
| `$000–$3FF` | Firmware in the 8048 mask ROM |
| `$400–$FFF` | Cartridge. A10 is not on the connector, so each cartridge bank is addressed with A0–A9 and A11 |

External data memory (`MOVX`, 8-bit address), selected by port 1:

| P1 bits | Selected | Confidence |
|---|---|---|
| b3 = 0, b4 = 1 | 8244/8245 registers `$00–$FF` | single-source \[1], corroborated \[2] |
| b4 = 0, b3 = 1 | External RAM, 128 bytes at `$00–$7F` \[1]. Writes to `$80–$FF` are registers of add-ons and cartridge boards; what the base console returns there is U-4192 | single-source \[1] |
| b3 = 0, b4 = 0, b6 = 1 | Copy mode: reads come from RAM, writes go to the 8244 | single-source \[1] |
| b3 = 1, b4 = 1 | Neither: `INS A,BUS` reads the selected joystick | single-source \[1] |

Port 1 (all outputs): b0, b1 cartridge bank select; b2 keyboard scan enable
(active low); b3 video chip enable (active low); b4 external RAM enable
(active low); b5 not connected on the base console (selects the second video
chip on the G7400, `inferred` \[1]\[11]); b6 copy mode; b7 luminance
enable. `single-source` \[1].

Port 2: b0–b2 select the keyboard row (and, with values 0 and 1, the
joystick on the bus); b4 low = a key is down in that row; b5–b7 = its column.
Bits 0–3 also carry program address bits 8–11 during every external fetch,
which is why the keyboard and the joysticks can only be read by code that
runs from the internal ROM. `single-source` \[1], consistent with `official`
\[3] for the address multiplexing.

Keyboard: 6 rows × 8 columns, 48 keys, plus RESET on the reset pin. Matrix in
\[1] appendix A. Joysticks: active-low up, right, down, left on bits 0–3 and
the button on bit 4. Which physical joystick is selected by row value 0 and
by row value 1 is stated two ways inside \[1]; U-4193.

### 2.6 Cartridges

- Connector: 2 × 15 contacts carrying D0–D7, A0–A9, A10 (present but not
  used by standard cartridges), A11, `PSEN`, `WR` (gated by P1 b6), P1 b0,
  P1 b1, P1 b4, T0, an active-high RAM enable and power. `single-source` \[1].
- Standard sizes are 2, 4 and 8 KiB. P1 b0 selects between two banks and P1
  b0 + b1 between four. The program controls the bank lines itself, so
  "banking" is ordinary port output. `corroborated` \[1]\[6].
- Because standard boards ignore A10, a bank holds 2 KiB: processor
  addresses `$400–$7FF` read ROM offset `$000–$3FF`, `$800–$BFF` read
  `$400–$7FF`, and `$C00–$FFF` mirrors `$800–$BFF`. All port lines are high
  after reset, so the machine starts in the highest bank. A board that
  decodes A10 holds 3 KiB per bank (12 KiB at most). `single-source` \[2].
- Two European titles use a 4 KiB ROM wired to A0–A11 that can also be read
  as data with `MOVX` while P1 b1 is high, with the upper address bits taken
  from port 2. Four late European titles (12 and 16 KiB) add a latch: an
  external-RAM write to `$80–$FF` stores D0–D2 as a bank number that applies
  while P1 b0 is low. `single-source` \[2]. The dump layout per size and the
  bank seen while P1 b0 is high are U-4194.
- Cartridges with special hardware: the chess module (section 2.10), Voice
  titles with their own speech ROM (section 2.9), and Videopac+ cartridges
  that carry code for both machines (section 2.11).

### 2.7 Firmware

Cartridges call into the firmware by address and rely on its interrupt
handlers. A slot requires the exact length and SHA-1 of the raw image.
The MD5 column comes from the libretro documentation \[9].

On 2026-12-27 we computed the lengths, CRC-32 and SHA-1 below from the
owner's collection. All four loose processor images matched the corresponding
uncompressed No-Intro archive members. Both character tables and both Voice
images came from uncompressed MAME archive members. All eight agree with
MAME `43299ee947b34307404b8c726a19cefd1357d1ad`
(`src/mame/philips/odyssey2.cpp:908-932`, `src/devices/video/i8244.cpp:105-109`,
`src/devices/video/ef9340_1.cpp:47-50`, `hash/videopac.xml:1686-1695`).
The hardware provenance of the latter four remains `single-source (MAME)`.

| Reference name | Machine / part | Bytes | MD5 \[9] | CRC-32 | SHA-1 |
|---|---|---|---|---|---|
| `o2bios.rom` | Odyssey², G7000, Brazilian Odyssey (assumed, U-4180) | 1,024 | `562d5ebf9e030a40d6fabfc2f33139fd` | `8016a315` | `b2e1955d957a475de2411770452eff4ea19f4cee` |
| `c52.rom` | Philips C52 (France) | 1,024 | `f1071cdb0b6b10dde94d3bc8a6146387` | `a318e8d6` | `a6120aed50831c9c0d95dbdf707820f601d9452e` |
| `g7400.bin` | Videopac+ G7400 (M3) | 1,024 | `c500ff71236068e0dc0d0603d265ae76` | `e20a9f41` | `5130243429b40b01a14e1304d0394b8459a6fbae` |
| `jopac.bin` | Jopac JO7400 (M3) | 1,024 | `279008e4a0db2dc5f1c048853b033828` | `11647ca5` | `54b8d2c1317628de51a85fc1c424423a986775e4` |
| `charset_i8244.bin` | 8244 / 8245 internal character ROM (U-4195) | 512 | — | `b46a3f31` | `415382715455b47b69401b3d60bd8f0036dd7fef` |
| `charset_ef9340_1.rom` | G7400 and Jopac additional EF9341 character table (U-4207) | 2,560 | — | `8de85988` | `f8e3892234da6626eb4302e171179ada5a51fca8` |
| `sp0256b-019.bin` | The Voice internal speech ROM (optional) | 2,048 | — | `4bb43724` | `49f5326ad45392dc96c89d1d4e089a20bd21e609` |
| `spr128-003.bin` | The Voice module serial speech ROM (optional) | 16,384 | — | `509367b5` | `0f31f46bc02e9272885779a6dd7102c78b18895b` |

The collection has no separately identified Brazilian processor image
(U-4180). For all six models the 8244/8245 slot accepts the table above.
O2Hawk's alternate table (CRC-32 `b4f122b1`, SHA-1
`16d88d15fda6bbca8fea8f407d0fba234b3bbc1d`) remains unconfirmed (U-4195).
The EF9341 image is a data-sheet reconstruction pending a comparison with
silicon (U-4207). Both Voice ROMs are required only with the module fitted
(section 2.9). The Odyssey³ prototype is out of scope.

### 2.8 Controllers

Two 8-way digital joysticks with one button each. Early units have
detachable joysticks and later ones hardwired; there is no behavioural
difference. Several titles expect the first player on the other joystick, so
the host needs a one-press swap. `corroborated` \[6]\[9]. The membrane keyboard
is part of the console and many titles need it (game selection after the
"SELECT GAME" prompt at least). Regional keyboards differ in legends only as
far as the documents go (`unverified` for the French and Brazilian legends);
the G7400 adds keys (`unverified` matrix, U-4198).

### 2.9 The Voice

- North American add-on (1982) that sits between console and cartridge. Not
  released in Europe; a Brazilian third-party version was shown and never
  sold. `corroborated` \[6]\[7].
- General Instrument SP0256B speech processor with an internal speech ROM,
  plus an external serial speech ROM inside the module holding three more
  banks, plus an optional speech ROM on the cartridge. `single-source` \[1].
  The SP0256 itself is documented by its General Instrument data sheet \[4]
  (`official`): a 12-pole lattice filter synthesiser driven by a micro-coded
  controller that reads an allophone/phrase bit stream.
- Bus: external `MOVX` writes at `$80–$FF` with the RAM selected reach the
  module. Data bit 5 = 0 holds the speech chip in reset; `$E4` selects the
  internal bank, `$E8–$EA` the module's banks, `$EB–$EF` a cartridge bank;
  a write to `$80–$DF` or `$F0–$FF` starts the phrase at that address. T0
  reads the chip's load-request line. `single-source` \[1].
- Clock crystal (3.12 MHz is the data-sheet value for the SP0256; whether
  the module uses it is `unverified`), the part number of the serial ROM and
  the mixing level against the console sound: U-4196.
- About nine titles use it; at least one carries its own speech ROM
  (`unverified` which). Speech ROM dumps are identified by SHA-1 from the
  owner's dumps; none is published in a documentation-class source.
- Implementing the SP0256 needs the data sheet's instruction format for the
  speech ROM. Playing recorded samples instead (what one reference emulator
  does \[9]) is rejected in the plan.

### 2.10 The chess module (C7010)

- European add-on (1983): a box on top of the console with a cartridge-shaped
  plug, its own processor and memory, running a chess program; the console
  only shows the board and reads the keys. `corroborated` \[6]\[12].
- Processor family (National NSC800, which runs the Z80 instruction set),
  8 KiB ROM and 2 KiB RAM: **extract only** (seen only as an extract of an
  emulator comment) and repeated with a question mark by a games database.
  The Philips service manual for the C7010 \[13] is the documentation-class
  source and has the schematic with the two latches between the cartridge
  port and the second processor's bus. Addresses and handshake: U-4197.
- TopEmu already has a Z80 core. The NSC800's extra interrupt inputs and
  multiplexed bus matter only if the module uses them (U-4197).

### 2.11 Videopac+ G7400

- Same 8048 and 8245 as the G7000 plus a Thomson EF9340/EF9341 pair that
  draws a character and semigraphic layer **behind** the 8245 picture, with
  more RAM and RGB output. `corroborated` \[11].
- A per-colour transparency mask decides which 8245 colours let the second
  layer show through; the firmware sets it. The chip pair is selected with a
  port-1 line the base console leaves unconnected (P1 b5, `inferred` from
  \[1]\[11]). The latch behind the mask, the register addressing and the cell
  grid (40 × 25 cells of 8 × 10 is the data-sheet figure for the family,
  `unverified` for this pair) are U-4198.
- The EF9340/EF9341 are documented by a Thomson-EFCIS data sheet \[14]
  (`official`, not yet read).
- Enhanced cartridges (about 15 to 26 depending on the list) run on both
  machines and draw backgrounds on the G7400; four titles are G7400-only.
  `corroborated` \[6]\[12]. Some base cartridges misbehave on the G7400.
- **Affordability:** the G7400 is a console model and is in scope, as a
  second milestone after the base machine. It adds one chip crate and one
  board variant and does not change the 8048 or 8245 work.

## 3. Library

| Group | Size | Special hardware |
|---|---|---|
| North American releases | about 50 | Voice (about 9 titles) |
| European Videopac releases | numbered 1 to about 60 | chess module (1 title), 12/16 KiB boards (late titles) |
| Videopac+ enhanced | 15 to 26 depending on the list; 4 exclusive | G7400 |
| Brazilian releases | about 60 | none beyond the standard boards |
| Third-party | 6 documented conversions from two publishers | none |
| Homebrew | active since the late 1990s; dozens of titles | some use 12/16 KiB boards and extra RAM |

`corroborated` \[6]\[7]\[12] for the orders of magnitude; the database ticket
counts from dumps. Three board-game titles ship with a physical board and no
extra electronics.

## 4. What TopEmu already has

| Need | Existing crate | Use |
|---|---|---|
| State files | `top-state`, `top-state-derive` | `Pod` scalars and `Stateful` for every new chip |
| Time | `top-time` | A new region-local domain (KERNEL-GAP: the guardian assigns the id) |
| Bus events, observers | `top-bus` | Debugger observation of `MOVX`, port and program accesses |
| Audio mix | `top-audio` | Mix of the 8244 output and the Voice |
| Cartridge identity | `top-cart`, `top-content` | Dump identification by hash and size |
| Z80 instruction set | `top-z80` | The chess module's second processor |
| Machine assembly pattern | `top-machine-a8`, `top-a8` | The model for `top-machine-odyssey2` and `top-odyssey2` |
| Debugger | `top-host-api`, `top-probe`, `top-session` | Family extension in `debug/family/odyssey2.rs` |

New: an MCS-48 processor crate (no existing core is related), the 8244/8245
chip crate, an SP0256 crate, an EF9340/EF9341 crate, the family board crate
and the machine crate.

## 5. Test software

| Suite | Content | Licence | Use |
|---|---|---|---|
| Our own MCS-48 vectors | No public single-step suite for the 8048 was found. Generated from the Intel manual's instruction descriptions, per opcode | ours | Processor crate |
| Service test cartridge (Philips) | Factory diagnostic for PAL machines | commercial, by hash from the owner | Keyboard, RAM, video checks |
| Homebrew developer test programs | Timing and video tests published with the enthusiast hardware documentation \[2] | per author; `unverified` | 8244 timing, when available |
| Voice phrase table | Appendix E of \[1] lists every phrase per bank | documentation | Voice bank and address decoding |

The absence of a hardware-verified timing suite is the main risk; see the
plan.

## 6. Reference emulator candidates

Named from their documentation only.

| Emulator | Licence | Trusted for | Limits |
|---|---|---|---|
| MAME (`odyssey2`, `videopac`, `videopacp` and relatives) | GPL-2.0-or-later as a whole, most files BSD-3-Clause | The most complete machine list: both video chips, the Voice with a real SP0256, the chess module, the G7400 | Scan-line renderer history; accuracy claims are per change log |
| O2EM and its libretro port | Artistic licence | Wide compatibility, G7400 mode, long use as the standard emulator | The Voice plays recorded samples; its author base and other developers do not treat it as hardware-accurate \[9] |
| O2Hawk (BizHawk) | MIT | A second, independent implementation with deterministic movies | G7400, chess and Voice incomplete |
| videopac FPGA core (and its MiSTer port) | GPL (`unverified`) | Cycle-level structure of the 8244/8245, derived from hardware analysis | HDL: may be read as evidence; no HDL transliterated |

Recommendation for the reference row in CLEAN-ROOM.md: **MAME** as the
contract where documents are silent, **O2Hawk** as the comparison, O2EM for
compatibility reports only. The plan asks the guardian to add the row; this
note does not edit the table.

## 7. Open questions

| Unknown | Question | Impact |
|---|---|---|
| U-4180 | Brazilian Odyssey: crystal, video chip marking, colour encoder, firmware identity | medium |
| U-4181 | How the NTSC board derives the 8048 clock (3/4 of the crystal) and whether its edges are evenly spaced | medium |
| U-4182 | Exact lines per frame of the 8244 and 8245, and any field-to-field variation | high |
| U-4183 | Object geometry: priority order, grid cell size and origin, lines per sprite and character row, character pointer edge cases | high |
| U-4184 | Effect of writing object or grid registers while the display-enable bits are set | medium |
| U-4185 | Reference RGB values for the 8244 and 8245 palettes | low |
| U-4186 | Collision result: clear moment, effect of writing the mask, hidden objects | high |
| U-4187 | Picture produced by overlapping characters and quads | medium |
| U-4188 | Sound: noise polynomial and tap, shift clock phase, service flag timing | medium |
| U-4189 | Beam registers: offsets and latch moment | medium |
| U-4190 | Geometry of the vertical-blank, horizontal-blank and T1 pulses in dots and lines | high |
| U-4191 | Latency from a `MOVX` write to the first affected pixel | high |
| U-4192 | External RAM size (128 or 256 bytes) and upper-half decoding | medium |
| U-4193 | Which joystick each row-select value puts on the bus | low |
| U-4194 | Dump layouts and bank latches of 12 and 16 KiB cartridges | medium |
| U-4195 | Character ROM table: source and cross-check | low |
| U-4196 | The Voice: crystal, serial ROM part, mix level | medium |
| U-4197 | Chess module: processor clock, memory sizes, latch addresses and handshake | medium |
| U-4198 | G7400: EF9340/EF9341 addressing, transparency latch, cell grid, keyboard matrix | medium |
| U-4199 | 8048: behaviour of the 26 undefined opcodes on NMOS parts | low |
| U-4200 | 8048: `DA A` when the low-digit correction carries, and when carry is set on entry | low |
| U-4201 | 8048: page of a conditional jump at a page end, `JMPP` at location 255, `MOVP3` from the upper bank | medium |
| U-4202 | 8048: `ANL`/`ORL` on ports read the latch or the pins; port 2 low nibble after an expander access | low |
| U-4203 | 8048: states of the `RD`, `WR` and `PSEN` strobes and of port output changes inside the machine cycle; interrupt entry length; `INT` and T1 sample points on the NMOS part | high |

Only the unknowns that the phase 3 code meets are filed as files in this
run; the others are filed by the ticket that first needs them.

## 8. Headless reference runs

MAME runs the console without a window and with firmware of our own, so a
comparison needs no copyrighted image. It warns about the checksums and
continues. The options are `-video none -sound none -nothrottle` with an
`-autoboot_script`; the processor traces add `-debug -debugger none`. The
machine names are `odyssey2` (8244), `videopac` (8245), `videopacf` (C52),
`videopacp` and `jopac`.

| Tool | Captures | Compared by |
|---|---|---|
| [`tools/odyssey2_oracle.py`](../../../tools/odyssey2_oracle.py) | one still picture per seed from pseudo-random video registers and character data, with the collision register and the status bits of one frame | `crates/top-i8244/tests/reference_frames.rs` for the chip, `crates/top-machine-odyssey2/tests/reference_board.rs` for the console that runs the program |
| [`tools/mcs48_oracle.py`](../../../tools/mcs48_oracle.py) | one frame of instructions per seed from pseudo-random programs: PC, A, stack pointer, port latches, internal RAM and machine cycles before each instruction | `crates/top-mcs48/tests/reference_trace.rs` |
| [`tools/odyssey2_board_oracle.py`](../../../tools/odyssey2_board_oracle.py) | the same records for programs that work the board: port latches, external RAM, video registers except those that follow the beam, held keys and joysticks, and the cartridge boards that `top-odyssey2` has, on three consoles | `crates/top-machine-odyssey2/tests/reference_board.rs` |

Each tool describes its file format and its limits. The captures are not
committed, and the tests are ignored unless they are asked for. The first
runs used MAME 0.289, a release build, while the source citations are of the
commit pinned in [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).

## References

1. Daniel Boris, *Odyssey 2 Technical Specs* V1.1, 1998.
   <https://atarihq.com/danb/files/o2doc.pdf>. Sections 1 to 7 and
   appendices A to E. Hardware study with later access to vendor documents.
2. Soeren Gust, *Videopac G7000 / Odyssey² for homebrew developers*:
   hardware page, PAL/NTSC page, chapters 5 (collisions), 9 (interrupts)
   and 10 (bank switching), tricks page, Videopac+ page. The site is offline;
   archived copy:
   <http://web.archive.org/web/20131105063118/http://soeren.informationstheater.de/g7000/hardware.html>.
   Builds on \[1] with the author's own tests on hardware. The site also
   hosted a commented firmware listing, which was not opened.
3. Intel, *MCS-48 Microcomputer User's Manual*, 1976 edition
   (<https://archive.org/details/Intel_MCS-48_Microcomputer_Users_Manual>)
   and 1978 edition (<https://archive.org/details/manuallib-id-2619470>),
   chapters 2 ("The single component MCS-48 system") and 4 ("Instruction
   set").
4. General Instrument, *SP0256 Narrator Speech Processor* data sheet.
5. Soeren Gust, PAL/NTSC page of \[2] (clock dividers, lines, vertical
   blank length). The Intel 8244/8245 data sheet exists and was not
   obtained; finding it is the first research task of the video chip ticket.
6. Wikipedia, "Magnavox Odyssey 2" and "List of Magnavox Odyssey 2 games".
   <https://en.wikipedia.org/wiki/Magnavox_Odyssey_2>.
7. William Cassidy and Marcelo Ribeiro, *Odyssey² in Brazil*.
   <https://odyssey2.info/faq/brazil/>.
8. Bojogá, *Odyssey (Philips)*.
   <https://bojoga.com.br/acervo/consoles/geracao-2/odyssey-philips/>.
9. libretro documentation, *Magnavox Odyssey 2 / Philips Videopac+ (O2EM)*.
   <https://docs.libretro.com/library/o2em/>.
10. *Other consoles*, The Odyssey² Homepage.
    <https://odyssey2.info/collect/hardware/otherconsoles>.
11. Wikipedia, "Philips Videopac+ G7400".
    <https://en.wikipedia.org/wiki/Philips_Videopac%2B_G7400>.
12. *Odyssey² and Odyssey³ FAQ*.
    <https://odyssey2.info/faq/o2o3faq/o2o3faq.txt>.
13. Philips, *C7010 service manual*.
    <https://www.manualslib.com/manual/1231580/Philips-C7010.html>.
14. Thomson-EFCIS, *EF9340 / EF9341* data sheet; SGS-Thomson, *Graphic
    Processors Data Book*, March 1989 (successor parts).
15. Daniel Boris, *Odyssey 2 X/Y position registers*, 2024, measurements on
    hardware.
    <https://dansdigitalarchaeology.blogspot.com/2024/04/odyssey-2-xy-position-registers.html>.
16. *Grokking the MCS-48 System*, a compilation of later Intel manual and
    data sheet material. <https://devsaurus.github.io/mcs-48/mcs-48.pdf>.
    Secondary; used only where \[3] is silent.
