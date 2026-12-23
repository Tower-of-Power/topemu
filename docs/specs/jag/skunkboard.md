<!-- SPDX-License-Identifier: MPL-2.0 -->
This spec is a staging document for #797. It moves into the header of the module that implements the
board, in the later pull request that adds it, and this file is then removed.

# Spec — jag/cart: Skunkboard development cartridge

Behaviour spec written under the two-stage clean-room pipeline
([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)). It describes the board as the console sees it, plus
the part of the host protocol that an emulated upload needs.

- System / chip: `jag` / cartridge slot
- Status: draft
- Provenance: the author read the board's published logic, firmware, library and host tool. Whoever
  implements the board works from this spec and not from those sources.

## Behaviour

### Hardware

The Skunkboard is a 16-bit cartridge with flash memory, a USB controller (Cypress EZ-HOST) with
16 KiB of internal RAM, and a CPLD that connects both to the cartridge bus. The console reaches the
RAM through the controller's host port interface (HPI). Revision 1 has 4 MiB of flash with
Intel-style commands. Revisions 2 and 3 have 8 MiB in two banks of 4 MiB with AMD-style commands.

Only the CPLD logic of revision 1 is published. Statements about revisions 2 and 3 come from
software that runs on them (claims 1 and 2).

### Windows

The CPLD decodes one address line, so each window repeats its function at every address (claim 3).

| Window | Read | Write |
|---|---|---|
| `$800000–$BFFFFF`, modes 0 and 1 | Flash word | Mode 0: flash command or data. Mode 1: ignored |
| `$800000–$BFFFFF`, modes 4 to 7 | HPI port chosen by the mode | HPI port chosen by the mode |
| `$C00000–$DFFFFF` | HPI data, in every mode of revision 1 | Bit 14 clear: HPI address. Bit 14 set: CPLD command |

A CPLD command is not passed to the USB controller. Because a write with bit 14 set is
a command, the console can address only HPI locations with that bit clear: all of the internal RAM,
and none of the controller's registers at `$C000`.

All accesses are 16 bits wide; a longword is two word accesses, high word first. What a byte write
does is not documented ([U-3765](../../unknowns/U-3765-jag-skunkboard-rev2-decode.md)).

### CPLD commands

| Value written | Effect | Revisions |
|---|---|---|
| `$4000` | Mode 0: flash read and write | all |
| `$4001` | Mode 1: flash read only | all |
| `$4003` | 6 MiB mode: `$C00000–$DFFFFF` also reads flash; HPI data cannot be read | 2, 3 |
| `$4004` | Mode 4: `$800000` window is HPI data | all |
| `$4005` | Mode 5: window is the HPI mailbox | 1 |
| `$4006` | Mode 6: HPI boot. Both controller strobes are held low | all |
| `$4007` | Mode 7: window is HPI status | 1 |
| `$4BA0`, `$4BA1` | Select flash bank 0 or 1 | 2, 3 |
| `$7BAC`, `$7BAD` | Assert or release reset of the flash and the USB controller | all |

Revision 1 compares bits 15–3 for a mode command and bits 15–1 for a reset command, and ignores
other values with bit 14 set (claim 4). It therefore also accepts `$4002` and `$4003`, which turn off
the flash and the controller in the `$800000` window; no use of either on revision 1 was found. How revisions 2 and 3 decode the rest, how they still accept
commands at `$C00000` in 6 MiB mode, and which flash bytes appear there are open
([U-3765](../../unknowns/U-3765-jag-skunkboard-rev2-decode.md)).

Rows marked "1" are published only for that revision. No software for revision 2 or 3 was found that
uses them.

### Reset

At power-on the mode is 0 and reset is asserted, so the USB controller is held. Revision 1 lifts
reset for the length of each flash read, which lets the console boot from flash at slow bus timing
(claim 5). The board firmware then copies itself to DRAM and runs this sequence:

1. Assert reset, enter HPI boot mode (written twice), release reset.
2. Wait at least 4 ms.
3. Enter mode 4 and restart the controller's idle task: write `$EE18` to HPI address 140, wait at
   least 1 ms, write `$F468` to the same address.

A console reset does not reach the CPLD as far as the published logic shows. The firmware always
leaves the board in mode 1 and bank 0 before it can be reset by hand, for that reason.

### HPI

- A write to the `$C0` window sets the HPI address. Data is then read at `$C0` in any mode, or
  written at `$80` in mode 4.
- The address advances by one word after each data access. The firmware depends on it for block
  copies (claim 6).
- Whether reads and writes share one pointer, and whether a read is buffered ahead, is open
  ([U-3766](../../unknowns/U-3766-jag-skunkboard-hpi-pointer.md)).

Emulation needs only the RAM, the address, the mode and the reset latch. The controller's own
program matters to the console only as "words appear in RAM".

### Flash wiring

Data and address lines are permuted between the cartridge bus and the flash. Data read back equals
data written, so the permutation shows only in commands, status and erase regions (claim 7).

Flash data bit for each console data bit:

| Console | 15 | 14 | 13 | 12 | 11 | 10 | 9 | 8 | 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Flash | 9 | 2 | 10 | 3 | 11 | 4 | 13 | 6 | 5 | 12 | 15 | 1 | 7 | 8 | 14 | 0 |

Flash word-address bit for each console byte-address bit:

| Console | 21 | 20 | 19 | 18 | 17 | 16 | 15 | 14 | 13 | 12 | 11 | 10 | 9 | 8 | 7 | 6 | 5 | 4 | 3 | 2 | 1 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Flash | 18 | 12 | 14 | 20 | 15 | 16 | 19 | 17 | 13 | 3 | 5 | 7 | 6 | 4 | 1 | 2 | 8 | 9 | 10 | 11 | 0 |

A 64 KiB sector is one value of flash address bits 15–20, that is of console bits 14, 15, 16, 17, 18
and 21. **One sector is therefore four separate 16 KiB blocks of the console map**, selected by bits
19 and 20. Three independent uses in the published firmware agree with this reading: the
unlock addresses, the list of small boot sectors, and an erase loop that visits each of the other 63
sectors once (claim 8).

In bank 0 the sector at address 0 is split into eight sectors of 8 KiB, at console offsets `$000000`,
`$002000`, `$080000`, `$082000`, `$100000`, `$102000`, `$180000` and `$182000`. Bank 1 has 64 KiB
sectors only (claim 9).

### Flash commands, revisions 2 and 3

Values and addresses are as the console writes them. "Unlock" is `$9098` to `$80036A`, then
`$C501` to `$801C94` (claim 10).

| Operation | Sequence |
|---|---|
| Program one word | Unlock, `$8088` to `$80036A`, data to the target |
| Erase a sector | Unlock, `$8008` to `$80036A`, unlock, `$8480` to any address in the sector |
| Lock sector 0 | Unlock, `$8008` to `$80036A`, unlock, `$8180` to `$800000` |
| Continuous programming | Unlock, `$8008` to `$80036A`, unlock, `$8088` to `$80036A`; then each write is data |

Programming can only clear bits. Continuous programming ends with a flash reset (`$7BAC`). The lock
also ends only with that reset or a power cycle: once the board firmware has
run, the first 8 KiB of bank 0 cannot be erased or changed.

Status is read at the address being programmed or erased:

| Console bit | Flash bit | Meaning |
|---|---|---|
| 3 | DQ7 | Erase: 0 while busy, 1 when done |
| 7 | DQ5 | Failure |
| 12 | DQ3 | Treated as failure by the firmware's own update path |

A programmed word is complete when it reads back as written. The host firmware waits up to about
100 µs for one word. The flash part and its erase and program times are not published
([U-3767](../../unknowns/U-3767-jag-skunkboard-flash-part.md)).

### Flash commands, revision 1

Each command goes to any address in the target sector (claim 11).

| Operation | Sequence |
|---|---|
| Clear status | `$8500` |
| Unlock a sector | `$8180`, `$8508` |
| Erase a sector | `$8080`, `$8508` |
| Program a word | `$8100` or `$8400`, then data |
| Read status | `$8580` |
| Read array | `$D599` |

Status bit 3 is 1 when ready. Bits 4, 7, 10 and 12 are lock, erase, program and voltage errors.

### Board firmware

The board does nothing useful without its own firmware in the first 8 KiB of flash. It is published
by its authors. TopEmu asks the user for it like any other firmware and identifies it by hash.

| Version | Size | SHA-1 of the published 8 KiB image |
|---|---|---|
| 2.0.5 | 8 KiB | `ad090719a1dc9284a56170ddc7c235b8bbd10e37` |
| 3.0.1 | 8 KiB | `0218b1fff9099a4c602383d8884d50ac793d967e` |
| 3.0.2 | 8 KiB | `322162663c4f2e992d30680f2eb45fa479815c9d` |
| 4.0.0 | 8 KiB | `e61c16479c09565b0134d072457fc53ddd8f41ca` |

A dump of a real board can have another hash, since each board carries its own serial number.
Version 4.0.0 is published only as a binary
([U-3769](../../unknowns/U-3769-jag-skunkboard-firmware-4.md)).

What a program can rely on (claim 18):

| Address | Content |
|---|---|
| `$800400` | `$02020202`: 16-bit ROM |
| `$800404` | `$800810`: firmware entry |
| `$800408` | 3: no logo, and the CD BIOS calls the cartridge as a subroutine |
| `$800800` | Firmware version, BCD |
| `$800804` | Entry of the flash writer, in DRAM |
| `$800808` | Serial number |

Start-up: the firmware copies itself to `$1400` in DRAM. If `$2400` holds `$12345678` (a CD unit
started it) and button C is held, it returns to the CD BIOS. Otherwise it writes `$187B` to MEMCON1,
runs the reset sequence, locks sector 0 and shows a green screen.

Unless button A is held, it then looks in bank 1 for the four characters `LION` at `$BFFFF0` and
starts the program at the address in `$BFFFF4`. Without them it waits for an upload or a button: Up
starts bank 0 at `$802000`, A with Up starts bank 0 in 6 MiB mode, and Down starts bank 1.

A started program is called as a subroutine and may return to the waiting loop. The firmware refuses
to start flash that matches a built-in list of signatures. That check is the firmware's own and
needs nothing from the board model.

### Upload protocol

Two buffers sit in controller RAM at `$1800` and `$2800`. The host fills a buffer; the firmware
empties it (claim 12).

| Offset | Content |
|---|---|
| +`$000` | Data, up to 4064 bytes |
| +`$FE0` | Load address, long |
| +`$FE4` | Start address, long; −1 if more blocks follow; −2 to return to the waiting loop (flash writer only) |
| +`$FE8` | Address of the buffer that comes next |
| +`$FEA` | Length in bytes, and the state of the buffer |

Values are in console order. The host sends the two bytes of each word exchanged.

| Word at +`$FEA` | Meaning |
|---|---|
| `$FFxx` | Free. The low byte may arrive first, so only the high byte is tested |
| `$0000` in both | Program started, or flash erase in progress |
| `$8888` in both | Start refused |
| other | Block ready, this many bytes |

1. The firmware writes `$FFFF` to both states and waits on `$2800`. The first block goes there.
2. For each block it copies the length rounded up to a longword, sets the state to `$FFFF` and moves
   to the next buffer.
3. When the start address is not −1, it checks the signatures, sets both states to `$0000`, selects
   the bank and calls the address. The top four bits select the bank: 1 for bank 1, 7 for 6 MiB
   mode, anything else for bank 0.

Before the first upload the buffer at `$2800` holds, for the host to read: `$FA57`, `$F00D`, the
version and the serial number, each long with its low word first.

The host tool accepts load addresses from `$2801` to `$1FFFFF` for DRAM (claim 13).

**Flash upload.** The host first uploads a small program at `$4100`. It leaves the number of sectors
to erase minus one at `$3FF0`, a copy with the low word inverted at `$3FF4`, and jumps through the
vector at `$800804`. Bit 30 of the number selects bank 1. Bit 31 asked revision 1 for slow writes.
The flash writer sets both states to `$0000`, erases, then sets them to `$FFFF` and takes blocks
as above, with load addresses in flash. The first 8 KiB of bank 0 are refused by the host tool.

### Console services

A started program can use the same buffers towards the host (claim 14). It waits for `$FFFF`, writes
up to 4064 bytes of text, then the length. A block that begins with `$FFFF` is a command:

| Second word | Service |
|---|---|
| 0 | None; used to synchronise |
| 1 | End the session |
| 2 | Read a line of text from the host, returned in the other buffer |
| 3, 4 | Open a file to write or to read; the name follows, ending in 0 |
| 5 | Write up to 4060 bytes to the file |
| 6 | Read a block, returned in the other buffer; length 0 on error |
| 7 | Close the file |

One file is open at a time, access is sequential and paths are removed from names. In 6 MiB mode a
program must leave that mode to use the buffers.

### USB side

An emulated upload can write the buffers directly and never needs USB. For reference: the device is
`04B4:7200`, and vendor control requests read and write controller memory. The host resets the
console by writing 2 and then 0 to controller register `$C028` (claim 15).

### Save memory

Published notes say that revision 5 has two serial EEPROM positions, with a chip select chosen by
two pins of the USB controller, and that revision 4 already had EEPROM lines. Nothing published states how the
two pins are driven at reset or what revisions 1 to 3 do on EEPROM accesses
([U-3768](../../unknowns/U-3768-jag-skunkboard-eeprom.md)).

## Claims, citations and confidence

| # | Claim | Citation | Confidence |
|---|-------|----------|------------|
| 1 | Revision 1 logic | \[1\] | `official` |
| 2 | Revisions 2 and 3: banks, 6 MiB mode, AMD commands | \[2\] lines 215–300, 1359–1380; \[3\] lines 134–144; \[4\] lines 35–44 | `official` for what the maker's software does |
| 3 | One decoded address line; windows | \[1\] lines 74–110 | `official` (revision 1) |
| 4 | Command decode | \[1\] lines 114–127 | `official` (revision 1) |
| 5 | Reset held at power-on and lifted during flash reads | \[1\] lines 69–70, 111–112; \[5\] lines 141–146 | `official` (revision 1) |
| 6 | The HPI address advances | \[2\] lines 910–942 | `official` for the use |
| 7 | Line permutations | \[6\] lines 1–33, 78–109 | `official` |
| 8 | Sector shape in the console map | derived from \[6\]; checked against \[2\] lines 1006–1036, 1168–1176 | inference, three agreeing checks |
| 9 | Small boot sectors in bank 0 only | \[2\] lines 994–1019 | `official` |
| 10 | Commands and status, revisions 2 and 3 | \[2\] lines 223–300, 745–760, 1048–1059, 1168–1187 | `official` |
| 11 | Commands and status, revision 1 | \[6\] lines 46–72 | `official` |
| 12 | Buffers, states, start-up and start of a program | \[2\] lines 595–643, 765–952, 1338–1425; \[5\] lines 45–60; \[4\] lines 8–44 | `official` |
| 13 | DRAM limits and buffer order | \[4\] lines 1034–1167 | `official` |
| 14 | Console services | \[5\] lines 64–86 | `official` |
| 15 | USB identity and console reset | \[4\] lines 607–640, 1338–1375 | `official` |
| 16 | Flash upload program | \[7\] lines 7–18; \[2\] lines 962–1165 | `official` |
| 17 | EEPROM positions | \[8\] lines 1–5, 35–41 | `official` |
| 18 | Header and vectors | \[2\] lines 263–270; \[5\] lines 115–122 | `official` |

## Divergences

- The published notes give the second unlock address as `$801C93`. The firmware uses `$801C94`, and
  only that address decodes to the flash's `$AAA`. `$801C94` wins.
- The protocol notes call a buffer 4096 bytes with a 10-byte footer; the footer fields span 12 bytes
  from +`$FE0`, and the host sends 4080 bytes. The offsets in the table above agree in the firmware
  and the host tool.
- A comment in the lock routine calls `$8180` "sector lockdown". On the revision 1 chip the same
  value starts an unlock. They are different command sets.

## Open questions

- Revisions 2 and 3 decode → [U-3765](../../unknowns/U-3765-jag-skunkboard-rev2-decode.md)
- HPI pointer details → [U-3766](../../unknowns/U-3766-jag-skunkboard-hpi-pointer.md)
- Flash part and timing → [U-3767](../../unknowns/U-3767-jag-skunkboard-flash-part.md)
- EEPROM on each revision → [U-3768](../../unknowns/U-3768-jag-skunkboard-eeprom.md)
- Firmware 4.0.0 → [U-3769](../../unknowns/U-3769-jag-skunkboard-firmware-4.md)

## Test expectations

All with synthetic flash images and 68000 code written for the test.

1. Mode and window table, including ignored flash writes in mode 1 and HPI reads in every mode.
2. HPI address set, then a run of reads and of writes; bit 14 never reaches the pointer.
3. The unlock addresses decode to flash `$555` and `$AAA`; the same data at other addresses does
   nothing.
4. Erase of one sector clears its four 16 KiB blocks and nothing else; the eight small sectors
   clear 8 KiB each.
5. Programming clears bits only; status shows busy and then the data; a lock survives everything
   except a flash reset.
6. Bank select and 6 MiB reads.
7. A block upload against a synthetic receiver that follows the protocol above.
8. Save and load in the middle of an erase, of continuous programming and of an HPI run.

## References

\[1\] `ref: tursilion/skunk_butcher@90b4e3a7698251d47fa10269df797c255ce19eeb:main.vhd`

\[2\] `ref: tursilion/skunk_bios@8c132eacdd85f400ff7e5a74dd73e8d98702893e:STARTUP.S`

\[3\] `ref: tursilion/skunk_jcp@eeded0ed2aee2fac3a3c19090539fe06c025d6cf:jcp/skunk.s`

\[4\] `ref:` same commit as \[3\]`:jcp/jcp.c`

\[5\] `ref:` same commit as \[2\]`:how it works.txt`

\[6\] `ref:` same commit as \[1\]`:flashmap.txt`

\[7\] `ref:` same commit as \[3\]`:jcp/flashstub.s`

\[8\] `ref: cubanismo/skunk_pcb@9548f63cd32ec370c9bd1728f6a8010e158b95ed:skunk_v5.txt`

\[9\] Firmware images: `cubanismo/bjlSkunkFlash@21fbe3a9748124332f968b544976bf552eeba3c7`
