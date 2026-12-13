<!-- SPDX-License-Identifier: MPL-2.0 -->
# XBAND (USA) modem cartridge

The library identifies the 524,288-byte USA program by its full SHA-1
`f4d9c4e2b09f1cb9ba9137b5cdc4f5e92d8d8bd6`. SHA-256 is
`00f45a0ca9b11d1540a3df7ff17ad65b20425667a876cdc7b6e56680e3d4f73f`.
The supplied image has an erased $100–$1FF header, an initial SSP of zero
and a reset PC of $000200. These are observations of this image. See the
[board table](board-profiles.csv) for the corresponding exception.

## Cartridge map

| 68000 address | Reset, D2 clear | D2 set | Confidence and evidence |
|---|---|---|---|
| $000000–$07FFFF | 512 KiB program ROM | SRAM at $000000–$00FFFF | `consensus` for the bank exchange, from the patent, hardware backup utility and vector copy below |
| $200000–$27FFFF | SRAM at $200000–$20FFFF | 512 KiB program ROM | `official` for 64 KiB battery-backed SRAM, `consensus` for its switched base |
| $3BFE03 | Address-map control, D2 clear | Writing D2 selects high ROM and low SRAM | `single-source` for the byte address and bit, corroborated by the program's word store to $3BFE02 |
| $3BC169, $3BC16B | LED data and output enable respectively | Same | `single-source` from the hardware backup utility. The current model leaves these ports unimplemented. |
| $3A0000–$3BFFFF | ASIC/modem investigation window | Same | `single-source` for individual software accesses. The full extent of physical decode, aliases and readback are [U-0601](../../unknowns/U-0601-md-xband-asic-modem.md). |

Catapult describes the powered-on map with the top game disabled. After the
processor installs exception vectors in SRAM it exchanges ROM and RAM. A
separate control enables the game cartridge. The model implements the two
direct maps using both SRAM byte lanes and the low byte strobe for the control
latch. Unmapped reads leave the cartridge data pins undriven. The model covers
the documented capacities. Standalone XBAND has the direct reset map. The
optional pass-through composition is described below. Flash programming is
unimplemented. [Catapult patent US5624316A, Fig. 3
maps 50 and 57, Fig. 12 and “Memory Maps”](https://patents.google.com/patent/US5624316A/en),
[Sega/Catapult technical bulletin 32, §3.1](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf#page=148),
[hardware utility register definitions](https://github.com/g0-07/xband_sak/blob/1c73537f4b720653b4bbc6dba0856423b2d79202/inc/mem_mapper.h),
[utility bank switch](https://github.com/g0-07/xband_sak/blob/1c73537f4b720653b4bbc6dba0856423b2d79202/src/mem_mapper.c).

The bulletin gives 2400 bit/s and describes the separate modem and custom
logic (`official`). The revival service documents use of battery-backed
state on working modems (`single-source`). Neither supplies Genesis idle
register values. BlastEm's 0.5.0 release notes report an offline XBAND menu
(`single-source` for that release). The notes do not identify the image by
hash. [Bulletin 32](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf#page=148),
[revival service](https://xband.retrocomputing.network/),
[BlastEm release notes](https://www.retrodev.com/blastem/changes.html).

## Fred register interface

The following addresses describe transactions the Genesis vendor code is
written to use, with confidence `official (vendor source)`. Applying them to
a particular retail board is `single-source` unless corroborated by the
patent, backup utility or USA image trace above. Addresses are 68000 byte
addresses. The driver generally addresses the low lane of word-spaced
registers. Nicknames for address regions below describe their function.

- **Mapping and transitions.** The fixed pair is $3BFE01/$3BFE03. When the
  OS uses the low-address mapping it accesses the pair at $000181/$000183.
  On the mapping register, D6 enables Genesis exception handling, D5 is
  assigned to SNES exception handling, D4 enables the fixed internal
  window, D3 enables internal registers, D2 selects high ROM, D1 enables
  the bounded ROM window and D0 selects a dual-RAM mode. The transition
  register assigns D3 to forcing a mode change, D2 to exception decode
  and D0 to selecting the state that hides the top cartridge. The
  crash-recovery code writes both possible register locations, programs a
  transition-address comparator, and reads that address to switch modes.
  It also uses a read at $000000 to recover access to the low register
  pair. D7 on the mapping register and the detailed effects of several
  feature combinations remain unknown.
  (`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/OSCore/harddefines.h`,
  `ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Runtime/Exceptions.c`)
- **Comparators and overlays.** Each ordinary patch slot uses three
  consecutive low-lane bytes starting at $3BC001 plus eight times the slot.
  The bytes carry the game word address least significant first. Genesis
  software also sets D6:D5 of the third byte. Slots 0–10 have individual
  enable bits, D0–D7 at $3BC0D9 and D0–D2 at $3BC0DB. Slot 14 starts at
  $3BC071 and uses D6 of $3BC0DB for the transition match. D7 enables a
  zero-page overlay. The replacement-word table base is programmed at
  $3BC0D1/$3BC0D3 in 32-byte units, low part first. The SRAM base and
  limit use $3BC0C1/$3BC0C3 and $3BC0C9/$3BC0CB, respectively, in
  64-byte units, low part first. The ROM limit and base use $3BC0E1 and
  $3BC0E9 in 16 KiB units, as derived from the driver's actual shifts.
  The definitions also locate range registers at $3BC081/$3BC083/$3BC085,
  range translation fields at $3BC0A1/$3BC0A3/$3BC0A5 and address-status
  bytes at $3BC0F9/$3BC0FB. Exact range comparison, overlaps and
  simultaneous-match priority remain unknown.
  (`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/OSCore/harddefines.h`,
  `ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/RoskoSega.c`,
  `ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Runtime/Exceptions.c`)
- **Fred serial bridge.** $3BC121 queues a transmit byte and $3BC129 reads
  and consumes a received byte. $3BC141 reports transmit FIFO full on
  D0 and empty on D1, received break on D2 and overrun on D3. D4–D5
  and D6–D7 concern smart-card receive and transmit retries respectively.
  $3BC131 reports receive FIFO data on D0, framing and parity errors on
  D1/D2 and a two-bit frame tag on D3–D4. Read the receive time at
  $3BC139 before popping the byte. The frame tag follows the oldest
  queued byte and reports the current frame when the queue is empty.
  The control at $3BC119 enables or resets the bridge on D0/D1 and
  configures character size, stop bits, parity and break on D2–D7.
  $3BC159 uses D0/D1 for smart-card receive/transmit retry enables, D2
  for smart-card mode and D3 for synchronization. $3BC111/$3BC113
  give vertical timing. The driver also names $3BC149 for guard timing,
  $3BC151 for bit timing and $3BC161 for writing vertical-sync control.
  The USA trace includes an even-byte access at $3BC154, so an odd-only
  assumption for the whole ASIC needs verification.
  (`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/OSCore/harddefines.h`,
  `ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Comm/PModem.c`)
- **Accessory I/O.** $3BC169/$3BC16B are LED output data and direction.
  $3BC101 controls smart-card clock, data direction and level, reset and
  power on D0–D4, with additional interface controls on D5–D6.
  $3BC103 D0 controls programming voltage. $3BC109 reports card detect,
  input data, clock, output direction and data, reset, power and
  programming voltage from D0 through D7, respectively.
  (`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/OSCore/harddefines.h`)

In the archived Genesis client, the game-header probe's fixed-register
path selects $00 and restores $04 from Work RAM. The source also has a
conditional implementation using the low register pair and a comparator
read at $000064 to change modes. It establishes how software can bring
the game and selected XBAND windows into view. The header probe alone
cannot establish that $00 disables every Fred window across the 4 MiB
aperture. (`official (vendor source)`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Cartridge/GameID.c`)

The patent's preferred design describes 16 comparator slots, including
a transition comparator, and an exception counter. An exception can
expose the code windows while the game remains selected. A transition
read can change the mapping after the CPU has prefetched the instructions
it needs. The slot enables and addresses above come from Genesis
software. The patent's slot count and mapping diagrams are design
evidence for the mechanism, with the exact retail slot count and
decoder behavior still open.
(`official` design)
[Catapult patent US5624316A, Figs. 10–15 and “Memory Maps”](https://patents.google.com/patent/US5624316A/en#description).

### Rockwell data pump

The Genesis driver addresses 32 data-pump registers as $3BC181 plus twice
the register index ($00–$1F). This is separate from the Fred serial bridge.
The driver distinguishes 2324DP and 2424DP variants in its dialing setup
and uses the mapping below (`official (vendor source)`). Rockwell's
compatible data-pump family documents the full interface fields, including
bits the client never tests. Transfer of unused fields and power-on
values to a particular retail cartridge remains unverified. The scanned
Pocky schematic shows a separate modem circuit and telephone interface,
but supplies no Genesis software reset values.
(`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Comm/PModemPriv.h`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Comm/PModem.c`,
`ref: Pocky_XBAND.pdf sheets 6–9`)
[Rockwell interface, Tables 3-1 and 3-2](https://fresh-eggs.github.io/assets/RC2324DPL.pdf#page=22).

The client uses these fields. Register numbers in this list are data-pump
indices. Unlisted bits, including unused indices $01, $02, $0A, $11, $14
and $15, have no observed use in the reviewed driver. Rockwell's tables
cover additional functions.

- **Data and setup.** $00 is the receive byte and $10 is the transmit
  byte. $03 D1 controls guard tone. $04 D6 requests software reset.
  $05 D3 controls the compromise equalizer and D6 enables DTMF
  detection. $06 D1–D0 select character width, D2 controls the stop-bit
  count, D3 enables parity and D5–D4 select parity. $07 D1/D2 select
  loopback-related modes and D3/D5 enable loopback responses. $08 D0
  is request to send, D1 requests retraining, D3 freezes timing
  recovery, D6 selects the parallel transmit path and D7 selects
  asynchronous mode. $09 D0 requests sleep, D2 selects data mode,
  D3 selects leased-line mode, D4 selects originate/answer mode and
  D5 selects tone/pulse dialing. The driver uses D6 in its call-mode
  setup.
- **Detectors and flags.** At $0B, D7–D5 report the three tone detectors,
  D4/D3 report answer-tone detections, D1 reports DTMF detection and
  D0 is associated with Bell 103. $0C D3–D0 carry the decoded digit and
  D7 flags detected energy. $0D D2 through D5 report modem training
  sequences or related scrambler state. $0E D2–D0 encode speed, D3–D5
  flag overrun, framing and parity errors, and D7 reports retraining.
  $0F D7 reports received line signal/carrier, D5/D4 give clear-to-send
  and data-set-ready status, and D3 indicates ringing.
- **Configuration and DSP access.** $12 selects the modem configuration.
  At $13 D7–D4 control transmit attenuation and D3–D2 control speaker
  volume. $16/$17 give the low/high bytes for Y RAM and $18/$19 give
  them for X RAM. $1A/$1C select the Y/X address and $1B/$1D control
  those accesses. D0 selects data versus coefficient RAM, D1 selects
  write versus read and D7 is the access request. The driver waits for
  D7 to clear after starting an operation. $1D D3 selects DSP I/O
  access.
- **Handshakes.** $1E, at $3BC1BD, signals receive buffer full on D0 and
  transmit buffer empty on D3. $1F, at $3BC1BF, takes a configuration
  request on D0. The driver waits for the modem to clear it. D3 of
  $1F signals a status change, distinct from D3 at $3BC1BD.

**Disconnected line.** The initialization poll at PC $206406 follows a
data-pump software reset. D3 at $3BC1BD means the DSP has emptied the
transmit buffer. The driver waits for it before reading the self-test
result, and also polls it before sending dial digits. After the modem
settles with an empty transmitter, D3 is high independently of the phone
line. During dial-tone detection, D7 of $3BC197 reports energy through the
call-progress filter. With no signal reaching the filter, it is low and
the dial-tone wait expires. These bit meanings are `official (vendor
source)` and corroborated by Rockwell. The expected pair of offline bit
levels is `single-source` for the Genesis board. No retail bus recording
establishes how soon D3 rises, what drives the other bits, or the full
bytes that software reads. HACK-0022 supplies the expected settled
levels through its existing two-bit approximation.
(`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Comm/PModem.c`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Comm/PModemPriv.h`)
[Rockwell tone and buffer status definitions, Table 3-2](https://fresh-eggs.github.io/assets/RC2324DPL.pdf#page=26).

## Cold boot and TMSS

An unmodified image on Tower's early NTSC MD started 206 instructions.
At 100,000 and 40,000,000 master ticks the last instruction was still
at $00027E. There were **zero completed 68000 accesses** to
$3A0000–$3BFFFF. The attempted longword write goes to the VDP data port at
$C00000. The program had started a 65,535-byte VRAM fill, cleared the DMA
enable bit and selected CRAM before completion. Tower's live fill destination
became unsupported and held the data port, with $FE69 transfers outstanding.
The manual specifies clearing the enable bit after completion. That hang was
a gap in Tower's VDP model, not unknown hardware: a fill retargeted to CRAM
entered an unsupported state that never accepted the CPU write. reference 688 (prior discussion) implements the fill contract (U-0101), and cold boot now passes
$00027E. Only whether clearing DMA enable stops the fill, and the exact
CPU wait, remain open. [Genesis software
manual, VRAM fill](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf#page=35),
[U-0602 on the live fill and CPU acknowledge](../../unknowns/U-0602-md-vdp-fill-disable-and-retarget.md),
[U-0101 on non-VRAM fills](../../unknowns/U-0101-md-vdp-cram-vsram-fill-source.md).

On Tower's TMSS board, the built-in open startup firmware stayed in its
rejection loop at $0002A2 through 40,000,000 ticks with zero window accesses.
The program's own conditional write to $A14000 near $000242 can only run
after control reaches it. The selected board exposes its ordinary ROM at
reset and honors the console's firmware selection. No retail bus capture
establishes who supplies the header during TMSS inspection or what should
execute at $200100 on this unit. TMSS boot sequence (`crates/top-core/src/md/board.rs`),
[U-0600](../../unknowns/U-0600-md-xband-reset-tmss.md).

The archived Genesis loader confirms the intended destination at $200100.
It copies exception vectors to high SRAM, switches the banks from console
Work RAM and then jumps into the high OS ROM. On the cold path, its TMSS write unlocks
the VDP after the loader has control. This explains the high-ROM jump in our
trace. The archive does not explain the erased bytes in this specific USA
image or establish the cartridge-bus source for the TMSS security header.
(`official (vendor source)`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Sega1.0/SegaOS/OSCore/ROMLoader.c`)

## Controlled warm-path trace

To inspect the cartridge independently of the cold VDP stop, a headless
diagnostic supplied the normal VDP unlock and set controller-port 1 direction
to $40 before transferring control via Work RAM to the image's own SSP/PC.
This selects the existing warm branch at $00021C–$00022A. The diagnostic
changed no cartridge bytes. It describes a synthetic initial console state.

The code around $00029E copies 30 vector words to high SRAM, then builds a
short routine in Work RAM. Its word store at $FFE000 exchanges the banks.
Execution continues at $2002D0 and branches to the erased area at $200100.
The processor takes the line-F exception to $2016BC. Its handler eventually
reaches further OS initialization, including the register accesses below.
These are `single-source` findings from our own instruction analysis and
Tower trace. The archived project notes's *meganet-tectoy-protocol* §11
independently identified the high code addresses and port-2 driver entries.

Completed accesses in order, using 24-bit bus addresses and hexadecimal
values. All rows occurred once except the final poll. Byte clear operations
produce a read followed by a write. Read values report the emulated bus.

| Instruction PC | Bus address | Width | R/W | Value |
|---|---|---|---|---|
| $FFE000 | $3BFE02 | word | W | $0004 |
| $FFE00E | $3BFE03 | byte | W | $10 |
| $FFE01A | $3BC071 | byte | W | $00 |
| $FFE020 | $3BC073 | byte | W | $01 |
| $FFE026 | $3BC075 | byte | W | $60 |
| $FFE02C | $3BC0C1 | byte | W | $80 |
| $FFE032 | $3BC0C3 | byte | W | $00 |
| $FFE036 | $3BC0C9 | byte | W | $80 |
| $FFE03C | $3BC0CB | byte | W | $00 |
| $FFE040 | $3BC0DB | byte | W | $C0 |
| $FFE046 | $3BFE01 | byte | W | $08 |
| $FFE072 | $3BFE03 | byte | W | $04 |
| $FF0EFE | $3BFE03 | byte | W | $00 |
| $FF0FE4 | $3BFE03 | byte | W | $04 |
| $216E2A | $3BC101 | byte | W | $00 |
| $216E2E | $3BC103 | byte | W | $00 |
| $2063A6 | $3BC1B1 | byte | R, W | $71, $00 |
| $2063AC | $3BC1B3 | byte | R, W | $71, $00 |
| $2063B2 | $3BC1B9 | byte | W | $36 |
| $2063BA | $3BC1BB | byte | W | $8A |
| $2063DA | $3BC1BB | byte | R | $40 |
| $2063E6 | $3BC189 | byte | W | $40 |
| $206406 | $3BC1BD | byte | R | $40, repeated |

The last loop tests bit 3 and also checks a deadline based on low RAM at $C8.
The emulated open bus returned $40 on all 849,751 samples through
1,700,000,000 ticks. Two samples fell across trace-chunk boundaries before a
fresh instruction-start notification. Display enable remained clear at each
100-million-tick sample. No offline menu appeared. None of the port-2
keyboard entry points at $20093C, $200C6E or $200DD2 ran during the final
1.6 billion ticks. Keyboard protocol evidence is in
MD keyboards and
[U-0594](../../unknowns/U-0594-md-xband-keyboard-wire-variants.md).

For a local image, `cargo run -p top-run -- "$TOP_XBAND_ROM" 4` exercises
the ordinary cold path. Add `--tmss` for the firmware path. The opt-in
`xband_library_requires_the_complete_board_hash` test uses the same
environment variable to check loose and archived library detection.

## Composed cartridge and offline policy

The XBAND cartridge and game keep their independently resolved board wiring
and normalized image identities. The composition implements the following
mapping from the experiment below (`single-source`, observed software use
and emulator traces). The physical reset wiring and the behavior of
unobserved selector values remain open in [U-0600](../../unknowns/U-0600-md-xband-reset-tmss.md)
and [U-0601](../../unknowns/U-0601-md-xband-asic-modem.md).

- Before the first selector write, the game supplies the TMSS header at
  $000100–$0001FF. XBAND supplies its reset vectors and the rest of the
  direct map. The MK3 experiment below found the header alone sufficient
  for handoff. The patent's disabled top slot supports using the modem's
  own vectors. Retail header wiring still needs a capture.
- The observed $04 and $10 writes retain XBAND's direct map, with D2
  controlling the bank exchange. An explicit low-lane $00 write selects
  the game's map. The model forwards the full cartridge aperture and
  /TIME, keeping the selector write so the OS can restore $04. The game
  can therefore read at $3A0000–$3BFFFF. The extent of any ASIC overlay
  in this mode remains [U-0601](../../unknowns/U-0601-md-xband-asic-modem.md).
- [HACK-0022](../../hacks/HACK-0022-xband-offline-modem.md) supplies the
  two status bits used by the OS. D3 of $3BC1BD lets modem initialization
  finish. D7 of $3BC197 stays clear so the OS's deadline returns a
  phone-line error. Other bits remain undriven. This is a deterministic
  offline policy derived from the software checks, pending Genesis
  hardware measurements.

Launch with `top-run <xband> <fields> --xband-game <game>`, or select the
libretro `xband` subsystem and supply XBAND first, then the game. The desktop
can use `top_content::read_xband_pair` and `MdSettings::load_xband`. The
pass-through supports linear MD boards with ordinary ROM, parallel save
RAM or serial EEPROM. The OS's own table decides which game it recognizes.
XBAND SRAM uses the standalone `XBAND (USA).srm` file. The game uses its
normal `<game>.srm` if its board has a battery device. The libretro
subsystem publishes one save ID per slot. In top-run, `--sram-in` and
`--sram-out` address XBAND SRAM. Use `--game-sram-in` and
`--game-sram-out` for the game's battery file. File states bind both
normalized SHA-256 hashes and both board profiles.

## Cold-boot experiment with Mortal Kombat 3 (USA)

Supplying MK3's header to TMSS was sufficient for firmware handoff in this
pre-reference 688 experiment. The cold boot still stopped at the VDP write at $00027E.
Whether a retail unit obtains its signature from the top cartridge remains open.

This headless experiment used the XBAND hash above, MK3 SHA-1
`55cdcba77f7fcd9994e748524d40c98089344160`, and the 2 KiB retail TMSS
firmware SHA-1 `3f50b76b0529db7f79c396b5e808cc0786ffc311`. Each row
started from power-on with fresh SRAM and no input. Both cartridges have
reset PC $000200. The first instruction fetch differs, so the trace identifies
which ROM actually received control. The cut was 80 million MD reference
ticks without TMSS and 800 million with retail TMSS.

| Cartridge source on the 68000 bus | Early NTSC, no TMSS | Retail TMSS, NTSC |
|---|---|---|
| XBAND direct reset map, MK3 attached with game select inactive | XBAND stalls at $00027E | Header rejected. Firmware loops at $0002C4 without entering XBAND. |
| MK3 drives $100–$1FF while XBAND supplies vectors and code | Same XBAND stall | Header accepted. XBAND starts at tick 494,909,436 and stalls at $00027E. |
| MK3 also drives the reset SSP/PC at $000000–$000007 | Same XBAND stall | Same handoff tick and XBAND stall. |
| Full game pass-through, MK3 drives $000000–$3FFFFF | MK3 executes with display enabled | Header accepted. MK3 executes with display enabled. |

The first row follows Catapult's reset map. The two partial maps test
hypotheses about the retail header wiring. The last row is a game-only
control consistent with the physical switch. [Catapult patent, Figs. 3–4
and “Memory Maps”](https://patents.google.com/patent/US5624316A/en),
[Sega/Catapult bulletin 32, §3.1](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf#page=148).

The cold trace recorded **zero XBAND ASIC or modem transactions** in every row.
In full pass-through, the 899 reads in $3A0000–$3BFFFF by each final cut were
ordinary reads of the 4 MiB game ROM. For the XBAND stalls, register 1 was
$04 and the uncompleted fill length was $FE69 without TMSS and $FE67 with it.
Tower's open TMSS firmware independently reproduced the header-only result.

### Offline modem control

A separate warm diagnostic used the port-1 initialization described above.
In the RAM-resident game-identification routine, PC $FF0EFE writes $00 to
$3BFE03 and PC $FF0FE4 restores $04. For that interval alone, an experimental
decode exposed MK3 throughout the cartridge aperture except for the ASIC
window. The program made 132 game-ROM reads, from the first at $000180
(PC $FF0F14) to the last at $0001DE (PC $FF0FD0). No cold run reached the
selector. Its retail electrical behavior is unverified.

| Warm diagnostic with full MK3 available during the ID check | Result |
|---|---|
| Undriven modem status | PC $206406 read $40 from $3BC1BD 154,319 times by 400 million ticks. Display disabled. |
| Experimental offline status, $3BC1BD returns $08 | The poll completed on its first read. Display enabled by 250 million ticks. At 1.2 billion ticks the OS was running, with a centered warning about game availability over the XBAND background. |
| Drive only D3 at $3BC1BD, leave other bits undriven | The read returned $48. The trace reached the same PC and produced the same field as the $08 run. |

There was no phone line or carrier simulation. The status override tests a
software condition and does not establish a retail modem reset value. With
only the MK3 header connected and with the top game completely deselected,
the same warm initialization and $08 response produced pixel-identical
warnings at 3.2 billion ticks. No input was sent. The visible result was
an XBAND dialog; the main menu was not observed.

<details>
<summary>Warm diagnostic register accesses after the first modem-status poll</summary>

The earlier accesses through PC $2063E6 are listed in the preceding
[warm trace](#controlled-warm-path-trace). This table gives the distinct
subsequent PC, direction and value combinations from the full-MK3, $08
run through the sampled field. All numbers are hexadecimal. Each listed PC
performs its indicated operation, including both halves of a read/write pair.

| Address | Instruction PC(s) and bus values |
|---|---|
| $3BC109 | $216E6A (R $04) |
| $3BC119 | $206502 (W $1F). $206506 (W $1D) |
| $3BC151 | $2064EC (W $82) |
| $3BC154 | $2064F2 (R $19, W $00) |
| $3BC159 | $2064F6 (W $08) |
| $3BC18D | $206540 (R $00). $206548 (W $03) |
| $3BC18F | $206638 (R $71, W $71) |
| $3BC191 | $20650C (R $71, W $F1) |
| $3BC193 | $20641A, $20697C (R $71, W $71) |
| $3BC1A5 | $20694A (W $84) |
| $3BC1A7 | $20644E, $206488 (R $00). $206456 (W $00). $206490 (W $20) |
| $3BC1AD | $2067B6 (W $C0) |
| $3BC1AF | $2067C4 (W $A8) |
| $3BC1B5 | $2067CA (W $21) |
| $3BC1B7 | $2067D8 (R $71, W $71). $2067EA (R $71, W $73). $2067F2 (R $71, W $F1). $206812 (R $40) |
| $3BC1BB | $206412 (R $71, W $71) |
| $3BC1BD | $206406 (R $08) |
| $3BC1BF | $206422, $20645C, $206496, $206514, $20654E, $206640, $206952, $206984 (R $71, W $71). $206442, $20647C, $2064B6, $206534, $20656E, $206660, $206972, $2069A4 (R $40) |

</details>

### How the OS identifies MK3 and selects the warning

The OS computes an ID from the selected game's header, then looks it up
in an XBAND resource. Both steps below are `single-source`, from our own
analysis of the USA images identified above and repeated headless bus traces.
The tests used fresh SRAM, the same warm reset state, and only D3 driven at
$3BC1BD. No controller input was sent.

The routine at $21E7D8 runs from Work RAM at $FF0EF8. It writes $00 to
$3BFE03, then makes the following 132 reads from the low cartridge aperture,
in order. All address ranges below are inclusive.

| Instruction PC | Read on MK3 | Contribution to ID |
|---|---|---|
| $FF0F14 | Five bytes, $180–$184 | Find the hyphen in the product field. |
| $FF0F2E | Two bytes, $185–$186 | Skip the leading zero. |
| $FF0F56 | Five bytes, $186–$18A | Pack up to five decimal digits into nibbles, starting at bit 16. MK3 yields $97116. |
| $FF0FA0 | Eight big-endian words starting at $180, $182, …, $18E | Add the product/version field and the stored Sega checksum to the packed value. Shift the result left 16 bits. |
| $FF0FD0 | 112 big-endian words starting at $100, $102, …, $1DE | Add the header through $1DF, keeping the low 32 bits. |

The word sums for MK3 are $1FBEB and $13EB41 respectively. An independent
calculation gives **$6D14EB41**, the value the traced OS stored at $003666
at PC $21E92C after restoring $04 to $3BFE03. The OS uses the stored
checksum as one input. It never recomputes it over the game body in this
routine. Neither a high ROM mirror nor a modem/ASIC data register supplied
any of the 132 reads.

Two experimental maps exposed MK3 during that selection interval. One
forwarded the full 4 MiB game outside the ASIC window. The other forwarded
only $100–$1FF. Both produced identical instruction and data traces through
the sampled field at 453,900,876 ticks, including all 132 reads, the stored
ID, and the same warning. The full and header-only fields also matched
byte for byte.

At $20CE68 the OS gets the saved ID. Its call at $20CE7A looks up resource
type $18, item $00. With fresh SRAM its payload is at $24DB20.
PC $21E5D2 reads successive 32-bit keys at $24DB24, $24DB30, $24DB3C
and $24DB48. PC $21E5D4 compares each with the computed ID. A match returns
the 32-bit value at key address +8. Exhausting the loop returns −1 at
$21E5F0. Only −1 selects dialog 9 at $20CE84. All four comparisons missed
for MK3. This establishes that the OS read MK3 correctly and that this
database did not recognize it. It leaves open what data a retail unit might
have received from the service.

**Positive control (experiment hack).** In a separate run, a scratch bus
overlay supplied MK3's computed ID only for the two word reads of the
first resource key at $24DB24 and $24DB26. The game header, the row's
return value, and the OS instructions were the originals. D3 remained
the only driven modem-status bit. PC $21E5E0 now returned the row's
value of 1, and the OS took the branch to $20CE92 without requesting
dialog 9 or reading its text. The field ending at tick 1,203,886,356
showed the green XBAND logo and a prompt to press any button. The modem
poll at $206406 had executed once, returning $48. No button was pressed
at the title screen. A matching local row was sufficient to get this far;
gameplay compatibility and any downloadable MK3 patch remain untested.

### Built-in game keys and their storage

The name lookup at $21E6C8 loads resource type $18, items $00 and $01.
It finds the matching key in item $00 and uses the same zero-based index
to select a NUL-terminated name from item $01 at $24DB64. The table word
at $24DB20 is the last index, 3. The four keys therefore have four names.
The header fingerprints below were calculated independently from the owner's
No-Intro images. Evidence is `single-source` for the ROM structure and the
headless observations. The retail matches agree with the OS name lookup.

| Key address | Key | OS name | Matching No-Intro release | SHA-1 of the first 512 bytes only |
|---|---|---|---|---|
| $24DB24 | $AB6348E9 | Mortal Kombat | Mortal Kombat (World), header version 00 | `f03c12eabd7892694c2ab442955ad376406de57f` |
| $24DB30 | $E30C296E | NBA Jam | NBA Jam (USA, Europe), header version 00 | `39a27acf8e147acce54ca6ce8a70be04aacb012e` |
| $24DB3C | $39677BDB | NBA Jam | NBA Jam (USA, Europe) (Rev 1), header version 01 | `dc113d46d85396aad2b37230e98d623e0bed838e` |
| $24DB48 | $0000029A | Stimulator Game | No match in the scan | — |

The archived Genesis source assigns decimal 666 ($0000029A) to its
development simulator in place of reading a cartridge header. This
identifies the purpose of the built-in test key (`official (vendor
source)`).
(`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Cartridge/GameID.c`)

The scan read the first 512 bytes of each of 53 images, including every
region and revision found for Mortal Kombat I–III, Ultimate MK3, both NBA
Jam editions, NBA Live 95/96, Madden 95/96, NHL 94–96, Super Street Fighter
II, WeaponLord, Primal Rage, FIFA 95/96, Kawasaki Superbike Challenge,
Road Rash 3 and Doom Troopers. The scan included betas, Sega Channel demos,
rereleases, Elitserien 95/96 and NBA Pro Basketball '94. For 52 headers the
full fingerprint was available. For the USA MK3 beta, the serial scan did
not finish within 512 bytes. Its independently determined low half ($97EB)
excludes all four keys. The candidate list includes historical and revival
service titles. [Historical Genesis game list](https://www.eaglesoftltd.com/retro/genesis/hardware-projects/xbandpi-noobs),
[revival service's supported games](https://xband.retrocomputing.network/).

After the OS selects high ROM and low SRAM, the built-in table is in the
XBAND program ROM at file offset $4DB20, bus address $24DB20. The SRAM
occupies $000000–$00FFFF in that configuration. At reset it occupies
$200000–$20FFFF. The dynamic lookup follows the resource list rooted at
$00FD60, then returns the selected item's payload. The OS also has a
separate update routine at $21E626 that submits a new type-$18/item-$00
resource. The experiment did not exercise a service download.

**SRAM controls.** Three independent power-ons with Mortal Kombat began
with 64 KiB of zeroes (Tower default), 64 KiB of $FF, or the save exported
after the OS initialized the $FF case. All three read the first key from
$24DB24 and returned 1 from $24DB2C. Their title fields were pixel-identical.
In the exported save, $00FD60 pointed to $008326. The type-$18 directory
node was at $008310 in SRAM. Its item list started at $24DB5E (names)
and linked to $24DB1A (keys), six bytes before the ROM table payload. Reusing the initialized save with MK3 still
produced four ROM comparisons and warning 9. These controls cover local
initialization. A retail save carrying a service-supplied update was
unavailable.

**Offline controller run.** All three retail matches took the normal match
branch at $20CE92 with fresh SRAM. The selected cartridge supplied its
original header on every game read. The diagnostic would stop on a request
past the 512 bytes supplied. The warm setup and modem D3 override were the
same as above, with the original compatibility table throughout. At 1.2
billion ticks each system displayed the XBAND title. Port-1 A was pressed
at 1.28 billion ticks and released 22 million ticks later. At 1.85 billion
ticks each system showed the same four-slot player-selection screen, with
the upper-left New Player highlighted. Button input therefore works through
the standard MD pad path. While that screen waited, the OS continued reading
$3BC109 from PC $216E6A and writing LED data at $3BC169 from PC $FF3242.
The boot poll at $3BC1BD had completed on its first read.

In the Mortal Kombat run, choosing the first slot opened player creation.
The standard pad operated the on-screen keyboard and character picker.
After accepting a four-character test name and a portrait, the OS returned
to the four slots at 5.6 billion ticks with the new profile highlighted.
A fresh power-on using that exported SRAM restored the name and portrait
in the first slot after the title button press. The compatibility lookup
still used $24DB24.

Selecting the saved player opened the XBAND main menu. At 6.28 billion
ticks the menu offered Challenge, Player List, Mailbox, Stats, Options and
Return. During the idle sample the OS read $3BC109 from $216E6A, and the original $3BC1BD boot poll did not recur. No compatibility
row or player record was injected in this run.

Challenge asked the local player to confirm registration. Confirming in
the disconnected diagnostic produced a dialing screen. Modem setup read
$48 at $3BC1BD again. A different loop at PC $205FFC then tested D7 of
$3BC197 and received $40 with D7 clear. This loop also checks a deadline.
No additional modem bit was driven.
By 8.4 billion ticks the OS had replaced the dialing animation with a
phone-line error asking the player to check the connection and try again.
Registration was the first observed step that required a working line.

In the initial composition experiment after reference 688, a cold headless run of the
unchanged Mortal Kombat pair recorded its key $AB6348E9 and sampled modem
status by 180 million MD reference ticks on early NTSC. With Tower's open
TMSS, it did both by 700 million ticks. These are `single-source` emulator
observations of the two startup paths.

The opt-in `xband_mortal_kombat_offline_menu` core test takes the two
private images from `TOP_XBAND_ROM` and `TOP_XBAND_GAME_ROM` (Mortal
Kombat (World), SHA-1 `c098bf38ddd755ab7caa4612d025be2039009eb2`).
It starts from cold power-on with the reference 688 VDP fix, creates a local player
with pad input, and checks the menu and the no-line registration result.
Run it with
`cargo test --release -p top-core --test xband -- --ignored --nocapture`.

## Service game patches

The ROM's compatibility list identifies a cartridge. The game patch is a
separate resource keyed by the same 32-bit header fingerprint. In the
archived Genesis software the downloadable record begins with four
big-endian 32-bit fields in this order.

1. Game fingerprint.
2. Patch version. The version is nonnegative.
3. Flags. D2 indicates a compressed body.
4. Body length in bytes, excluding the 16-byte header.

The body starts immediately after the length. The archived Genesis
service handler reads the header and the declared number of body bytes,
then submits the complete record to the patch database. The six Genesis
files inspected in the patch archive all had the declared record size.
For compressed patches the client reads a four-byte compression header
before the LZSS stream. Its first word is a checksum field and its second
word is the expanded size. The recorded checksum used to validate the
resident patch is computed separately over the entire resident record.
Confidence is `official (vendor source)` for the format handled by this
client and `single-source` for correspondence to the archived files.
(`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/OSCore/Messages.c`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Misc/ByteSwap.h`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/PatchDB.h`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/GamePatch.h`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Graphics/Decompress.h`,
`ref: XBAND_Game_Patches.zip XBAND Game Patches/Sega/`)

**Persistence and validation.** Within 64 KiB of cartridge SRAM, the
Genesis client allocates a persistent database heap separately from the
game runtime heap. In the archived Genesis definitions the generic resource
type for game patches is 8. Its item IDs are locally allocated. Lookup
walks the items of that type and compares each payload's fingerprint
with the selected game. The cache keeps an existing same-version item,
replaces it on a version change, and can evict older-used patches for
space. If a patch for the current game fits only in the runtime heap it
can still be made resident for that session. There is no fixed SRAM slot
per game. Database insertion updates the resource type's CRC over its
directory node and SRAM items. On launch the client copies the selected
record to the base of its game heap and, for compression, expands its
body there and updates its flags and length. It checks nonzero length,
the selected fingerprint, a CRC-16/CCITT calculation initialized to
$FFFF over the resulting record and whether it and its data fit in the
game heap without overlapping OS scratch space. The resident CRC checks
integrity against the locally recorded copy. It does not authenticate
the publisher.
(`official (vendor source)`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/GenesisMemoryMap.h`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/DBTypes.h`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/DB.c`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/PatchDB.c`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/PatchDBPriv.h`)

**Activation.** The client calls the resident 68000 payload. In the
archived Genesis patch inspected, the patch installs its own Fred
descriptors and replacement words in SRAM, then enables its selected
comparators. One comparator can substitute an ordinary word from
the replacement table for the addressed game ROM word. To redirect
execution, the substituted word is a 68000 TRAP instruction. The game
patch sets the corresponding exception vector to a routine in cartridge
SRAM, so the fetch and subsequent trap transfer execution without
rewriting the top cartridge. The patch also changes Fred windows and
uses a transition comparator when handing control back to the OS.
This describes the reviewed patch's behavior (`official (vendor source)`).
The patent independently describes detection and substitution as the
hardware mechanism (`official` design).
(`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/OS/Database/PatchDB.c`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/GamePatches/MK/MKCore.a`,
`ref: catapult.tar.gz Catapult/Box-16bit-Feb96/GamePatches/MK/FredSetupEQU.a`)
[Catapult patent US5624316A](https://patents.google.com/patent/US5624316A/en).

A loader for user-supplied files would need to validate record bounds and
the fingerprint, then furnish the record to the game's original client
through a format it accepts. A raw SRAM import would also need the
matching client's allocation metadata, links and resource CRCs.
Compatibility of those details with the exact USA image, a full SRAM
import round trip and live comparator behavior remain open.
[U-0603](../../unknowns/U-0603-md-xband-patch-import.md)

## Brazil and provenance

A contemporary Brazilian report announced Mortal Kombat II, Mortal
Kombat 3, Super Street Fighter II, NBA Jam and FIFA Soccer 95 for Mega
Net 2. A former Tec Toy executive describes the Catapult partnership
and the same selection. This supports a localized XBAND service
(`single-source` contemporary reporting, corroborated by the later
interview). A forum participant also reports shared OS ancestry
(`single-source`). The board, ROM build and [keyboard](xband-keyboard.md)
compatibility require Brazilian evidence. The USA built-in game table
is not the Brazilian launch lineup. The archive searches of the Genesis
client, keyboard firmware and patch archive index found no material
identified as a Mega Net 2 client or keyboard build.
[Ação Games 109, November 1996](https://pt.scribd.com/document/643183074/Acao-Games-109-Novembro-1996-pdf),
[Stefano Arnhold interview](https://www.youtube.com/watch?v=-Ci_ahsUDgc),
[SpritesMind, January 2017](https://gendev.spritesmind.net/forum/viewtopic.php?p=30824#p30824).

The 2026-12-11 research agent read Catapult's original vendor software
and hardware material from the public compilation pinned at
`bd4caa16fb400c129fc82a6ede5b106f8c9ad82c`. Exposure included Genesis
loader, client, modem, ASIC and patch source, the schematic and the
keyboard sources cited in the companion spec. The agent also checked
the lengths of the archived Genesis service patch records. Under the
[original-vendor-source rule](../../process/CLEAN-ROOM.md), the exposed
research agent is ineligible to implement XBAND. The BIOS ZIP remained
unopened. [Compilation](https://github.com/Cinghialotto/xband/tree/bd4caa16fb400c129fc82a6ede5b106f8c9ad82c).
