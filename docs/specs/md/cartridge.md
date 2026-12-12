<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega Drive cartridge bus, save memory and mappers

- System / component: `md` / `top-cart`
- Status: draft (E2.9, S44)

## Behaviour

### Cartridge selection and bus cycles

An image supplies bytes. A board profile supplies address decode, wiring, mapper
state, and memory devices. The project requires all documented mapper profiles,
including flash cartridges, all open ROM formats and no emulator-imposed
image size ceiling. The capacity and unreachable banks of each hardware
profile still apply. Use explicit board metadata where available, then a
verified revision match, then unambiguous format/header declarations. A plain
image can use a linear board profile. Ambiguous saves and nonstandard banking
need profile selection or an unresolved diagnostic rather than speculative RAM.
This selection order is project policy. Companion
[board-profiles.md](board-profiles.md) documents the default loader policy per
header declaration, the > 4 MiB banking catalog (including Terraonion MegaSD
and Mega EverDrive PRO/X7), and the secondary known-exceptions table
([board-profiles.csv](board-profiles.csv)).
[U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md)
tracks the remaining open fallback and > 32 MiB questions.

| Connector signal | Behaviour | Evidence |
|---|---|---|
| B17 `/CE0`, also called `/C_CE` | Primary cartridge select. Normally selects `$000000–$3FFFFF`. In the swapped cartridge/expansion configuration selects the upper 4 MiB window instead. | B1, K2 |
| B26 `/ASEL` or `/LO_MEM` | Low-memory select spans `$000000–$7FFFFF` in the pinout. Custom boards can qualify addresses independently of `/CE0`. | B1 |
| B16 `/OE`, B18 `/AS`, B28 `/LWR`, B29 `/UWR` | Read enable and address strobe, plus independent low and high write strobes. Odd byte uses D7–D0 and `/LWR`. Even byte uses D15–D8 and `/UWR`. A word write asserts both. A1 is the lowest address pin. | B1 |
| B31 `/TIME` | Selects `$A13000–$A130FF` on reads and writes. The selected board decodes the register, byte lane and direction. Include read side effects. The 32X adapter also uses `$A130EC–$A130EF` for its ID. | B1, S3, P1 |
| B32 `/CART`, B27 `/VRES`, B20 `/DTACK` | Cartridge presence input to console, reset signal, and cartridge-access acknowledge input to console. Keep these as bus-level hooks for profiles that use them. | B1 |

Read results carry a driven-bit mask. A window miss or unconnected lane has
no cartridge driver unless another decoded device drives it. Delegate
composition with bus residue, transfer timing and master-specific visibility
to the bus spec, prior discussion
(`docs/specs/md/bus.md`). Feed 68000, banked Z80 and VDP DMA transactions
through the bus with their own strobes and ownership. A mapper latch takes
effect at the target write's effect edge for subsequent accesses. Exact
assertion and sampling edges remain [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md).
Use an address mask only for physically unwired lines or a documented alias.
A missing byte, absent ROM chip and an intentional driven constant are
distinct decode outcomes. Puggsy identifies a fake save device via write/read
probing and Fido Dido is reported to fail with forced zero on a cartridge miss
(B2). Both are reasons to test undriven cycles using the [bus specification](bus.md).

### ROM header

Offsets are inclusive byte offsets within the normalized payload. Numbers are
big-endian. Header names are fixed-width fields conventionally padded with
spaces. S1 documents the following layout.

| Offsets | Field | Consumer |
|---|---|---|
| `$000–$0FF` | 68000 vector table. Initial SSP at `$000`, initial PC at `$004`, both longs. | CPU reset and exception cycles. This precedes the metadata header. |
| `$100–$10F` | System name, e.g. `SEGA MEGA DRIVE` or `SEGA GENESIS` | TMSS boot software on equipped boards accepts either `"SEGA"` at `$100–$103` or `" SEGA"` (leading ASCII space `$20`) at `$100–$104`; see [tmss-boot-rom.md §2 Step 4](tmss-boot-rom.md#step-4-cartridge-sega-header-check-and-failure-path). Flash-cart firmware can use a longer mapper marker such as `SEGA SSF`. |
| `$110–$11F` | Copyright/licensee and date | Tools and software. |
| `$120–$14F`, `$150–$17F` | Domestic and export names | Tools and menus. |
| `$180–$18D` | Type, product identifier and revision. Conventional layout has type at `$180–$181`, separator at `$182`, product at `$183–$18A`, separator at `$18B`, revision at `$18C–$18D`. | Tools, software and profile identification. |
| `$18E–$18F` | Checksum, sum of big-endian words from `$200` over the ROM modulo 65536 | Manufacturing validation, game code or loader. Preserve mismatching stored values. |
| `$190–$19F` | I/O codes such as `J` for a standard pad | Software and loader peripheral hints. |
| `$1A0–$1A7` | ROM start/end, two longs | Declared CPU range. Mapper aperture and physical image length may differ. |
| `$1A8–$1AF` | Work RAM start/end, two longs. Sega convention `$FF0000–$FFFFFF`. | Metadata. |
| `$1B0–$1BB` | External memory declaration | Loader hint. Actual decode is a board property. |
| `$1BC–$1C7` | Modem data | Software convention. |
| `$1C8–$1EF` | Reserved in Sega's base header. SVP and later software use parts of it. | Board or software specific. |
| `$1F0–$1FF` | Territory (e.g. `JUE`, with later hexadecimal bitfield conventions: 1 Japan NTSC, 2 domestic PAL, 4 export NTSC, 8 export PAL) | Software and loader. Console territory comes from its configured hardware. |

A passive cartridge has no metadata parser. Initial vectors and TMSS reads
are memory transactions. The board does not change its lane wiring, territory,
bank count or RAM when those header bytes are changed (S1, B1, B3, K1).
The special SVP signature and startup are covered in E2.10.

External memory layout (S1, G1, J2):

| Offset | Meaning |
|---|---|
| `$1B0–$1B1` | ASCII `RA` for external RAM convention. `FL` is a later SGDK flash convention recognized by Genesis Plus GX. |
| `$1B2` | Conventional fixed bits 7 and 5 set, bits 2–0 clear. Bit 6 indicates retained data. Bits 4–3 encode both lanes (00), other/serial (01), even/high (10), odd/low (11). Retained examples are `E0`, `E8`, `F0`, `F8` respectively. Clear bit 6 for volatile profiles. |
| `$1B3` | Bits 7–5 are device type, 001 SRAM (`$20`), 010 EEPROM (`$40`). Bits 4–0 reserved. |
| `$1B4–$1B7`, `$1B8–$1BB` | Inclusive start/end addresses as two longs. An EEPROM declaration can put the same control-port address in both fields. It does not encode serial pin assignments, part number, or capacity. |

Loader corrections for false headers (reconciled from the closed
prior discussion
draft, R131; every item re-verified against its cited source). The board
never reads these fields, so each rule below is loader policy, not a
hardware claim: (1) a fitted save device with no `RA` declaration is
recovered only from a verified board profile, never by guessing; (2) where
a profile identifies a serial EEPROM, that identification wins over an
SRAM declaration — the reference database annotates shipped titles with
an invalid SRAM header and with an SRAM hack on an EEPROM board (G1, I1);
(3) a start of `$FF0000` declares console RAM by mistake and selects no
device, a start at or above `$800000` falls back to 64 KiB at `$200000`,
and an end before the start or a span of 64 KiB or more clamps the span
to 64 KiB (G1); (4) the declared ROM end never truncates the image — the
file length wins (F1, J1); (5) territory comes from the console, as
stated above, never from `$1F0`; (6) a stored checksum mismatch is
preserved, as stated above, and keys nothing by itself; (7) an
extended-SSF system string on a title the reference loader knows expects
the standard mapper falls back to the standard mapper with SRAM — the
reference names patched and homebrew titles that indicate the extended
mapper incorrectly (G2). Confidence: `single-source` per rule (G1, I1).

### File normalization

These are loader formats. CPU reads see only the resulting image and board
profile. For each transformation keep the backing byte length, and do not
force checksum correction, pad to satisfy mapper registers, or change the
header. A container may be larger than any one profile can address.

| Representation | Recognition and conversion | Evidence |
|---|---|---|
| Raw big-endian `.bin`, `.md`, `.gen`, `.rom` | Byte offset equals canonical payload offset. `SEGA` at `$100` is positive evidence. Suffix is a hint. Keep headerless raw if no stronger signature applies. | F1, F2, K5 |
| Word-swapped raw | `ESAG` at `$100` is evidence. Swap adjacent bytes in each complete pair. A trailing byte stays in place and the absent partner remains absent. | F1, F2 (trailing-byte rule is project policy) |
| Linear with 512-byte copier prefix | If raw header evidence is absent, `SEGA`/`ESAG` at `$300` and length congruent to `$200` modulo `$400` identify the common case. Remove exactly 512 bytes, then apply the detected byte order. | F1 |
| Super Magic Drive `.smd` | A 512-byte header followed by whole `$4000`-byte blocks. Header byte 0 is payload block count for the part, byte 1 is `03`, byte 2 is `40` if more parts follow and `00` for single/last. Bytes 8–10 are `AA BB 06`; `AA BB 07` identifies save data. For each block the first `$2000` payload bytes populate odd offsets and the second `$2000` populate even offsets. Each half is consumed in order. | F1, F2, F3 |
| Headerless or nonstandard SMD | If raw signatures are absent, look for `EA` and `SG` in the first block at payload offsets `$0080` and `$2080` respectively, with a whole block payload. With a prefix the file offsets are `$0280` and `$2280`. An explicit format override resolves ambiguous images and variants missing the marker. | F1, F2 |
| Split SMD | Decode the parts independently in declared order and concatenate their payloads. Require a complete part chain, with whole blocks per part. Header count is a validation hint where the historical format can express the length. | F3 (chain validation is project policy) |
| Legacy `.mdx` | Genesis Plus GX's MDX cartridge convention discards the first four and final one bytes, then XORs each payload byte with `$40`. Require explicit selection or suffix plus validation. Optical data uses separate media handling. | F2 |

Treat malformed identified containers as format errors and leave ambiguous raw
payloads available through an override. ZIP or other open archive wrappers
carry named payloads and have independent validation, ordering and member
selection. A wrapper does not select a board. Combined or split-chip files
can specify segment order, lane and decode in metadata. An unrecognized
open format is a loader gap, tracked in [U-0166](../../unknowns/U-0166-md-smd-lane-order-copier-variants.md). The detector/ambiguity policy is a
project choice. Two detector details from the reference 130 draft verify against
the cited loader and are adopted: the 512-byte prefix is stripped only
when a probe then succeeds (`SEGA`/`ESAG` at the shifted `$100`, or the
interleaved `EA`/`SG` pair at the shifted offsets), never on length
alone; and an image shorter than 1 KiB is mirror-padded to 1 KiB before
probing, by mirroring rather than zero-fill (F1). How a
non-power-of-two image reads above twice its size is D12 /
[U-0261](../../unknowns/U-0261-md-nonpow2-image-tail.md).

### Linear cartridges and Sega standard mapper

A linear board maps the CPU aperture through wired address bits. ROM ignores
writes. A smaller chip mirrors only where the board selects it and leaves
higher address bits unwired. A chip wired with all address bits can instead
leave holes. For split ROMs, decode each chip select before computing the
chip offset (B1, F1, B2, U-0018). Keep ROM and save decoding independently
describable.

Sega Technical Bulletin #20 describes 64 possible banks of 512 KiB, i.e.
32 MiB of ROM addressing, with eight CPU windows. The documented register
field is six bits, D5–D0. The cartridge starts in the first 4 MiB of ROM with
write protection clear (S2). This defines the standard board profile. The
exact high-bit decode of individual retail boards remains [U-0160](../../unknowns/U-0160-md-retail-315-5779-latch.md).

| CPU window | Odd register byte | Reset bank | Effect |
|---|---|---:|---|
| `$000000–$07FFFF` | `$A130F1` | 0 | Fixed bank 0. Register controls RAM and protect. |
| `$080000–$0FFFFF` | `$A130F3` | 1 | Bank selector |
| `$100000–$17FFFF` | `$A130F5` | 2 | Bank selector |
| `$180000–$1FFFFF` | `$A130F7` | 3 | Bank selector |
| `$200000–$27FFFF` | `$A130F9` | 4 | Bank selector |
| `$280000–$2FFFFF` | `$A130FB` | 5 | Bank selector |
| `$300000–$37FFFF` | `$A130FD` | 6 | Bank selector |
| `$380000–$3FFFFF` | `$A130FF` | 7 | Bank selector |

Use selected bank times `$80000` plus the low 19 address bits. The documented
odd-byte control accepts the low byte of an aligned word write in PicoDrive
and Sega's RAM-board example. An even byte alone selects no standard latch.
Sega documents programming, while register readback has no established
retail value. Model reads with no register driver for the write-only profile
and confirm with [U-0160](../../unknowns/U-0160-md-retail-315-5779-latch.md) (S1, S2, P1). If a bank latch selects beyond populated
ROM, the profile's wired lines and chip selects govern alias or absence.
PicoDrive's rejection of such writes and Genesis Plus GX's image-size mask
are divergent emulator conventions (P1, G2, J1).

### Parallel save memory

S2 is authoritative for the standard control. At `$A130F1` D0 selects the
profile's RAM decode in the upper area starting at `$200000`. With D0 clear
the underlying ROM/absent decode is visible. D1 set inhibits writes while
reads remain enabled. Thus `00`/ `02` select ROM, `01` selects writable RAM
and `03` selects read-only RAM. A write to the bank register while RAM is
visible changes the ROM latch and can be observed after the overlay is
disabled. Sega's development board explicitly uses word writes `0001` and
`0003` at `$A130F0` (S1, S2, G2). Save devices that bypass this latch need
their own profile, including always-selected devices and odd ranges outside
the standard window (G1, J2, U-0018). Whether D1 reaches the device
write-enable pin at all is a per-board wiring property: the reference
loader honours D1 on every standard board, while one accuracy-focused
core leaves its linear-board RAM always writable and records that many
boards do not appear to connect D1 to write-enable, so software that
never sets D1 still saves (G2, A1). A board profile therefore carries
that wiring as data. The standard profile above stands as documented;
an unknown board follows it. See D9 and
[U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md), which
already asks for the per-board polarity.

| Wiring | Byte number in unmirrored range | Word transfer | Example span |
|---|---|---|---|
| Odd only, D7–D0 | `(A - first odd byte) / 2` | Low 8 bits drive or store. Other lane resolved by per-board decode. | `$200001–$203FFF` gives 8 KiB. `$200001–$20FFFF` gives 32 KiB. |
| Even only, D15–D8 | `(A - first even byte) / 2` | High 8 bits drive or store. Other lane resolved by per-board decode. | `$200000–$203FFE` gives 8 KiB. |
| Both lanes | `A - first byte` | High byte at even offset, low byte at next offset. Byte writes preserve the other lane. | `$200000–$20FFFF` gives 64 KiB. |

Physical chip address pins determine repetition within the board's selected
aperture. Separate that aperture from the nominal header span. The Sega
bulletin example allows up to 256 Kbit of backup in a 64 KiB address window.
Genesis Plus GX restricts its ordinary overlay to 64 KiB and reports broader
mirroring through the upper 2 MiB. jgenesis restricts the overlay to a
header-derived range and implements only the enable bit. There is no generic
physical size inference from either shortcut. Reject structurally invalid
ranges as board metadata and allow a verified profile to correct bad headers
(S1, S2, G1, G2, J2, U-0018).

For FRAM use the same lane, capacity, write gate and backing byte model given
the same parallel pin wiring. Retention requires no battery. Sonic 3 has a
documented FM1208S board variant (`171-6658A`) with ROM in the lower 2 MiB and
FRAM above it; note a capacity discrepancy between R1 (which reported 2 KiB ×
8-bit) and the RetroShock `171-6658A` physical PCB inspection (R2) / Ramtron
FM1208S datasheet (R3) (512 × 8-bit, 4 Kbit; see
[board-profiles.md](board-profiles.md) §5.3 and
[U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md)). Preserve
profile-specific chip enable timing.
For example, the FM1808 replacement family requires a falling `/CE` edge
for each cycle. The FM1808-70 data sheet specifies 70 ns access and 130 ns
minimum cycle time, part-specific figures (R1). Never initialize retained
bytes on a console reset. An unseeded SRAM power-up pattern and physical
alias extent are board-specific unknowns. Use an explicit deterministic
initial image and keep it separate from a claimed power-up pattern
([U-0010](../../unknowns/U-0010-md-power-on-undefined-state.md), G1, J2).

### Serial I²C save devices

A profile chooses both the chip and the PCB decode. Addresses below are CPU
byte addresses and D numbers are word bus bits except where a byte's bit 0
is explicitly specified. Route unrelated data bits through the board/bus
model. Cart databases give the following game-family associations (I1, I2);
see [board-profiles.md](board-profiles.md) §2.1 & §5 and
[board-profiles.csv](board-profiles.csv) for loader defaults on `RA E8 40`
headers and per-title exceptions/disagreements.

| PCB family and examples | Part | Host write and mirroring | Device read |
|---|---|---|---|
| Sega/Capcom 171-5878, -6111, -6304, -6584. Wonder Boy in Monster World, Wily Wars/Rockman Mega World, Evander Holyfield, Greatest Heavyweights, Sports Talk Baseball, Dodge Danpei, Ninja Burai Densetsu, Game Toshokan | X24C01 | D1 SCL, D0 SDA, odd byte `$200001` or low lane of word. GPGX decodes `$200000–$3FFFFF`. | D0 in same decode. |
| EA P10003/P10004. Rings of Power, NHLPA Hockey 93, Madden 93 incl. Championship Edition, Bill Walsh College Football | X24C01 | D6 SCL, D7 SDA. GPGX decodes `$200000–$3FFFFF`, low lane for byte accesses. | D7 in same decode. jgenesis uses the normalized byte address `$200000` for both directions where GPGX reports low lane. See D4. |
| Acclaim 16-Mbit P/N 670120. Original NBA Jam | X24C02 | GPGX uses D1 SCL, D0 SDA and ignores individual byte strobes in `$200000–$3FFFFF`. Typical software uses a word access at `$200000`. | D1 in same region. Byte-lane aliasing requires a PCB test. |
| Acclaim 32-Mbit P/N 670125/670127, LZ95A53 PAL. NFL Quarterback Club, NBA Jam TE, NFL QBC '96, Frank Thomas, College Slam | 24C02, 24C04, 24C16, 24C65 respectively (last two titles use 24C65); NBA Jam TE part disputed | Within `$200000–$2FFFFF`, even byte's bit 0 drives SCL (physical D8), odd byte's bit 0 drives SDA (D0). A word write changes read mux via D0, 1 ROM and 0 EEPROM. Both byte writes still control lines when ROM is selected. | D0 when EEPROM selected. ROM visible at reset in GPGX. |
| Codemasters SRJCV2-1/-2 and Cricket boards. Brian Lara Cricket, Micro Machines Military, Turbo Tournament 96, Micro Machines 2 Turbo Tournament, Brian Lara Cricket 96/Shane Warne Cricket | Respectively 24C08, 24C08, 24C16, disputed 24C16/24C08, 24C65 | Writes decode `$300000–$37FFFF`; D1 SCL and D0 SDA (GPGX models byte write payload as low bits irrespective of strobe). Typical word access `$300000`. | D7 in `$380000–$3FFFFF`; with J-Cart, share the word with pads. Cricket boards can have EEPROM alone. |

The generic byte wrappers in GPGX use the bus value for even byte reads
and ignore even byte writes for Sega and EA. Its word read returns only
the SDA bit with the other bits clear. jgenesis word writes to an EEPROM
pass only the low 8 bits and call the even-address byte path, so a word
write does not update a line that lives only on the odd byte and does not
implement the Acclaim D0 ROM/EEPROM mux. Treat both as reference models
pending pin measurements (I1, I2, D4). Without board-specific evidence, type
`RA E8 40` does not distinguish chip families or establish any of this wiring.

| Device profile | Bytes | First byte after START | Address bytes after write control | Write grouping | Timing evidence |
|---|---:|---|---|---|---|
| Xicor X24C01 | 128 | Seven array address bits then R/W, no `1010` prefix | 0 | 4-byte page | Xicor gives 5 ms typical write cycle (I3). |
| Xicor X24C02 | 256 | `1010`, three select bits, R/W | 1 | 4-byte page | Xicor part section and GPGX model (I1, I3). |
| AT24C01C / AT24C02C | 128 / 256 | `1010`, three select bits, R/W | 1 (7 / 8 significant bits) | 8-byte page | 5 ms max (I4). |
| AT24C04C / AT24C08C / AT24C16C | 512 / 1024 / 2048 | `1010`, then device pins/high address bits, then R/W. Low 1 / 2 / 3 bits of the three-bit field carry A8 / A9–A8 / A10–A8. | 1 | 16-byte page | 5 ms max (I4). |
| Microchip 24C65 | 8192 | `1010`, three select bits, R/W | 2, high byte first, 13 significant bits | 64-byte circular input cache, eight 8-byte pages | 2 ms typical per programmed byte or page, with up to eight page programs per cache flush (I5). |

For ordinary page devices, transmission is MSB first. SDA is open drain
and idle with SDA and SCL high. SDA falling/rising while SCL stays high
means START/STOP. Capture input on SCL rising edges, update device output
while SCL is low. On the ninth clock the receiver owns SDA and pulls it low
for ACK. Match the device bits against the board strapping. The write
address sets the pointer. A repeated START after addressing can begin random
read without programming. A read control can also use the existing
pointer, with block bits applied as required by the chip. On reads the
device serializes a byte, releases SDA for host ACK/NACK, advances the
pointer across the array with capacity wrap, and stops sending on NACK.
During ordinary page writes the address wraps within the addressed page and
later data replaces staged bytes at wrapped positions. STOP starts the
self-timed write, devices with an active write return NACK on address polls
until ready, and persistent data reflects completed programming. The 24C65
cache starts at byte offset A2–A0, wraps cache slots at 64 bytes, and flushes
cache pages starting at the addressed array page, with rollover bytes
overwriting the original cache page. Refer to I3–I5 for documented device
protocol and D5 for simplifications in emulator sources.

I4's AT24C01C–08C fast-mode example specifies a 1.2 µs minimum SCL low,
0.6 µs minimum high, 100 ns minimum input setup, 0 ns input hold,
600 ns START hold and STOP setup, and 100–900 ns clock-low to output valid.
These are part/condition bounds. Set timing by part and schedule write
completion in emulated time. Store host line levels, device SDA drive, byte
and ACK phase, address pointer, pending page/cache contents and completion
deadline in deterministic state. A system reset does not remove power from a
battery or EEPROM. Board-specific reset of host lines, incomplete transactions
and measured write-cycle latency are [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md). Cold serial initialization uses
released line drives, idle state and no in-flight write. Initial pointer zero
is an emulator convention where reset evidence is absent (I1, I3–I5).

### NOR flash-save and other serial save boards

Reconciled from the reference 130 draft (R131) and re-verified against the cited
reference. Homebrew and late boards put writable NOR flash in the ROM
window instead of a masked ROM, so a write to ROM space on those boards
is a flash command, never a discarded ROM write. The reference models
two CFI NOR parts and three board layouts (X1): a 4 MiB Flashkit-class
board on the first part; a flash-save layout on the second part where
the save lives in the last 64 KiB bank of the same device, with the
upper half of an 8 MiB device unreachable; and the same flash-save
layout combined with a flat 64 Mbit extension into the upper window.
The `FL` declaration at `$1B0` (above) selects the second part with the
header start/end as the save span (G1). Command behaviour is the
JEDEC/CFI two-step unlock followed by program, sector erase,
autoselect or CFI query; programming only clears bits, an erased cell
reads as all-ones, and the reference completes program and erase
instantly. Part numbers, command addresses and sector geometry are
per-device data. Confidence: `single-source` for the board layouts and
the instant-completion simplification (X1); the unlock sequence and
program-only-clears behaviour are properties of the named NOR parts.

Two further serial boards from the same draft verify and leave the
research queue. A product code in the `T-5740` family selects an SPI
EEPROM board: writes go through the `/TIME` write path and the device
answers on the `/TIME` read path; the reference device is a 25-series
512 Kbit-class SPI EEPROM (X1). A MegaWiFi homebrew board pairs the NOR
model above with a network register window at `$A130C0–$A130CF`; only
that window is cartridge behaviour here — the network protocol belongs
to the peripheral spec (B4). Confidence: `single-source` each.

Microwire 93Cxx does not verify as a Mega Drive save device. The
reference does contain a complete 93C46-class Microwire machine —
data on D0, clock on D1, chip-select on D2, 64 words of 16 bits,
write-enable gating erase and write — but in that source only
Master System / Game Gear boards select it, and the Mega Drive titles
the reference 130 draft named for it use the I²C J-Cart wiring in the same
source's database (X2, I1). No MD wiring is therefore specified. Whether
any MD board fits a Microwire part is
[U-0260](../../unknowns/U-0260-md-microwire-93cxx-on-md.md); see D10.

### Extended SSF and flash cartridge interfaces

#### Mega EverDrive X-series and PRO

Both published Krikzz profiles use eight switchable 512 KiB windows, with
word register `$A130F0 + 2 × window` and banks 0–31 in D4–D0. They use
`SEGA SSF` at `$100` as a firmware selection marker. Window 0 is switchable.
Registers have no documented readback. Lower 19 CPU address bits pass through
to the selected bank. Use WRAM for tests that remap the vector/code window.
The X-series overview mentions optional 32 MiB memory, but its published
selectors expose only 16 MiB. An extra selection mechanism is unknown (K1,
K2, [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md)).

| CTRL0 bit | X-series extended SSF (K1) | PRO/CORE public reference (K2) |
|---|---|---|
| 15 | Qualifies the current CTRL0 write. Clear rejects the write. | Same. |
| 14 | 32X mode. Set for 32X software. Exact bus gating undocumented in K1. | HDL captures the bit but its SSF module has no visible consumer. |
| 13 | 1 permits ROM-memory writes (RAM use), 0 protects. | 1 permits writes to both mapped PSRAM and backup RAM with the original byte strobes, 0 protects. |
| 12 | LED on when set. | Red LED on when set. |
| 11 | Unassigned in X-series document. | Drives `#CART`, swapping cartridge and Mega CD windows when set. |
| 10–5 | Unassigned. | Unassigned. |
| 4–0 | Window 0 selector. | Window 0 selector. |

For CTRL1–7 only D4–D0 have meaning and D15 is unnecessary. PRO's public
documentation specifies word-only writes. The reference HDL qualifies a
CTRL0 update on the low write strobe and on D15. A word write at `$A130F0`
with D15 clear is ignored. A word write with D15 set stores D4–D0 as
window 0's bank and D14–D11 as the control field. That HDL also drops
address bit 0 when it indexes the bank. An odd-byte write at `$A130F1`
therefore updates window 0's bank from D4–D0, does not require D15, and
does not write the control field. Whether shipping boards match that alias
is [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md).
PRO mapper reset sets identity
banks and clears control. The X-series document excludes banks 30 and 31
from ordinary use because the OS also uses them, and reserves the upper
256 KiB of bank 31 (`$40000–$7FFFF` within the window) for battery backup.
PRO reference logic maps all of bank 31 to backup RAM. A window selecting
31 at `$200000` therefore exposes X-series backup beginning at `$240000`,
and PRO backup beginning at `$200000`. The original Mega EverDrive's
Extended SSF v2 document (OS v10 onward) uses the same register layout but
describes saves as the first 32 KiB of bank 28 copied to SD. Keep that
profile separate from the later bank-31 layouts (K1). Confirm installed capacity, mirroring
and exact reset behavior by model and firmware (K1, K2, K3, [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md)).

X-series firmware register map (K1; availability on specific X5 and X7
firmware is subject to [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md)):

| Word address | Direction | Behaviour |
|---|---|---|
| `$A130D0/D2` | R/W | High/low 16 bits of unsigned math argument and result. |
| `$A130D4/D6`, `$A130D8/DA` | W | High/low multiplier, high/low divisor. Write argument first, then operand and read result from argument pair. Multiplication/division timing and divide by zero unspecified. Math registers were removed from later OS builds. |
| `$A130E0` | R/W | SD SPI data, low 8 bits or both bytes in 16-bit mode. |
| `$A130E2` | R/W | USB FIFO data on D7–D0. X7 transport observed. Model-specific availability is [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md). |
| `$A130E4` | R | D14 SDHC (0 SD), D2 USB readable, D1 USB writable, D0 SPI ready. Other bits not defined by K1. |
| `$A130E6` | W | D0 directly drives SD chip select, D1 selects 16-bit SPI, D2 enables automatic read in 16-bit mode. |

PRO public reference decodes `$A130D0–$A130DF` through `/TIME` outside
system reset. Its base EDIO interface is independent of the SSF banking
range. The CPU-side map below follows the reference sample and FPGA
(K4). Use emulated time for timer and asynchronous device progress. Sampled
status and protocol payloads depend on firmware ([U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md)).

| Word slot | Direction / CPU access | Guest effect |
|---|---|---|
| `$A130D0` | R/W, odd byte `$A130D1` selects the same register | Data port to separate MCU→CPU and CPU→MCU byte FIFOs, 2048 slots with 11-bit pointers. The reference drops address bit 0, so `$A130D0` and `$A130D1` are one register. Writes use the low data byte (D7–D0) and the low write strobe. An even-byte-only write does not assert that strobe. Read consumes inbound data when available. |
| `$A130D2` | R | D15 set means the CPU receive FIFO is empty. D14 set means the MCU receive FIFO is empty. Firmware waits while D15 is set. D10–D0 are CPU receive length. D13–D11 zero. |
| `$A130D4` | R, low-strobe W | Status signature `$55A` in D15–D4. D3 toggles per read. D2 and D1 are the FPGA and MCU busy latches. A write sets only those two latches from D2–D1. Firmware sets a latch and waits until that bit reads clear. D0 is not a written latch: it reads 0 while game mode is on and 1 otherwise. |
| `$A130D6` | R | 16-bit millisecond counter. Reference divides a 50 MHz clock by 50,000 and wraps after 65,536 ms. |
| `$A130D8` | R/W, odd byte `$A130D9` selects the same register | Move the low data byte at the indirect byte address. The reference drops address bit 0, so `$A130D8` and `$A130D9` are one register, and the write uses the low strobe. Increment bits 30–0 after each access. Bit 31 permits an indirect write. |
| `$A130DA` | W, odd byte `$A130DB` selects the same register | Shift four address bytes in, least significant first, from the low data byte on the low strobe. `$A130DA` and `$A130DB` are one register. Memory address spaces include ROM from `$00000000`, SRAM at `$01000000` and backup RAM at `$01080000`. |
| `$A130DC` | W | In-game menu/save-state control strobe. |
| `$A130DE` | R/W | 16-bit general mailbox; CPU strobes determine written lanes. |

The EDIO reference identifies PRO as `$18` and CORE as `$25` in its device-ID
protocol. Firmware transports disk, USB and RTC requests over these FIFOs.
An emulated cartridge needs deterministic backing media and scripted or
recorded external input for these protocols. The public HDL is a reference
build; shipping OS builds and alternate FPGA configurations can differ (K4,
K5). PRO's published mapper IDs are OS 0, SMD 1, 32X 2, 10M 3, CDB 4,
SSF 5, SMS 6, SVP 7, MCD 8, PIE 9, PIE+CD 10, SMD+CD 11, NES 12 and GKO 13.
An ID establishes mode selection in that interface, with its runtime decode
requiring the corresponding board evidence (K4).

#### PRO Mega CD modes and other flash carts

The PRO can boot its built-in Mega CD from a supplied CD BIOS and disc. For
Mode 1/SMD+CD, a cartridge game runs with a CD peer. A same-basename ROM/CUE
in one directory is the firmware pairing convention. The flash cart also
supports BIOS substitution for an external Mega CD and an expansion RAM
cartridge. The built-in core conflicts with 32X and an attached physical CD
gate array according to the manual. Keep Mode 1 gate-array and disc command
behaviour with the Mega CD subsystem. A firmware CD-boot mode is separate
from an SSF D11 aperture swap (K5).

The public built-in CD reference selects `$A12000–$A12FFF` for external
register decode when enabled and `/AS` asserted. Within the selected 4 MiB
memory aperture (base zero for CD boot, `$400000` in slave/Mode 1), the
lower 2 MiB routes to BIOS or Program RAM by A17 (0 BIOS, 1 Program RAM),
with A20–A18 omitted by the select. The upper 2 MiB is Word RAM decode.
Individual memory/GA behavior follows the CD core. This states the reference
selects, pending validation of what shipping firmware configures (K6).

The public PRO `MAP_MCD` external RAM-cart mapper selects the upper aperture.
When enabled it returns `$0404` for 128 KiB or `$0505` for 256 KiB in
`$400000–$4FFFFF`, maps byte RAM on D7–D0 in `$600000–$6FFFFF`, with high
byte zero in word reads, and uses the low strobe and D0 in
`$700000–$7FFFFF` to enable writes. At mapper reset writes are disabled.
A1 upward address the byte array, wrapping at the configured capacity. This
is the PRO reference implementation and identifies no physical Sega RAM
cart capacity. The public HDL also explicitly acknowledges `$C00022` for
this mapper (K6).

Terraonion MegaSD is an independent FPGA cartridge and CD device.
Terraonion's official `MEGA SD DEV MANUAL REV.2` (K10) defines the two
explicit header modes below: `SEGA SSF2` (at most 8 MiB) selects the enhanced
SSF2 mapper and `SEGA MEGASD` (at most 4 MiB) selects the ROM-write + Mega-CD
Mode 1 board; neither string selects the Sega standard mapper (D11; G2, K7,
K10). Full header-detection, address-map, > 4 MiB default, and save analysis
(including comparison against Mega EverDrive PRO/X7) lives in
[board-profiles.md](board-profiles.md) §3.2–§3.3. The table below reconciles
the official manual (K10) against the GPGX MegaSD driver model (K7).

| Profile | Modelled decode (K7) and official DEV manual reconciliation (K10) |
|---|---|
| Enhanced SSF2 | Official manual (K10, `official`): `$A130F0` holds `P` (bit 7, protect unlock) and `W` (bit 5, ROM/SRAM/PCM write enable); `$A130F1` (`D3–D0`, 4-bit, max `$0F`, 8 MiB) remaps window 0 while `P=1`, and K10 explicitly permits setting `$A130F0` and `$A130F1` together in a single 16-bit write to `$A130F0`. Odd registers `$A130F3–FD` select windows 1–6 using `D3–D0`. `$A130FF` (`S---RRRR`) selects window 7: `S=0` maps 512 KiB ROM bank `0–15`; `$80` maps 16 KiB odd-byte NV-SRAM; `$81` maps the Mega-CD PCM chip (`$380001–$381FFF` odd-byte registers, `$382001–$383FFF` odd-byte wave memory); writes to `$80`/`$81` require `W=1`. Divergence in GPGX model (K7, `single-source`): keeps window 0's bank in a field that `$A130F0` never stores (forcing bank 0 on `$A130F0` writes) and applies the bit 7 / bit 5 masks to the low byte on a word write rather than the upper byte; reset disables unlock/writes and returns window 7 to bank 7. |
| ROM write mapper | At `$A130FF`, `$57` (`'W'`) enables writes in the 4 MiB cartridge aperture (no banking mapper; Mega-CD hardware at `$400000`, backup uses 8 KiB CD BRAM). Other values restore ordinary write protection (K7, K10). |

The MegaSD MD+ overlay uses the same key (`$CD54` word write to `$03F7FA`) and
port addresses as the PRO reference below. Official `MegaSD_DEV_Manual.pdf`
Rev. 2 (K10) specifies `$03F7F6 = $4241` (`"BA"`) and `$03F7F8 = $5445`
(`"TE"`), which spell `"BATE"` despite a prose typo in K10 saying *"RATE"*,
matching the `"BATE"` ID observed in K7 vs `"RATE"` on Mega EverDrive PRO.
K10 documents commands `$10–$21`, including Firmware 1.04 file/DMA commands
`$1C–$21` (with `$1D` transferring into physical ROM space `$000000–$7FFFFF`
while 68000 runs from RAM with interrupts disabled); GPGX (K7) implements
`$10–$1B`, reads the overlay key back from `$03F7FA`, returns a constant idle
command value, and leaves `$1C–$21` unsupported. Retail command latencies,
undocumented MegaSD firmware > 8 MiB banking, and full flash-cart coverage
remain [U-0167](../../unknowns/U-0167-md-flash-cart-command-matrix.md) and
[U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md) (K7, K9, K10).

With the PRO MD+ feature selected, the reference overlays part of the
cartridge aperture. A word write of `$CD54` to `$03F7FA` enables it; other
word values disable it. With the overlay on, `$03F7F6/F8` read
`$5241/$5445`, `$03F7FC` reads the response, and `$03F7FE` starts a command
on a word write or returns `$FFFF` busy and `$0000` idle on a read.
`$03F800–$03FFFF` is the data buffer. A write while a command runs occupies
a single pending slot, replacing an earlier pending write. MCU acknowledge
advances the slot. Reset disables the overlay and clears busy/pending.
This is the reference transport. Command latencies and firmware-wide
coverage remain [U-0167](../../unknowns/U-0167-md-flash-cart-command-matrix.md) (K9).

### Lock-on and J-Cart

| Board | Behaviour | Evidence |
|---|---|---|
| Sonic & Knuckles lock-on | The 256 KiB patch below is the UPMEM device of the reference 130 draft: the reference loads it as 256 KiB at combined-image offset `$600000` and mirrors it across `$300000–$3FFFFF` while D0 is set (G2). `$000000–$1FFFFF` selects the 2 MiB base ROM. With D0 clear, `$200000–$3FFFFF` shows the locked cartridge's own upper 2 MiB. A 2 MiB cart such as Sonic 3 wraps, so that window is its ROM. A larger cart does not mirror its header into that window. Forward `$A130F1` writes to the locked cart. With D0 set, `$200000–$2FFFFF` still shows that same locked-cart region and only `$300000–$3FFFFF` becomes the 256 KiB patch, repeated four times. Without a top cart, its undecoded region has no top driver. The cited emulator model overlays the patch and does not itself add a physical +2 MiB offset; the image layout has to supply the upper half. A concatenated image should carry a virtual lock-on board description and identify the save device from the upper game. Game Genie and Action Replay are separate lock-on-class devices and have no register map in this spec. | L1, G2, J2. Empty connector residue, cheat-device maps and reset type are [U-0164](../../unknowns/U-0164-md-lockon-residue-jcart-lanes.md). |
| Codemasters J-Cart | Shared TH is bit 0 of the value the write handler receives, for writes to `$380000–$3FFFFF` (canonical word at `$38FFFE`). On a word write and on an odd-byte write that bit is D0. On an even-byte write the handler receives the even byte in the low 8 bits, so bit 0 is D8. On a word read the first extra pad occupies D0–D5, TH is on D6, the second extra pad occupies D8–D13 and D14 is low in GPGX. D7 carries EEPROM SDA where fitted. Odd byte reads the low half and even byte reads the high half. Each set of low six bits follows the normal active-low pad multiplexing for the current TH phase. Model a shared TH transition at one bus effect edge and keep both pad states. EEPROM writes belong to the separate `$300000–$37FFFF` decode. | L2, I1, P4. See D6 and [U-0164](../../unknowns/U-0164-md-lockon-residue-jcart-lanes.md) for pad/lane/reset questions. |

### Unlicensed, multicart and custom profiles

These are reference models, with provenance per row. PCB identities and
profiles are independent of header title. The SF-001/002/004 rows are
selected by the ROM-type field carrying the `SF` family together with
the matching product suffix, which is how the reference loader installs
them (G5); a bare `SF` title without that pair selects nothing. The record of unverified protection
logic is [U-0017](../../unknowns/U-0017-md-unlicensed-protection-hardware-truth.md).
Blank strobes and behaviour outside a defined decode inherit the bus
interface and the underlying selected chip, where present.

| Family | Register effects, mapping and reset | Evidence |
|---|---|---|
| Realtec, e.g. Funny World & Balloon Boy, Whac-a-Critter, Earth Defense | GPGX builds the boot slice as eight copies of the 8 KiB at file offset `$7E000`, placed after the 4 MiB image, and reset maps that slice across `$000000–$3FFFFF`. The first read of `$100` in that model pulses a CPU-only reset; the source marks that pulse as unconfirmed on hardware. Writes to even `$402000` store a two-bit force mask and `$404000` a two-bit force value for two upper chip address lines. In terms of 64 KiB CPU page number, start with the low three page bits and replace bits 1–2 where the corresponding force-mask bits are set. D0=1 at `$400000` applies and locks the configuration until reset. PicoDrive copies the last 8 KiB of the loaded image into an extra bank and mirrors that bank across the aperture. It treats `$402000` data D4–D0 as a 128 KiB unit span, `$400000` D2–D1 and `$404000` D2–D0 as the high/low pieces of the base in those units, and applies valid changes dynamically. For a nonzero span and a valid base, the model projects repeating spans starting from that base. Behaviour at zero span and out-of-range configurations requires PCB evidence. The pin-forcing and span interpretations require arbitration. | G3, P2, D3 |
| Address-selected X-in-1 | PicoDrive selects a source base of `(A & $3E) × $10000` on a `/TIME` write, ignores the data and projects the remaining ROM from that address into the low aperture. Reset selects base zero. GPGX's 64 KiB board instead rotates 64 pages modulo 64 from the address's low six bits. GPGX's generic handler invokes it for odd writes below `$A13060`. | P2, G4 |
| Radica read-select | A `/TIME` read selects the bank by address, with a subsequent data read using the new map. In the 64 KiB reference, OR CPU 64 KiB page with A6–A1 of the triggering address. The 128 KiB variant ignores A1 and maps the lower 2 MiB using the same OR rule with A6–A2. Its upper 2 MiB can be mirrored 8 KiB SRAM (Sensible Soccer Plus). GPGX supplies `$FFFF` on the trigger read. PicoDrive uses an additive 64 KiB source base, returns zero and resets the selector to zero. Actual output drive and reset retention need per-edition evidence. | G4, P2 |
| 1800-in-1 | A `/TIME` word read chooses a 128 KiB base with selector bits from A1, A2, A4 and A5 (highest to lowest). GPGX maps successive source pages starting there and returns `3` as the menu strap. Actual alternatives 0–3 select the menu variant. A5 versus A6 is underdetermined by accessed addresses. | G4, [U-0165](../../unknowns/U-0165-md-unlicensed-realtec-pcb.md) |
| Golden Mega 250-in-1 | Write in the `$080000–$08FFFF` decode (observed word at `$089000`), select 256 KiB block number with data bits D0, D7, D6 from highest to lowest, then map successive pages with wrap across the populated 2 MiB image. Other bit assignments fit the observed writes. | G4, [U-0165](../../unknowns/U-0165-md-unlicensed-realtec-pcb.md) |
| WD1601 family, observed Canon board | `/TIME` word `$A13002` switches upper physical 2 MiB of ROM to CPU `$000000–$1FFFFF` and repeated 8 KiB backup to upper 2 MiB. GPGX applies on address alone. Other WD1601 flash geometry and command data remain unknown. | G4, [U-0165](../../unknowns/U-0165-md-unlicensed-realtec-pcb.md) |
| SF-001 | Low-64-KiB writes at offsets whose bits A11–A8 are `$E`. D7 swaps first 256 KiB to physical byte offset `$380000` and on newer boards overlays odd SRAM at `$3C0000–$3FFFFF`. D5 locks further changes. GPGX uses D6 to disable cartridge read drive, with register writes still possible until locked. Reset clears control and selects linear mapping. | G5, P3 |
| SF-002 | Same E offset write filter in PicoDrive. D7 selects source `$000000–$1BFFFF` at CPU `$200000–$3BFFFF`, or the linear source when clear. Reset clears D7. | G5, P3 |
| SF-004 | PicoDrive writes low-64-KiB offsets with bits A11–A8 = D/E/F to separate latches. D register bit 7 gates SRAM. E bit 7 must be set for writes, E bit 6 selects an ascending set of eight 256 KiB windows wrapping modulo eight rather than replicating the same bank. F bits 6–4 select first bank for `$000000–$1FFFFF`. `/TIME` read returns F high nibble. Reset D/F=0 and E=`$80`. Other revisions and extra modes need validation. | G5, P3 |
| Protection-dependent low-ROM paging | In GPGX 32 KiB models, bank bits D5–D0 OR into the first MiB's address bits A20–A15. The alternate 64 KiB model repeats one bank (D3–D0) into the first MiB on a nonzero write. Zero restores default mapping for both. Register address is profile-specific. Map open reads as a decode outcome and only drive constants when evidence identifies board logic. | G4, G8, U-0017 |
| Other custom ROM/save devices | GPGX and PicoDrive track further profiles including Super Mario World 64, Lion King 3, SF-004 variations, T5740 SPI save boards, cartridge flash command and protection register devices. Those entries are a research queue, with board-level evidence needed before assigning exact lanes, masks and transitions for all variants ([U-0165](../../unknowns/U-0165-md-unlicensed-realtec-pcb.md)). | G8, P7, U-0017 |

### Pier Solar and Paprium

**Pier Solar.** PicoDrive's released-board compatibility model uses
`$A13001` as a control latch, reset value 1. D1 enables writes to
`$A13003/05/07`, which select 512 KiB ROM banks for `$280000`,
`$300000` and `$380000`. Aligned word writes use the low byte. The low
`$000000–$27FFFF` is linear after the boot phase. Software toggles SPI at
`$A13009` (D0 data in, D1 clock, D2 active-low hold, D3 active-low chip
select) and reads data out through `$A1300B`. The reviewed compatibility
device uses a 16-bit address, 64 KiB array and 128-byte write page, MSB
first. With chip select low and hold inactive, opcodes `01/02/03/04/05/06`
write status, write data, read data, disable writes, read status and
enable writes respectively. In that model the rising clock edge shifts
in a bit or advances the outgoing bit. Raising chip select resets command
framing and releases output high. The array write gate uses status D1.
Status D3–D2 protects nothing, the highest 16 KiB, the highest 32 KiB,
or the whole array for values 0 through 3. Reads increment through the
whole array; writes increment within the 128-byte page. The model updates
array bytes during reception. Exact fitted part, chip-select timing and
programming latency are [U-0168](../../unknowns/U-0168-md-pier-solar-spi-protection.md) (P5, P6).

The boot model repeats a 32 KiB slice and opens the ROM after three byte
reads in `$010000–$01FFFF`. The PicoDrive author explicitly identifies
this as a substitute for a more involved protection sequence. Physical
unlock and reset behavior, the role of D0, and input-decode details remain
[U-0017](../../unknowns/U-0017-md-unlicensed-protection-hardware-truth.md)
and [U-0168](../../unknowns/U-0168-md-pier-solar-spi-protection.md). The CD enhancement uses a cartridge plus CD path and does not make
the cartridge a standard SSF2 board (P5, K5, B2).

**Paprium.** Public replacement projects expose a guest/coprocessor boundary.
In Krikzz's replacement, the first 8 KiB of the cartridge aperture is
dual-port RAM, seeded from flash on reset. With the SDRAM overlay on,
`$002000–$00FFFF` selects SDRAM through a coprocessor pointer that advances by two bytes
on each completed CPU read. Other
selected low-aperture addresses use flash. The CPU submits nonzero
command words at `$001FEA`, opcode in the high byte. The MCU sets
`$001FE4` D2 and `$001FE6` D14 during service, clears both on completion
and replaces the command word with its response. The public model includes
a `$00AA` → `$00FF` handshake, `81/84` overlay enable/disable,
`DB` DMA setup, `DF/E0` save reads/writes and operations for sprite lists,
unpacking, audio and MegaWire. This describes the compatibility hardware
only. The public sources include startup and protection substitutes.
Retail command timing, fuller opcode semantics, hidden status/watchdog
behavior and hardware revision differences are [U-0169](../../unknowns/U-0169-md-paprium-retail-commands.md) (W1, W2).

### Sega Channel, TeraDrive and SVP

- Sega Channel is an add-on cartridge/receiver with downloadable program
  storage. Its downloaded image and physical adapter are different media
  profiles. The reviewed GPGX source contains a commented stub that passes
  through the bus. It is no register-level reference (O1).
- TeraDrive combines a PC and Mega Drive with cartridge support. The
  PC/MD sharing and boot logic belong to the machine configuration.
  BlastEm’s TeraDrive hardware notes describe boot firmware probing both
  cartridge/expansion ranges for nonempty data and looking for a
  shifted Sega signature. This is TeraDrive boot software behavior (O2).
- SVP implementation is E2.10. Preserve cartridge ROM at
  `$000000–$1FFFFF`, shared DRAM `$300000–$31FFFF` and aliases through
  `$37FFFF`, cell-arranged windows `$390000–$39FFFF` and
  `$3A0000–$3AFFFF`, and system I/O hooks at `$A15000–$A1500F`
  (command/result at `$A15000/02`, status at `$A15004`, other hooks for
  the SVP spec). Forward eligible VDP DMA and CPU cycles through the bus.
  Reserve the `SV` declaration at `$1C8` for SVP interpretation (O3).

### Deterministic state and timing

This is the project integration contract. A profile owns selection
latches, protection and reset state, writable cartridge memory, pending
serial/flash operations and board-controlled signals. A checkpoint stores
all guest-observable state and outstanding deadlines. Persistence stores
the committed retained bytes, following the project's confirmation policy.
Powered device state and reset of the console or a bus master are separate
events. Use master clock timestamps for device deadlines and bus access
edges, with no independent wall-clock scheduling. The sources establish
some peripheral timings (I3–I5, K4, R1). Exact select and reset edge offsets,
reset classes, DMA and Z80 strobes, and any board-inserted wait states
are covered by the [bus specification](bus.md) and [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md)
or the board-specific questions below. A convenient zero-cycle mapper
delay beyond the bus cycle is a modeling choice pending those measurements.

## Claims, citations and confidence

Keys in the behaviour tables refer to the scoped claims below. A board
association marks the revisions described by that source. The confidence
of a chip data sheet applies to the named part and conditions, and of a
flash-cart reference design to that design revision.

| Key | Claim / scope | Evidence | Confidence |
|---|---|---|---|
| B1 | Connector wiring and access selects | [Melair cartridge pinout](https://mrmelair.com/2019/01/17/sega-megadrive-genesis-cartridge-pinout/), [ChN cartridge build and pinout](https://www.chn-dev.net/Projects/MultiConsoleCopier/), Sega MDII service manuals 001, 001-2, 001-3 schematics for board connections | `single-source` for select windows and timing interpretation |
| B2 | Protection and compatibility symptoms | Known-bugs research, MD-073–088, 106, 110–111, 120–124, 130, 132, 134–135 and CD-044 | `single-source` per report |
| B3 | TMSS boot cartridge read and distinction between console and metadata | Sega Genesis Technical Bulletin #18 and [Plutiedev ROM header](https://www.plutiedev.com/rom-header), System Type; [MegaDrive Wiki, TMSS](https://md.railgun.works/index.php?title=Trademark_Security_System) | `official` for requirement, `single-source` for read observation |
| S1 | Header and external RAM convention, development board word writes | [Sega Genesis Software Manual](https://segaretro.org/images/9/95/GenesisSoftwareManual.pdf), 1991/07/09 reference 229 “Cartridge,” §§1–3 pp. 1–3 and 02/20/92 S-W revision p. 86. Territory extensions: ref: Genesis-Plus-GX@2499cd3:core/loadrom.c:1078–1117 | `official` for the manual fields, `single-source` for latter parser conventions |
| S2 | Standard six-bit mapper map, reset, RAM control | [Sega Genesis Technical Bulletin #20](https://segaretro.org/images/2/27/GenesisTechnicalBulletins.pdf), “Regarding the Production of Games over 16 Mbits,” p. 2, “Regarding MEGA DRIVE Bank Switching,” pp. 3–4 | `official` |
| S3 | 32X ID window | Sega Mega Drive Technical Info #9, MD-TECH-09-100694, Address Checker Memory Mapping p. 6 | `official` |
| F1 | Loader transforms including SMD lane order and signature | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:662–753 | `single-source` for detection |
| F2 | SMD lane order, alternate suffixes, MDX and detection | ref: Genesis-Plus-GX@2499cd3:core/loadrom.c:202–282, 639–682; ref: PicoDrive@91a378c:pico/cart.c:23, 692–710, 799–817 | `consensus` for lane conversion in Genesis Plus GX and jgenesis, `single-source` for MDX |
| F3 | SMD prefix and part metadata | [Charles MacDonald, Super Magic Drive file format information](https://www.neperos.com/article/pidmogc7910c284e), §1, format verified on a physical copier | `hw-measured` for the header; see D7 for the lane-example conflict |
| G1 | SRAM header corrections, fill choices, other flash convention | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sram.c:48–155 | `single-source` |
| G2 | Sega mapper and lock-on implementation | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1223–1329, 2287–2314 | `single-source` |
| G3 | Realtec reference model | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:999–1026, 1894–1959 | `single-source` |
| G4 | Multicarts and address/data-controlled reference mappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1990–2257, 2287–2314 | `single-source` |
| G5 | SF family reference mappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1334–1591 | `single-source` |
| G8 | Further protection/SPI/flash models | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:102–265, 1595–1890, 2316–2577 | `single-source` |
| J1 | Full-byte selector, identity startup and mapping detection in jgenesis | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:123–217 | `single-source` |
| J2 | Header-derived lane ranges and save evidence, lock-on metadata | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external.rs:12–112; ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:72–124 | `single-source` |
| I1 | EEPROM part and board map, phase and generic lane wrappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_i2c.c:65–155, 178–264, 286–618, 623–890; [author's Genesis Serial EEPROM notes](https://krikzz.com/pub/support/everdrive-md/v2/gen_eeprom.pdf) | `single-source` for PCB/part mapping |
| I2 | Differing EEPROM addresses and part associations | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external/metadata.rs:27–153 | `single-source` |
| I3 | X24C01/02 protocol and part timings | [Xicor Data Book](https://bitsavers.trailing-edge.com/components/xicor/1990_Xicor_Data_Book.pdf), X24C01 and X24C02 individual data sheets | `official` |
| I4 | Conventional 24C01C/02C/04C/08C/16C protocol, timing and addressing | [Microchip DS20006141A](https://ww1.microchip.com/downloads/en/DeviceDoc/AT24C01C-AT24C02C-AT24C04C-AT24C08C-Data-Sheet-20006141A.pdf), AC characteristics and device operation; [DS20006051](https://ww1.microchip.com/downloads/aemDocuments/documents/MPD/ProductDocuments/DataSheets/AT24C16C-16-Kbit-I2C-Serial-EEPROM-DS20006051.pdf), same sections | `official` |
| I5 | 24C65 cache, pointer and programming times | [Microchip DS21073J](https://ww1.microchip.com/downloads/en/DeviceDoc/21073j.pdf), §§1, 3–5, 7–8 | `official` |
| K1 | X-series Extended SSF and I/O | [Krikzz, extended_ssf-v2.txt](https://krikzz.com/pub/support/mega-everdrive/x3x5x7/dev/extended_ssf-v2.txt), 2014-09-22, lines 4–65; [original Mega EverDrive v1 version](https://krikzz.com/pub/support/mega-everdrive/v1/dev/extended_ssf-v2.txt) | `official` |
| K2 | PRO/CORE word spec and SSF reference RTL behaviour | ref: mega-ed-pub@7064f45:extended-ssf.md:1–51; ref: mega-ed-pub@7064f45:fpga/mapper/map_ssf/map_ssf.sv:16–111 | `official` |
| K3 | X7 bank 31 and I/O observations | [Robert Hargreaves, Detecting Mega Everdrive Models](https://blog.roberthargreaves.com/2025/02/05/detecting-mega-everdrive-models), hardware idle-status table and SRAM note | `hw-measured` for those X7 idle values, `single-source` for wider series inference |
| K4 | PRO/CORE EDIO, addressing, status and FIFO behaviour | ref: mega-ed-pub@7064f45:edio/everdrive.h:13–141; ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/base_io.sv:32–139, 146–238, 243–364; ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/everdrive.sv:185–193 | `official` |
| K5 | PRO usage, modes, restrictions and ROM suffixes | [Krikzz, Mega EverDrive PRO user manual](https://krikzz.com/pub/support/mega-everdrive/pro-series/mega-ed-pro-manual.pdf), pp. 2–3, 12–13; ref: mega-ed-pub@7064f45:edio/README.md:1–13 | `official` |
| K6 | CD external backup mapper and public top-level project selection | ref: mega-ed-pub@7064f45:fpga/mapper/map_mcd/map_mcd.sv:12–50; ref: mega-ed-pub@7064f45:fpga/mapper/lib_bram/ram_cart.sv:21–80; ref: mega-ed-pub@7064f45:fpga/mapper/map_smd_cd/hub.sv:6–25; ref: mega-ed-pub@7064f45:fpga/mapper/lib_mcd/mcd_core.sv:29–67 | `official` for reference design |
| K7 | Terraonion MegaSD interface evidence | [Terraonion MegaSD product and DEV manual](https://terraonion.com/en/product/megasd/index.html); ref: Genesis-Plus-GX@2499cd3:core/cart_hw/megasd.c:77–101, 150–343, 479–971; ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:537–575 | `official` for product scope, `single-source` for driver behavior |
| K9 | PRO MD+ overlay, transport and reset | ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/mdp.sv:161–251 | `official` for reference design |
| K10 | Terraonion MegaSD DEV manual Rev. 2 | Terraonion, *MEGA SD DEV MANUAL REV.2* (`https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf`, 9 pp.; Wayback snapshot `20230314184450`), MD+ commands `$10–$21`, `SEGA MEGASD` Mode 1, `SEGA SSF2` enhanced mapper | `official` |
| R1 | FM1208S Sonic 3 variant and FM1808 part behaviours | [Sonic 3 FeRAM adapter](https://test.hackaday.io/project/13425-sonic-3-feram-adapter/discussion-173644); [Radio 2005-11, Japanese Sonic 3 PCB tracing, fig. 9](https://tehnoarhiv.cc/ra/2005-11.pdf); [Ramtron FM1808 data sheet](https://www.tme.eu/Document/c5908833f432af44bdcf17ff6a3c32df/fm1808ds_r3_1.pdf), AC characteristics | `single-source` for mapped board details, `official` for FM1808 |
| R2 | Sonic 3 `171-6658A` physical PCB inspection (`512 × 8` FRAM) | RetroShock, *Mega Drive / Genesis PCB Preservation Project* (`http://retroshock.bplaced.net/mdg_pcb.html` and `http://retroshock.bplaced.net/downloads/megadriv.xml`, 2015-04-04, `sonic3`) | `hw-measured` |
| R3 | Ramtron `FM1208S` 4-Kbit (`512 × 8`) organization | Ramtron International, *FM1208S 4Kb Nonvolatile FRAM* datasheet (512 × 8-bit parallel FRAM) | `official` |
| L1 | Lock-on decode and patch overlay | [Plutiedev, Sonic & Knuckles Lock-on](https://plutiedev.com/lockon); [sanni cartridge reader, MD support](https://github.com/sanni/cartreader/blob/master/Cart_Reader/MD.ino), lock-on path; G2 | `single-source` for full physical forwarding; independent agreement on patch window |
| L2 | Pad packing and shared TH | ref: Genesis-Plus-GX@2499cd3:core/input_hw/gamepad.c:290–305; I1 | `single-source` |
| P1 | Standard mapper write widths and reset at startup | ref: PicoDrive@91a378c:pico/carthw/carthw.c:15–101 | `single-source` |
| P2 | Realtec, multicart and Radica models | ref: PicoDrive@91a378c:pico/carthw/carthw.c:113–300 | `single-source` |
| P3 | SF board models | ref: PicoDrive@91a378c:pico/carthw/carthw.c:511–730 | `single-source` |
| P4 | J-Cart model | ref: PicoDrive@91a378c:pico/carthw/carthw.c:1170–1207 | `single-source` |
| P5 | Pier Solar mapper and protection approximation | ref: PicoDrive@91a378c:pico/carthw/carthw.c:310–498 | `single-source` |
| P6 | SPI model and phase behavior | ref: PicoDrive@91a378c:pico/carthw/eeprom_spi.c:43–359 | `single-source` |
| P7 | Further protection models | ref: PicoDrive@91a378c:pico/carthw/carthw.c:747–1166, `pico/carthw.cfg` board inventory | `single-source` |
| W1 | Paprium public replacement map and handshake | ref: mega-ppm@84be6bd:fpga/paprium.sv:74–100; ref: mega-ppm@84be6bd:fpga/sdram_io.sv:35–53; ref: mega-ppm@84be6bd:mcu/mame.h:61–115; ref: mega-ppm@84be6bd:mcu/paprium.c:63–102, 129–232 | `single-source` |
| W2 | Public Paprium model limitations and provenance | [Paprium MiSTer project, history and lineage](https://github.com/thekoalakoa/Paprium_MiSTer/blob/main/README.md); W1 reset/boot substitutions | `single-source` |
| O1 | Sega Channel device preservation record and stub | [Video Game History Foundation, Sega Channel recovery](https://gamehistory.org/segachannel/); ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:2581–2590 | `single-source` |
| O2 | TeraDrive machine identity and cartridge | [BlastEm TeraDrive hardware notes](https://www.retrodev.com/blastem/trac/wiki/TeradriveHardwareNotes), TMSS Firmware; [MAME's TeraDrive machine definition](https://github.com/mamedev/mame/blob/master/src/mame/pc/teradrive.cpp) | `single-source` |
| X1 | CFI NOR parts and layouts, T-5740 SPI EEPROM board | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/flash_cfi.c, flash_cfi.h, md_cart.c (CFI and T-5740 selection), eeprom_spi.h | `single-source` |
| X2 | 93C46 Microwire machine and its Master System / Game Gear-only selection | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_93c.c, eeprom_93c.h, sms_cart.c | `single-source` |
| A1 | Linear-board RAM always writable; D1-to-write-enable wiring doubt | ref: ares@1875ec6:ares/md/cartridge/board/linear.cpp, standard.cpp | `single-source` |
| B4 | MegaWiFi NOR pairing and `$A130C0–$A130CF` window; Realtec word-lane positions cross-check | ref: blastem@1935a96:romdb.c, megawifi.c | `single-source` |
| O3 | SVP bus hooks | archived project notes `knowledge/platforms/sega-mega-drive-svp.md`, “External memory” and “68000-side registers,” citing notaz SVP documentation and ares | `single-source` for unverified hooks |

## Divergences

1. **D1 — Standard width and unpopulated ROM.** S2 specifies six selector
   bits. J1 keeps eight. P1 also accepts a byte but rejects a selection
   beyond the image. G2 masks the offset against its cartridge allocation.
   S2 is the standard target. Retail 315-5779 pin population, strobe and
   reset classes need [U-0160](../../unknowns/U-0160-md-retail-315-5779-latch.md).
2. **D2 — SRAM and extended SSF.** S2 and G2 use active-high protect,
   while J1 ignores D1. G2 models a 64 KiB overlay, and J2 models header
   geometry. K1 and K2 assign bank 31 to different physical ranges and D14
   only has a documented 32X use on X-series. The PRO public word-only
   description and low-strobe HDL also differ. The reference HDL's
   `$A130F1` odd-byte alias is specified above. Shipping-board agreement
   is still open. Track saves and reset by board and firmware ([U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md), [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md)).
3. **D3 — Realtec.** G3 uses a pin mask/value and a one-shot apply latch.
   P2 uses size/base latches and live updates. Both mirror an 8 KiB boot
   slice across the 4 MiB aperture. G3 copies file offset `$7E000` and P2
   copies the last 8 KiB of the loaded image. They also differ on reset
   effects and TMSS handling. G3's simulated vector reset is explicitly
   provisional ([U-0165](../../unknowns/U-0165-md-unlicensed-realtec-pcb.md), U-0017).
4. **D4 — EEPROM PCB decode and part IDs.** GPGX's mirrored Sega/EA reads
   and writes cover the upper 2 MiB aperture, while jgenesis models an
   explicit address and separate bit number. EA low-lane vs even byte,
   NBA Jam TE 24C04 vs 24C02, Micro Machines 2 24C16 vs 24C08 and 24C65 vs
   a 24C64-family model need PCB confirmation. jgenesis word writes pass
   only the low 8 bits at the even address (I1, I2, [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md)).
5. **D5 — EEPROM programming.** I1 changes stored bytes during reception.
   Manufacturer data sheets specify STOP-triggered programming, busy NACK
   and part-specific cache/page behaviour. In particular, 24C65's 64-byte
   cache feeds eight 8-byte page operations. Treat live-write emulator
   models as compatibility evidence for software transactions (I3–I5).
6. **D6 — J-Cart byte and word packing.** GPGX uses one word layout with
   high/even and low/odd reads derived from it. PicoDrive's word handler
   assembles its even byte in the low half while assigning individual
   byte reads by address parity, so the byte paths disagree in effect
   with GPGX and may not agree with its own word view (L2, P4, [U-0164](../../unknowns/U-0164-md-lockon-residue-jcart-lanes.md)).
7. **D7 — SMD recognition and lane example.** MacDonald's conversion
   example puts the first half at even offsets. GPGX and jgenesis put it
   at odd offsets, consistent with their signature at canonical `$100`.
   A headered linear image can trigger GPGX's length-only 512-byte strip
   and deinterleave where jgenesis checks prospective signatures. Preserve
   raw first on strong raw evidence and permit format selection (F1–F3).
8. **D8 — Proprietary protection.** PicoDrive's Pier Solar read countdown
   and Krikzz's Paprium boot substitutions demonstrate compatibility
   paths. Neither establishes the retail unlock sequence or timing
   (P5, W1, W2, U-0017).
9. **D9 — `$A130F1` D1 wiring (R131).** S2 documents D1 as write
   protection and G2 honours it on every standard board. A1 leaves
   linear-board RAM always writable and records that many boards do not
   appear to connect D1 to write-enable. The reference 130 draft resolved this
   with a per-board wired flag defaulting to unwired. That default is
   not adopted: it would invert the documented standard profile on
   unknown boards. The wiring is board data, the standard profile keeps
   D1 protection, and the per-board census is
   [U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md).
   A third Realtec lane position also joins D3 from the same review:
   one core carries the two pin values on word-write D9–D10 with the
   enable on D8 (A1), beside the G3 byte and P2 span models.
10. **D10 — Microwire on Mega Drive (R131).** The reference 130 draft specified a
    93Cxx Microwire save for a Mega Drive board family. In the cited
    source the 93C46 machine is selected only by Master System / Game
    Gear boards, and the named Mega Drive titles use I²C J-Cart wiring
    (X2, I1). The device machine is recorded above; no MD wiring is
    claimed. [U-0260](../../unknowns/U-0260-md-microwire-93cxx-on-md.md).
11. **D11 — `SEGA SSF2` board identity (R131).** The reference loader
    reads that string (at most 8 MiB) as the Terraonion enhanced board,
    never as the Sega standard mapper (G2); other loaders fold the same
    string into the standard mapper. Selection by string alone is
    therefore loader-defined. Profiles key the three boards apart, and
    the enhanced behaviour stays `single-source` (K7).
12. **D12 — Non-power-of-two image tail (R131).** References pad the
    image buffer to the next power of two and mirror the padded buffer;
    whole-image modulo mirroring agrees everywhere except above twice
    the size of a non-power-of-two image (B4, F1). No board evidence
    settles the tail. [U-0261](../../unknowns/U-0261-md-nonpow2-image-tail.md).

## Test plan

The test ROM census §6 gap 10 lists
no general mapper/save torture ROM. Use synthetic fixtures, self-measuring
ROMs executed from WRAM where they change the current instruction bank,
and external bus captures for strobe and contention checks. The following
are test designs or existing candidates. This research did not execute a ROM.

| Target | Test and observation | Evidence level for expectations |
|---|---|---|
| Header, file formats and image sizes | Host-generated byte fixtures for every normalization row. Check fields and checksum, two nonidentical blocks, part chain, word-swapped/headered combinations, malformed/truncated declarations, headerless raw, and a payload beyond all ordinary mapper capacities. Homebrew reset probe varies one header field at a time against configured region and TMSS state. | Format sources F1–F3, official header S1, TMSS B3 |
| Linear bus, open bus and SSF2 | Self-measuring ROM and configurable test PCB. Tag each window and banks 0–63 with distinct words. Walk selectors 0–255, odd/even/word writes, reset classes, holes, mirrors, bank changes with save overlaid, first instruction/read after write, Z80 banked read and VDP DMA source. Capture select/read/write strobes and use the [bus specification](bus.md) residue tests; Puggsy/Fido Dido are manual regression candidates per B2. | S2, B1, P1, U-0120, [U-0160](../../unknowns/U-0160-md-retail-315-5779-latch.md) |
| SRAM/FRAM | Probe all four control values, mirror boundaries and internal chip wrap for odd/even/word profiles. Write and read complementary lane values. Capture ROM-vs-undriven other lane. Check warm reset, cold boot with supplied retained state, and rapid cycles on a FRAM board. Known-bugs MD-075, 078–081, 110, 120–124 and 132 give fixture candidates. | S1–S2, R1, [U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md) |
| EEPROM | Self-measuring ROM for each PCB wiring and part. Verify simultaneous vs split strobes, read mux, START/STOP, repeated START, wrong device address NACK, early NACK, sequential cell and block wrap, page/cache wrap, busy polling measured in master ticks, and reset at each phase. NBA Jam and Dodge Danpei are manual candidates (MD-073/074). | I1–I5 and [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md) |
| X5/X7 and PRO | Bank-tagged self-test on named PCB and OS revisions. Probe W0 gating, lane width, D14/D11, bank 30/31 and both edges of the backup subwindow, LED and byte-write protect. Probe X-series SD/SPI/USB/math registers by documented mode. PRO EDIO reference and synthetic host peer cover FIFO empty/full/order, status strobe, timer wrap, mailbox and indirect pointer/protection. PRO MD+ exercises overlay key and command overflow. | K1–K4, K9 and [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md)/[U-0167](../../unknowns/U-0167-md-flash-cart-command-matrix.md) |
| PRO CD and MegaSD | Self-measuring cart program checks external RAM cart ID, byte placement, mirrors, D0 protect and reset. Use the census §2.5 Krikzz mcd-verificator for CD-core gate-array checks and §2.2 240p Test Suite cartridge diagnostics for attached Mode 1. A paired-disc probe tests CD/ROM split, response and playback progress with guest-visible timestamps. | K5–K7 and [U-0167](../../unknowns/U-0167-md-flash-cart-command-matrix.md). Census gives CD test provenance. |
| Lock-on and J-Cart | Pair synthetic base/top apertures to observe forwarding, patch selection, absent top cartridge and actual top-device RAM writes. J-Cart ROM reads and writes even/odd/word controls with asymmetric pads, steps shared TH, and bit-bangs EEPROM with shifting input. The census §2.4 controller test can serve as a normal pad baseline. | L1–L2, I1, P4 and [U-0164](../../unknowns/U-0164-md-lockon-residue-jcart-lanes.md) |
| Pirates, Pier Solar, Paprium | Family-specific bus replay and probe PCB with synthetic page tags for each table row. For locked/unknown paths use original-board traces via owned hardware. Observe read-induced remaps, reset and mapper locks, detect lane drive, and verify side effects before subsequent fetch. Pier Solar check protected and open windows, SPI and enhanced-CD start (census §4/§5b, MD-086/CD-044). Paprium test mapper windows and command/response timing against real board; use the replacement only to test its own profile. | G3–G5, G8, P2–P7, W1–W2, U-0017 and [U-0165](../../unknowns/U-0165-md-unlicensed-realtec-pcb.md)/[U-0168](../../unknowns/U-0168-md-pier-solar-spi-protection.md)/[U-0169](../../unknowns/U-0169-md-paprium-retail-commands.md) |
| CFI flash-save, T-5740, MegaWiFi (R131) | Synthetic CFI fixture: unlock, program (verify only bits clear), sector erase, autoselect and CFI query reads, save-bank switch at the last 64 KiB bank. T-5740 profile writes and reads through `/TIME`. MegaWiFi window probe at `$A130C0–$A130CF` only; network behaviour is out of scope. | X1, B4 |
| Notes and SVP boundaries | Check independent board selection and cartridge bus routing as the corresponding system specs land. E2.10 owns SVP functional and DMA regression vectors. | O1–O3 |

## Open questions

The desk curator checked the archived manuals and platform notes and
reported no retail timing trace for the 315-5779, X5/X7, Pier Solar,
Paprium or FRAM, and no archived copy of the SSFII community document
(question 1581). The vendor and emulator evidence above gives the
corresponding documented or reference behaviour. No PCB measurements were
available for this task.

- Board-level read/write effect edge → [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md).
- Protection behavior and fake constant reads → [U-0017](../../unknowns/U-0017-md-unlicensed-protection-hardware-truth.md).
- Reliable generic fallback for missing or bad board metadata → [U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md).

## Filed unknowns

This branch already had U-0001 through U-0129. Parallel reviews are filing
other numbers, so the cartridge questions start at U-0160. U-0130 through
U-0159 are not on this branch.

- [U-0160](../../unknowns/U-0160-md-retail-315-5779-latch.md) — retail 315-5779 latch, strobes, bank misses and `/TIME` reads.
- [U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md) — SRAM/FRAM aperture, lanes, protect and power-up.
- [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md) — EEPROM part, straps and reset during a write.
- [U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md) — EverDrive model and firmware map, including the `$A130F1` alias.
- [U-0164](../../unknowns/U-0164-md-lockon-residue-jcart-lanes.md) — lock-on residue, J-Cart lanes, Game Genie and Action Replay.
- [U-0165](../../unknowns/U-0165-md-unlicensed-realtec-pcb.md) — Realtec and other unlicensed PCB maps.
- [U-0166](../../unknowns/U-0166-md-smd-lane-order-copier-variants.md) — SMD lane order and copier variants.
- [U-0167](../../unknowns/U-0167-md-flash-cart-command-matrix.md) — flash-cart command matrix and CD overlay timing.
- [U-0168](../../unknowns/U-0168-md-pier-solar-spi-protection.md) — Pier Solar SPI part and protection handshake.
- [U-0169](../../unknowns/U-0169-md-paprium-retail-commands.md) — Paprium retail commands and revision map.
- [U-0260](../../unknowns/U-0260-md-microwire-93cxx-on-md.md) — Microwire 93Cxx on any Mega Drive board (R131).
- [U-0261](../../unknowns/U-0261-md-nonpow2-image-tail.md) — non-power-of-two image tail mirroring (R131).
- [U-0262](../../unknowns/U-0262-md-32x-side-save-access.md) — cartridge save access from the 32X side (R131).
- [U-0263](../../unknowns/U-0263-md-t5740-spi-wiring.md) — T-5740 SPI wiring and part selection.
- [U-0264](../../unknowns/U-0264-md-low-rom-protection-paging.md) — protection-dependent low-ROM paging profiles.
- [U-0265](../../unknowns/U-0265-md-fl-cfi-part-profiles.md) — CFI part data for `FL` declarations.
- [U-0266](../../unknowns/U-0266-md-megawifi-cart-window.md) — MegaWiFi window decode, peer interface and NOR descriptor.

The remaining reference 130 proposals need no new file: pin-level select timing
and bank-effect latency are [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md);
EverDrive firmware registers are U-0163/U-0167; FRAM behaviour is
U-0161; Pier Solar and Paprium are U-0168/U-0169; Sega Channel is the
O1 note above; EEPROM write completion across reset is U-0162.

## Revision history

| Date | Author | Change |
|---|---|---|
| 2026-11-30 | Codex | Initial draft for S44. |
| 2026-11-30 | Grok | Independent review. Corrected EDIO address notation, the PRO `$A130F1` bank alias, MegaSD `$A130F0` bit and bank-0 behaviour, the Realtec boot slice, the EEPROM word-write gap, J-Cart even-byte TH, and lock-on upper-half wording. Filed U-0160–U-0169. |
| 2026-11-30 | Muse Code (muse-wonder-1.0) | R131 reconciliation of closed prior discussion against this spec. Re-verified each #130-only claim against its cited source (Genesis-Plus-GX, jgenesis, PicoDrive, ares, BlastEm at the commits cited). Folded: header-falsehood loader corrections, probe-gated copier strip and sub-1 KiB mirror-pad, CFI NOR flash-save boards, T-5740 SPI EEPROM, MegaWiFi window, MegaSD string selection, SF selection key, UPMEM naming. Recorded D9–D12 (D1 wiring default not adopted; Microwire not an MD device on current evidence) and filed U-0260–U-0262. No Grok correction reverted. |
| 2026-12-04 | Antigravity | Cross-referenced companion [board-profiles.md](board-profiles.md) and [board-profiles.csv](board-profiles.csv); reconciled the MegaSD Enhanced SSF2 / MD+ section with official `MegaSD_DEV_Manual.pdf` Rev. 2 (`K10`); noted the Sonic 3 `FM1208S` 512 × 8 vs 2 KiB × 8 capacity discrepancy and added `R2` (RetroShock) and `R3` (Ramtron `FM1208S` datasheet) to the reference table. |
