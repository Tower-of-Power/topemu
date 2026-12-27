<!-- SPDX-License-Identifier: MPL-2.0 -->
# Gakken Compact Vision TV Boy hardware and reuse

- **Date** 2026-12-27
- **Scope** Japanese NTSC console, October 1983, and the six Gakken cartridges
  [GA][L]. Family slug `tvboy`. MAME calls the machine `ctvboy` [B].
- **Status** Initial research. The [plan](plan.md) proposes the family and
  its tickets. No epic, reference row or unknown range has been allocated.

**The processor comes out with the cartridge.** The console holds the display
generator, modulator, video RAM, controls and sound circuit. Each retail
cartridge supplies a microcontroller with the game in its own 4 KiB mask ROM.
Five have 192 bytes of working RAM and the sixth has 128. A ROM-only slot
with one fixed processor would give the last game the wrong timer and RAM
map [B][L][U][H].

**Provenance.** The evidence is the chip makers' data sheets, a Gakken
manual, the preservation report and its six published pictures, and two
pinned emulator implementations. No cartridge or character ROM was read,
no emulator was run and no hardware was measured. This note describes
behaviour. Move the relevant parts and their citations into each device's
`//!` header when implementing it.

**Confidence** follows [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).
`official` covers the named device or the manual's user-visible behaviour.
Board connections and media identifications are `single-source` unless
marked otherwise. Calculations inherit their inputs' confidence. The
relationship between the two emulator accounts of this board is unclear.
Agreement alone earns no `consensus` here. No claim is `hw-measured`.
`unknown` marks a question for §7. Proposed choices are identified separately.

## 1. Hardware inventory

| Where | Function | Evidence |
|---|---|---|
| Cartridge | Motorola MC6801U4 or Hitachi HD6801V0P, 8-bit CPU, internal program, RAM, parallel ports, timer and serial interface | `single-source` [B][L] for parts fitted, `official` [U] p. 3-131, [H] p. 861 for capabilities |
| Console | Motorola MC6847P non-interlaced video display generator (VDG), Hitachi HM6116P-4, 2 KiB shared display RAM | `single-source` [B], `official` [V] p. 1 for VDG type |
| Console | MC1372P chroma and RF modulator. The VDG supplies luminance and two colour difference signals | `single-source` [B], `official` [V] pp. 1, 22 for the interface. Exact output network unknown |
| Console | Integral stick, A, Start/B, Pause, power switch and lamp | `official` [G] pp. 4, 9–13 |
| Across the slot | External memory cycles, sync, switch scanning and one-bit audio with decay | `single-source` [B][Y]. See §§1.4 and 3 |

### 1.1 CPU, clock and bus

The 6801 extends the 6800. A and B form the 16-bit D accumulator, alongside
X, SP, PC and condition codes H, I, N, Z, V, C. Include the double-accumulator
operations, unsigned multiply, index push/pull and direct subroutine call.
Use the manufacturer's **per-cycle** address, direction and data descriptions,
including stack, wait and interrupt cycles. Instruction totals alone lose
the time of a video write (`official` [U] pp. 3-137–138, 3-160–170, Tables
1, 8–14, [H] pp. 882–892, especially Table 12).

Both reference configurations imply the NTSC colour frequency at the MCU
input and the VDG. Dividing the rounded reference rate of 3,579,545 Hz
by four gives E at 894,886.25 Hz, about 1.11746 µs per bus cycle
(`single-source` [B][Y],
divider `official` [U] pp. 3-131, 3-150–151, [H] pp. 861, 867, [V] p. 5).
A shared physical crystal, its marking, clock buffering and relative phase
are unverified. The proposed integer timing grid is in §4.

**Mode 6 is the working hypothesis** (`unknown` straps, Q1). It explains
external accesses at `1000` and `2000` while keeping the reset and interrupt
vectors in the cartridge MCU. P22, P21, P20 would sample high, high, low at
reset release. Mode 7 has no external bus, mode 5 exposes only a small
external page, mode 1 puts vectors outside the MCU, and modes 2 and 3
disable the ROM. The emulator's logical map cannot prove the straps
(`official` [U] pp. 3-137–146, Table 3 and Fig. 16, [H] pp. 869–876,
Tables 3–4 and Fig. 20, `single-source` [B][C]).

In mode 6, P4 starts as inputs with the upper address lines high. Software
enables individual A8–A15 outputs with the P4 direction register. P3 first
carries A0–A7, captured on falling AS, then data while E is high. R/W high
means read. Settle read data before E falls. At the standard U4 speed
grade the sheet gives 80 ns minimum read setup and 10 ns hold, and a
minimum 20 ns write hold. These are limits on external logic, not extra
cycles. Do not select RAM during the address portion of P3
(`official` [U] Fig. 7, pp. 3-139–141, 3-146, 3-152, [H] pp. 864–865,
871, 876).

### 1.2 Address map

Hexadecimal CPU addresses. The internal map assumes mode 6 and enabled
RAM. Internal accesses do not select a second copy in the console.
Chip rows are `official` [U] Fig. 16 sheet 4, Tables 4–5, pp. 3-152–159,
[H] Tables 1, 4 and Fig. 20 p. 876. External rows are `single-source`
[B]. Where the comparison differs see [Y] and Q2.

| Address | Read / write or selection |
|---|---|
| `0000–0001` | Direction for P1, P2, write only. One enables output, zero selects input |
| `0002–0003` | P1, P2 data. P2 has five pins, with the mode code in the upper three bits |
| `0004, 0006, 000F` | P3 resources in single-chip mode. External addresses in mode 6 |
| `0005, 0007` | P4 direction and data. Address enables and remaining input pins |
| `0008` | Timer control/status. Bits 7..5 capture, compare and overflow flags, 4..2 their enables, 1 capture edge, 0 output level |
| `0009–000E` | Counter, compare 1, capture 1, each high byte first |
| `0010–0013` | Serial rate/mode, control/status, receive data (read), transmit data (write) |
| `0014` | RAM control, including bit 6 RAM enable |
| `0015–001F` | U4 only. Alternate counter read at 15–16, controls at 17–18, status at 19, compares 2 and 3 at 1A–1D, capture 2 at 1E–1F. Reserved on Hitachi |
| `0020–003F` | External, no device identified |
| `0040–007F` | Internal RAM on U4, external on HD6801V0P |
| `0080–00FF` | Internal RAM on both. Total 192 bytes on U4, 128 on Hitachi |
| `0100–0FFF` | External, no device identified |
| `1000–17FF` | Read/write the same 2,048 bytes fetched by the VDG |
| `1800–1FFF` | No selection in [B]. [Y] maps a wider RAM window. Mirror undecided |
| `2000` | Write video control latch (§2). No readback documented |
| `2001–EFFF` | No other external target in [B]. Mirrors and undriven reads unknown |
| `F000–FFFF` | Internal cartridge mask ROM, fixed. Last 16 bytes include all vectors |

The 16-bit vectors start at `FFF0` (serial), `FFF2` (overflow), `FFF4`
(compare), `FFF6` (capture), `FFF8` (external IRQ1), `FFFA` (software
interrupt), `FFFC` (NMI) and `FFFE` (reset). Fetch the high byte first.
IRQ1 is level-sensitive and has priority over simultaneous internal
maskable requests. The U4 holds an early NMI pending until the first
stack-pointer load (`official` [U] pp. 3-147–150, [H] pp. 867–868).

### 1.3 Behaviour and quirks

1. **Part identification matters.** Motorola's selection guide [S] lists
   256 bytes for the U4. Follow the part sheet's explicit 192 bytes and
   address limits [U] pp. 3-131, 3-146, also used in [C]. The HD6801V0P
   has the smaller RAM and a single capture and compare [H] pp. 861,
   876–878. MAME uses a U4 for every image and lacks some U4 registers,
   including the second capture pair [B][C]. Keep both chip profiles.
2. **Count E edges.** Reset clears the 16-bit counter. On U4, compare
   during E low and suppress a channel for one cycle after writing its
   high byte. A capture samples on the second falling E edge after the
   selected transition. P20 and P10 feed captures, P21, P11 and P12 can
   carry compares. P10 can see its own output transition while scanning
   keys. Gate outputs with direction and timer enables. P22–P24 also
   serve the serial interface. No external serial peer is evidenced
   (`official` [U] pp. 3-152–159, board [B]).
3. **Status reads have consequences.** For the U4 primary channel, read
   status with the flag set, then read the counter high byte for overflow,
   write compare for compare, or read capture high for capture. The
   alternate counter pair avoids acknowledging overflow. A write to `0009`
   presets the U4 counter only in test mode 0. Hitachi describes that
   preset without the mode restriction. Its detailed flag descriptions
   disagree with two summaries. Start with p. 878 and test Q3
   (`official` [U] pp. 3-153–157, [H] pp. 877–878, 895).
4. **Sync is visible twice.** P17 reads HS directly. Falling FS requests
   IRQ1 for about 15 µs in the references. Model a pulse with an expiry,
   so a masked CPU can miss it. FS itself remains low for 32 lines. It
   is distinct from vertical sync and from the CPU interrupt width
   (`single-source` [B][Y], `official` [V] pp. 8, 13, 22).

### 1.4 Cartridge connector

This is a **signal map at the MCU**, with 40-pin DIP numbers from [U]
p. 3-173 and [H] p. 861 (`official`). The functions follow the proposed
mode and [B] (`single-source`). The connector contact count, numbering,
side, key, location of the low-address latch and which pins cross the edge
remain **unknown**. These numbers must not be used to wire a slot.

| MCU pins | Signals to trace |
|---|---|
| 1, 7, 21 | Ground, supply, standby supply |
| 2, 3, 4, 5, 6 | XTAL, EXTAL, NMI, IRQ1, reset |
| 8–12 | P20–P24, including mode straps and switch returns |
| 13–14, 15–17 | P10–P11 row selects, P12–P14 with no board function established |
| 18–20 | P15 sound gate, P16 waveform, P17 HS |
| 29 down to 22 | P40–P47, upper address outputs when enabled |
| 37 down to 30 | P30–P37, multiplexed low address and data |
| 38, 39, 40 | R/W, AS, E |

## 2. Picture

### 2.1 Wiring and modes

The MC6847 has pins for its mode, no CPU register file. A write at `2000`
sets D0 → GM1 (pin 29), D1 → GM0 (30), D2 → INT/EXT (31), D3 → A/S
(34), D4 → A/G (35), D5 → CSS (39). No effect is known for D6 or D7.
GM2 (27) stays low in the reference. INV (32) follows bit 6 of **each
display byte**, independently of the latch. A/S is a latch bit, so a
character's bit 7 cannot select semigraphics by itself. The VDG fetch
address wraps to eleven bits (`single-source` [B][D][Y], pin numbers
`official` [V] p. 1). The physical GM2 strap and external character
source are Q4.

| Selection | Result with GM2 low | Bytes per row × rows | Dots per logical pixel |
|---|---|---|---|
| A/G low, A/S low | 32 × 16 characters, 8 × 12 cells, internal or external pattern by INT/EXT | 32 × 16 | Internal 5 × 7 glyph within cell |
| A/G low, A/S high, INT/EXT low | SG4, 2 × 2 blocks per cell | 32 × 16 | 4 × 6 |
| A/G low, A/S high, INT/EXT high | SG6, 2 × 3 blocks per cell | 32 × 16 | 4 × 4 |
| A/G high, D1 D0 = 00 | CG1, 64 × 64, four colours | 16 × 64 | 4 × 3 |
| A/G high, D1 D0 = 01 | CG2, 128 × 64, four colours | 32 × 64 | 2 × 3 |
| A/G high, D1 D0 = 10 | RG1, 128 × 64, two colours | 16 × 64 | 2 × 3 |
| A/G high, D1 D0 = 11 | RG2, 128 × 96, two colours | 16 × 96 | 2 × 2 |

Formats are `official` [V] Table 1 and pp. 18–22, selection derived from
[B]. CG3, RG3, CG6 and RG6 need GM2 high and 3 or 6 KiB for a full
unaliased picture. Do not expose those as normal console modes. Likewise
a selectable external-text pin does not establish a second character ROM.

**What games show.** Each of the six example frames in [GA] has four
colours in the 256 × 192 active area. With the top left of that area at
(58, 25) in the published 372 × 243 pictures, the greatest common divisor
of the horizontal colour-change positions is two dots, and that of the
vertical changes is three lines. This fits **CG2**, including edges that
CG1 cannot place. The pictured *Excite Invader* and *Chitaikuu Daisakusen*
use the buff set, the other four the green set. [G] pp. 5–8 also shows
both colour sets within one game. This is a `single-source` inference from
published frames, with no evidence of every screen or a physical latch
trace. See Q4.

### 2.2 Fetch, colour and timing

1. **Address before display.** A display byte lasts four VDG clocks in
   text, SG and CG2, eight in CG1, RG1 and RG2. Supply the first byte one
   such interval ahead of the visible window. Reload the row for repeated
   lines, preserving mid-line changes. In CG2 the byte for pixel (x, y)
   is at offset `32 × y + floor(x / 4)`, most significant pair on the left.
   The bottom right pixel uses the low pair at `17FF` (`official` [V]
   Figs. 6, 21–22, pp. 20–22, address based on [B]).
2. **Colours.** Pairs 0–3 select green, yellow, blue, red with CSS low,
   buff, cyan, magenta, orange with CSS high. Resolution modes put green
   or buff on black. Text uses green or orange with inversion. SG4 uses
   bits 3..0 for lit blocks and 6..4 for colour. SG6 uses bits 5..0 for
   blocks and CSS with 7..6 for colour. Borders are black for text and
   SG, green or buff for graphics. Blanking is a distinct signal. Preserve
   colour codes before TV decoding. Frequency, pattern and phase can
   produce composite artefacts, particularly in dense two-colour modes.
   Neither an RG6 artefact palette nor measured TV Boy RGB values follow
   from the data sheet (`official` [V] pp. 9, 11, 14, 20–22, Q5).
3. **NTSC.** [V] Figs. 8, 10, 13–14 specify 262 non-interlaced lines,
   128 colour periods of active video per line, 42 of horizontal blanking
   and a nominal 227.5 periods per line. [D] reports computer timing
   evidence for 228 and [B] uses it. Follow the latter provisionally
   (`single-source`, Q6). That gives 57 E cycles per line, 14,934 per
   field, about 59.923 Hz. Relative to the first top border line, the
   working raster is 25 top, 192 picture, 26 bottom, 6 retrace and 13
   vertical blank lines. This follows the labelled components of [V]
   Fig. 13 and [D]. Their visible sum is 243 even though the figure also
   prints 242. The reference shows 58 border dots on either side of the
   picture and omits the other 84 dots of each 456-dot line. Its HS is
   low for the final 16 of 228 clocks measured from HS rise [D].
4. **Shared RAM.** With MS low the VDG releases the address lines.
   Motorola illustrates borrowing the RAM and identifies the FS-low
   interval as safe. This does not establish a SAM, wait generator or
   exact multiplexing circuit in the TV Boy (`official` [V] pp. 5, 8,
   13–14, 22). [B] exposes shared storage with no explicit CPU stall.
   Begin with no added wait, sample at each VDG fetch and test collisions
   separately. Same-edge priority, lost data and visible snow are Q7.

## 3. Controls and sound

The right-hand T-shaped stick has A. The left grip carries Start/B. A
separate Pause button is on the body. The player selects one or two
players with the stick and starts with B. In *Chitaikuu Daisakusen*, A
fires a missile and B drops a bomb. Players alternate on these controls
(`official` [G] pp. 4, 9–11, 13). Keep B and Start on the same electrical
contact and Pause separate from the host pause command.

| Selected low | P21 | P22 | P23 | P24 |
|---|---|---|---|---|
| P10 | A | Start/B | Pause | No switch identified |
| P11 | Up | Down | Left | Right |

Read a pressed switch as zero on P2. With neither row selected the four
returns read high. With both selected a closed switch on either row wins
(`single-source` [B]). [Y] agrees on the two actions and directions but
omits the Pause return. Sample actual pin levels after direction and
peripheral overrides. Reset straps and the electrical behaviour of
multiple contacts need checking (Q1, Q8).

**Sound** (`single-source` [B][Y]). P16 supplies the waveform. P15 high
restores full volume and holds it. Its falling edge starts decay, with
the first attenuation on release and subsequent steps one millisecond
apart. The reference's amplitude ratio per step is 100/101, equivalent
to about 100.5 ms to reach 1/e. That is a comparison target, no evidence
of measured R or C. Preserve waveform edges during the tail and cancel
decay on reassertion. Neither pin is a timer compare output [U][H].
Software can time port writes with the timer. No separate tone generator,
specific filter corner or loudspeaker versus TV route was established (Q9).

## 4. What TopEmu already has

Inventory at `34fae6dddc09aebd9e27c32ef57a6676b628dbb6` [T]. No 6800,
6801, 6803, 6809 or 6847 implementation was found in the workspace
manifests or chip sources. The names `top-m68000`, `top-m68020` and
`top-scc68070` refer to a different processor family. No existing CPU
or display engine supplies this instruction set or pin interface.

| Boundary proposed | Responsibility |
|---|---|
| `top-m6801`, new chip | One 6801 execution engine with U4 and HD6801V0P profiles. Internal decode, direction, timer, SCI, mode pins and bus phases belong here. No dependency on a second `top-m6800` chip. A future 6800 or 6803 can share the engine by profile after checking its cycle tables |
| `top-mc6847`, new chip | VDG pins, scan counters, fetch requests, character mask input, colour codes and sync edges. The caller supplies data. No console address mask or CPU |
| `top-cart`, existing chip | Validate the raw program. Keep one compiled inventory mapping (length, SHA-1) to MCU with the source pin from §5. Return board facts without file access or host dependencies |
| `top-tvboy`, new family | Cartridge MCU, VDG, 2 KiB RAM, decode, switch matrix, IRQ shaping and mono envelope. Own all cross-chip wiring |
| `top-machine-tvboy`, new machine | Compose on `top-core`, implement event order and cuts, deliver fields and 48 kHz frames, validate attachments and state |
| `top-systems` and host | Re-export the assembly. The host resolves hardware and firmware before construction. Session input, runtime declaration, debugger and desktop follow [T][A] |

**Reuse prospects** (`single-source` [X]). TRS-80 Color Computer 1/2,
Dragon 32/64, Acorn Atom, Laser 200, TRS-80 MC-10 and the original Matra
Alice are candidates for the VDG. Keep PAL timing, SAM arbitration, address
wiring and character selection outside the TV Boy contract. The original
NEC PC-6001 needs investigation of the Mitsubishi M5C6847P variant. Do not
promise identical silicon or extend this claim to later Alice or PC-6001
models.

**Kernel gaps.** None identified in the scheduler. Propose the fixed
`DomainId::Pcfx` rate of 26,460,000,000 ticks/s, as in ADR-0046 §2 [T][A].
Reuse the tag, rate and checked time operations. Define TV Boy periods
locally. In particular, `PcfxTimebase::LINE` would give 227.5 colour
clocks. The nominal 315/88 MHz is about 0.127 ppm above the rounded
reference rate. Compare edges by cycle count.

| Interval proposed for TV Boy | Ticks |
|---|---:|
| Dot / colour clock / E cycle | 3,696 / 7,392 / 29,568 |
| Line (228 clocks) / field (262 lines) | 1,685,376 / 441,568,512 |
| IRQ pulse (15 µs) / decay step (1 ms) | 396,900 / 26,460,000 |
| Output sample (48 kHz) | 551,250 |

Advance between events. Accept exclusive cuts at any live tick, including
between dot edges. The horizon exceeds 22 years. Domain reuse and a new
native video `SourceId` need family ADR approval. Neither requires new
scheduler or span semantics [A].

**Recognition and launch proposal** [T][A]. For scan and Open, reserve
`.ctvboy` as a family hint with `Name::Yields`. Atari 2600 already uses
`.tvboy` and `.tvb` as mapper suffixes. Set `Claims::database` too. That flag alone
would leave the family undeclared. Claim neither `.bin` nor `.rom`.
When the reported length and available bytes are both 4,096 (within
`identify::HEAD`), use the compiled inventory to supply a matching
`FamilyCandidates::declaration` even for a generic filename. Preserve
competing evidence under ADR-0064 §5.2 and report conflicting database
declarations. Length or a prefix alone never identifies the family.
Reuse that inventory in `top-cart::releases` for release status.

The host needs a new `[[tvboy]]` section in `top-content::facts`, which
currently accepts only N64 and PlayStation sections. Use the raw SHA-1
and a single `mcu` fact. Follow ADR-0077 in order, from explicit option
to user row, image evidence (none in this headerless format), compiled
inventory and reviewed row. With no evidence require explicit family
and MCU. Record the winning source for diagnostics. Pass the resolved
configuration and attachments to the machine once. Keep names and
aliases in the published games database.

**Identity proposal.** For ADR-0066 §§2.1, 2.3–2.4 use profile
`gakken.tvboy` and one `ContentId` medium, role `cartridge`, size 4,096,
scheme 1 (SHA-256 of all raw bytes). The settings key is the bare 64 hex
digits (K4). The VDG mask is firmware, outside this content identity.

**Savestate proposal.** Use four-byte instance paths as in [T]. The
family ADR will assign tags, paths and source number. Start at version
and behaviour epoch 1. Bind hardware profile, clock and ordering revision,
power-on policy and Exact profile. Bind two immutable attachments in order,
cartridge then VDG firmware, each by length and SHA-256. Bind the fitted
MCU in state and the movie boot record. Check both attachments and the
MCU before restore or replay. Exclude paths and evidence provenance from
identity. Catalogue SHA-1 is for recognition. Do not embed either ROM.

| Proposed path | Mutable state to restore |
|---|---|
| `[0,0,0,0]` board | Tick, next edges, pending AS address and transfer phase, video latch, bus levels, IRQ pulse expiry |
| `[1,0,0,0]` cartridge MCU | Registers and instruction continuation, pending interrupts and wait, mode, DDRs and pin latches, RAM control and RAM, timer incl. pending captures and flag-clear sequences, serial clock and shifters |
| `[2,0,0,0]` VDG | Raster position, row and fetch counters, sampled pins, pending byte and shift position, sync levels |
| `[3,0,0,0]` board memory | Single 2 KiB VRAM block, shared by both access paths |
| `[4,0,0,0]` sound | Level, gate, gain, decay deadline, elapsed ticks in the current sample and unfinished integral |
| `[5,0,0,0]` controls | Physical contact levels. Preserve pending timestamped changes at the owning session boundary |

Append reusable chip layouts to `schemas/shared.lock`, family layouts to
`schemas/tvboy.lock`. Add the new identity witnesses under
`crates/top-systems/tests/standalone_ids/tvboy.rs` with its module entry.
Follow ADR-0003 for validation, rollback and identity. Check wrong board,
wrong media, invalid phase and stale epoch before mutating live state.
Bump the relevant chunk version for a changed layout and the behaviour
epoch for a change in continuation [T][A].

## 5. Library and firmware

All six are Japanese Gakken releases from 1983. Each row describes **one
4,096-byte** program image. No released entry provides a second chip,
bank register or separate system program. Use a single fixed window.
Source for **each** size, serial, mask identification, CRC32 and SHA-1 is
MAME `801aa73f243cf457d6fb1b2c6e82e7b2387ebadd`, `hash/ctvboy.xml` [L],
`single-source`. Titles and completeness cross-checked against [GA].
Mask labels are evidence from the inventory, pending board photographs.

| Serial | Title | MCU marking | CRC32 | SHA-1 | [L] lines |
|---|---|---|---|---|---|
| 81771 | Excite Invader | SC93019P (U4) | `d04ce20c` | `3e52730064d08c05f32a632e4b70c96cbc99aa49` | 25–36 |
| 81772 | Mr. Bomb | SC93020P (U4) | `9901b9f6` | `95cab54338cb617990c5e87c18f7af881f66a6b0` | 51–62 |
| 81773 | Robotan Wars | SC93021P (U4) | `93324642` | `3e4e9860672995e8d72c28fc3834fafdf5d3e22b` | 64–75 |
| 81774 | Chitaikuu Daisakusen | SC93026P (U4) | `34375c16` | `9d2da9727b6e3fd5ed9d4680286fefa5f84ac555` | 12–23 |
| 81775 | Frogger | SC93024P (U4) | `17334cfa` | `928b593055f9ee07cccbdc34489284230ade0d32` | 38–49 |
| 81776 | Shigaisen 200X-nen | HD6801V0P A75 | `b5c33f5b` | `b7bde83f606060c8ef23f9db1ba426411a0f0dbc` | 77–88 |

[GA] renders 81774 as *Chi Taikuu Dai Sakusen*. Neither *Chita Man*
nor *City Bomb* occurs in either list. [GA] credits Jeremy Parish with
the collection and Sean Riddle with reading the chips. This is one
preservation lineage. The reported Inufuto homebrew board uses an
MC6803, 32 KiB ROM and 8 KiB RAM [B]. It needs separate research and
cannot be loaded by truncating it to a retail mask.

**No console boot BIOS** is evidenced [B][L]. The **VDG character mask**
is a different matter. [V] pp. 14, 20 documents 64 internal 5 × 7 glyphs
and a custom mask option. The pinned MAME device expects a 280-byte
character image, CRC32 `3b22d071`, SHA-1
`5e9d68e55e73cae3d28adaff34fe115e00029009` [D], `single-source`.
This is the size of 64 × 5 × 7 bits. Its identity on a TV Boy still
needs confirmation (Q4). For full text support propose a user-supplied
VDG mask in its own firmware slot, separately identified. Test with
original synthetic glyphs. Never include a character table from a
reference or use a game hash to skip the device.

## 6. Test programs and reference emulator

**Proposed row for [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)**, to
land with the similarity manifest review in REF0. The comparison is
provisional pending a check of provenance.

| Scope | Reference | Then compare with |
|---|---|---|
| Gakken Compact Vision TV Boy (`tvboy`) | [MAME](https://github.com/mamedev/mame/tree/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd) (`ctvboy`, [B][C][D][L]) | [yaTVBOY](https://github.com/medamap/CommonSourceCodeProject/tree/cbca8ae3dc05cedac257c33bf07d5c9f1d21ca4b/src/vm/tvboy) [Y], Motorola and Hitachi sheets, Gakken manual and board captures |

MAME models all six images, including Pause. Its U4-only machine cannot
verify Hitachi differences, its VRAM sharing cannot establish contention
and its gain model cannot measure a filter. yaTVBOY supplies useful
counterexamples. It maps RAM across `0000–0FFF` and video storage across
`1000–1FFF` at the memory-device boundary, gives the VDG only 2 KiB,
initializes the mode pins differently and specifies 60 frames/s [Y].
Follow [B] for board disagreements until better evidence. Keep the
official part-specific map and timing where the reference is incomplete.

No published TV Boy conformance program with a named-board result was
found in [GA][B][Y]. Propose these original 4 KiB tests, generated from
source, with synthetic VDG patterns. Pin the source commit, generator
inputs and output digests on first use. These are **planned**, not runs.

| Program | Observable result |
|---|---|
| Reset and ports | Internal vector fetch, stack in common RAM, mode bits and P4 enable, every switch alone and both rows together, HS samples and masked IRQ |
| Timer | Free run across wrap, interrupted compare update, alternate counter read, capture on a row change, serial pin takeover. Separate U4 and Hitachi expectations |
| Display | First and last pixel in each wired format, two CSS sets, INV per byte, SG block order, external-text probe, one write before, on and after a fetch |
| Sound and cuts | Fixed P16 pulse train with P15 release and retrigger, save between AS and E, between fetch and emission, inside IRQ and during decay |

For a headless comparison use a clean configuration at [B], machine
`ctvboy`, one raw synthetic cartridge via `-cart`, the device mask of §5
in the external ROM path, speed 100%, no overclock, cheats, autosave,
frame skipping or artwork. Select Artifacting **Off** for digital colour
comparisons (default Standard [D]). Record any separate Standard/Reverse
experiment. Fix the input schedule and end at a counted field edge.
Log build revision, options and attachment hashes. Compare PC, A, B, X,
SP, flags and elapsed E cycles from the first instruction, then port and
sync edges, VRAM and active-picture digests and audio transition times.
Stop at the first divergence. Report a device limitation separately
from a mismatch. Keep reference output outside the tree, as in the
[Channel F comparison](../channelf/oracle.md). No retail data in CI.

## 7. Open questions

Each row is `unknown` on TV Boy hardware. The cited lead and provisional
choice are separate from the proposed measurement. Q numbers are local.
REF0 will reserve a range under the [ledger rules](../../unknowns/README.md)
and file the unresolved questions individually. No shared numbers claimed here.

| ID | Impact | Question, evidence and working choice | How to settle it |
|---|---|---|---|
| Q1 | High | Which contacts, straps, MCU revisions and address latch are fitted? Use §1.4 and mode 6 [U][H][B][L] | Photograph both sides of each cartridge revision and main board, establish connector orientation and continuity, capture reset, P2, P4, AS and E |
| Q2 | Medium | What aliases, bus values, power-on RAM and latch levels exist? Follow the narrow map [B] over [Y], start with deterministic zero fill and low mode inputs | Sweep address bits with different preceding bus data, repeat cold starts and warm resets |
| Q3 | Medium | Does the Hitachi set overflow at zero or all ones, and clear compare on read or write? [H] pp. 877, 878 and Table 14 disagree. Start with all ones and write, per p. 878 | Time repeated status and data accesses on a V0P, with a matching U4 control |
| Q4 | Medium | GM2 strap, external glyph wiring, internal mask and actual mode changes per game [B][D][V][GA]. Start with GM2 low and the standard mask | Trace pins 27, 29–32, 34–35, 39 with RAM reads. Check a full glyph sweep by digest and record mode transitions per cartridge hash |
| Q5 | Low | Actual colours, burst, RF path and phase artefacts [V][B]. Keep native codes | Capture flat colours and alternating dot patterns with a burst reference before and after modulation |
| Q6 | High | Crystal source, E phase, 227.5 or 228 clocks, HS polarity and FS-to-IRQ1 pulse shape [V][B][D][Y]. Begin with §2.2 | Count CLK and E between HS edges for a field. Probe FS and IRQ1 simultaneously, including reset |
| Q7 | High | Who owns the 6116 during overlapping fetches and CPU transfers? Use no extra wait [B][V] | Sweep a store through display and blanking. Trace MS, chip select, write enable, data and E against video output |
| Q8 | Medium | Pause polarity, opposite directions, ghosting and held switches at reset [B][Y][G]. Use §3 | Probe P1 and P2 for each row, both rows, chords and reset with a switch held |
| Q9 | Medium | Sound destination, gain, attack, decay and filtering [B][Y]. Use §3's envelope | Follow P15 and P16 through the board, measure steps and tone bursts at the output, including a retrigger during decay |

## References

Page numbers refer to the printed page unless noted. Implementation line
numbers below apply only to the pinned trees.

- [U] Motorola, [MC6801U4 / MC6803U4, Advance Information](https://www.datasheetarchive.com/datasheet/f79c000f0431ffe1?term=mc6801u4),
  *Microprocessor Data*, pp. 3-131–173. [43-page scan](https://datasheet.datasheetarchive.com/originals/scans/Scans-107/DSASCANS15-58659.pdf).
- [S] Motorola, [Master Selection Guide, Single-Chip Microcontrollers](https://www.datasheetarchive.com/datasheet/MC6801U4/Motorola?term=mc6801u4&version=1),
  p. 2.6–10, Table 3. See the discrepancy in §1.3.
- [H] Hitachi, [HD6801V0, HD6801V5 MCU](https://www.datasheetarchive.com/datasheet/HD6801V0P/Hitachi-Semiconductor?term=hd6801v0&version=1),
  pp. 861–895, scan DSA-249726.
- [V] Motorola, [MC6847 / MC6847Y Video Display Generator](https://colorcomputerarchive.com/repo/Documents/Datasheets/MC6847%20MOS%20Video%20Display%20Generator%20%28Motorola%29.pdf),
  DS9823-R1, 1984, pp. 1, 5–14, 18–23.
- [G] Gakken, [Chi Taikuu Dai Sakusen instruction manual](https://www.gamingalexandria.com/highquality/gakkentvboy/Chi%20Taikuu%20Dai%20Sakusen/Chi%20Taikuu%20Dai%20Sakusen%20-%20Manual.pdf),
  cartridge 4, pp. 4–13 in the Gaming Alexandria scan.
- [GA] Gaming Alexandria, [Every Gakken Compact Vision TV Boy Game Preserved & Scanned!](https://www.gamingalexandria.com/wp/2024/01/every-gakken-compact-vision-tv-boy-game-preserved-scanned/),
  14 January 2024, updated 31 January. Introduction, emulation notes,
  and the picture under each game. In serial order the picture numbers
  are 0002, 0000, 0005, 0004, 0001, 0003.
- [B] MAME `801aa73f243cf457d6fb1b2c6e82e7b2387ebadd`,
  [src/mame/misc/ctvboy.cpp](https://github.com/mamedev/mame/blob/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd/src/mame/misc/ctvboy.cpp)
  `:5–19,101–113,121–164,167–190,198–202,210–224,232–273,283–284`.
- [C] MAME at [B], [src/devices/cpu/m6800/m6801.cpp:254–310](https://github.com/mamedev/mame/blob/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd/src/devices/cpu/m6800/m6801.cpp#L254-L310),
  inherited register map, U4 extensions and RAM.
- [D] MAME at [B], [src/devices/video/mc6847.cpp](https://github.com/mamedev/mame/blob/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd/src/devices/video/mc6847.cpp)
  `:37–69,110–113,133–162,231–236,311–338,671–678,742–750,770–806,814–818,889–910,1289–1300,1469–1492`
  and `src/devices/video/mc6847.h:428–444`. Timing, mask, mode defaults and artefact setting.
- [L] MAME at [B], [hash/ctvboy.xml:1–90](https://github.com/mamedev/mame/blob/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd/hash/ctvboy.xml#L1-L90),
  CC0-1.0 inventory. Individual ranges in §5.
- [X] MAME at [B], relative to [src/mame/](https://github.com/mamedev/mame/tree/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd/src/mame),
  `trs/coco12.cpp:609`, `trs/dragon.cpp:541–550,734–735`,
  `trs/mc10.cpp:506–546,629–631`, `acorn/atom.cpp:921–931,1148`,
  `vtech/vtech1.cpp:6–11,480,624–629`, `nec/pc6001.cpp:15–16`.
- [Y] tanam, yaTVBOY, Common Source Code Project
  `cbca8ae3dc05cedac257c33bf07d5c9f1d21ca4b`,
  [src/vm/tvboy/](https://github.com/medamap/CommonSourceCodeProject/tree/cbca8ae3dc05cedac257c33bf07d5c9f1d21ca4b/src/vm/tvboy),
  `tvboy.h:16–25`, `tvboy.cpp:35–59`, `memory.cpp:28–75,83–120`.
- [T] TopEmu at the revision in §4. [Layer rules](../../../CONTRIBUTING.md#registering-family-chip-library-and-os-crates)
  lines 51–84, 111–174. Under [crates/](../../../crates/),
  `top-cart/Cargo.toml:26–28`, `top-time/src/pcfx.rs:11–42`,
  `top-families/src/lib.rs:91–138,158–184`,
  `top-cart/src/identify.rs:31–34,429–440,869–949,3244–3280,3336–3370`,
  `top-cart/src/gb/mod.rs:723`, `top-cart/src/releases.rs:19–67`,
  `top-content/src/facts.rs:64–143`, `top-content/src/content_id.rs:22–70`,
  `top-content/src/firmware.rs:353–423,475,526,574,615`,
  `top-host-api/src/debug/family.rs:9–20,24–94`,
  `top-ui/src/debugger/console.rs:301–326`,
  `top-bus/src/av.rs:233–239,468–527,557–596`,
  `top-state/src/lib.rs:15–22,38–66`, `top-machine-channelf/src/lib.rs:6–40`,
  `top-machine-channelf/src/state.rs:33–95`, `top-machine-channelf/src/run.rs:13–49`,
  `top-systems/src/lib.rs:8–19`, `top-systems/tests/standalone_ids/main.rs:1–18`,
  `top-systems/tests/standalone_ids/coleco.rs:1–34`. See also
  [apps/top-app/src/bios.rs](../../../apps/top-app/src/bios.rs) lines 1155–1158.
- [A] TopEmu [architecture decisions](../../adr/README.md), especially
  ADR-0003 §6, ADR-0046 §2, ADR-0049 §§1–5, ADR-0063 §§1–2 and 6,
  ADR-0064 §§5–7, ADR-0065, ADR-0066 §§2.1–2.4 and 2.14,
  ADR-0076 §§1–3 and ADR-0077 decisions 1–3 and 6–7.
