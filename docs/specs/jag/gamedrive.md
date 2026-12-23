<!-- SPDX-License-Identifier: MPL-2.0 -->
This spec is a staging document for #797. It moves into the header of the module that implements the
board, in the later pull request that adds it, and this file is then removed.

# Spec — jag/cart: Jaguar GameDrive cartridge

Behaviour spec written under the two-stage clean-room pipeline
([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)). It describes the interface that programs written for
the GameDrive use.

- System / chip: `jag` / cartridge slot
- Status: draft
- Provenance: the author read the maker's published bindings and host tool, an independent host tool,
  and one emulator's GameDrive code and notes. Whoever implements the board works from this spec and
  not from those sources.

## Behaviour

### Hardware

The GameDrive is a cartridge with 16 MiB of SDRAM, a memory card, a USB port, a microcontroller and
an ASIC. A program sees cartridge memory in six 1 MiB pages, and a serial link to the
microcontroller through two registers (claims 1 and 2).

### The GDBIOS layer

A program does not talk to the hardware directly, except for two requests on the serial link. It
asks the cartridge for a block of 68000 code, the GDBIOS, stores it in a 4 KiB longword-aligned block
of its own DRAM, and calls that code for everything else. **The code comes from the cartridge
firmware and is not published.** What it writes to the hardware is therefore unknown
([U-3772](../../unknowns/U-3772-jag-gamedrive-paging-registers.md)).

This splits an implementation in two:

- The registers, the serial link and the page map are the board.
- The GDBIOS block is firmware. Either the user supplies one, or TopEmu serves its own small block
  that offers the published functions. The second is a substitute, not the hardware, and needs an
  entry in [HACKS.md](../../process/HACKS.md).

### Registers

Both registers are in Jerry's second general-purpose I/O range (claim 2).

| Address | Bit | Read | Write |
|---|---|---|---|
| `$F16002` | 0 | not documented | Selects the microcontroller |
| | 3 | Handshake line | not documented |
| | 4 | not documented | Packet request |
| | 5 | A received byte waits in the latch | not documented |
| | 15 | An exchange is in progress | not documented |
| `$F16004` | 7–0 | Received byte | Byte to send; the write starts the exchange |

The published code writes and reads both as words, and reads the received byte at `$F16005`. It
writes 0 to `$F16002` to end a packet. Other bits, reset values, byte writes and access by the GPU or DSP are open
([U-3773](../../unknowns/U-3773-jag-gamedrive-link-registers.md)).

### Byte and word exchange

Every exchange sends one byte and receives one byte. The program writes the byte to `$F16004`, waits
until bit 15 of `$F16002` is 0, and reads the received byte. A 16-bit value takes two exchanges. It
is received high byte first. The published code writes the whole word and then the word with its
upper half replaced by the received byte, so if the ASIC takes the low byte of each write, the low byte is
sent first and the high byte second. That the ASIC takes the low byte is an inference (claim 4).

### Packets

"Handshake" below means: wait until bit 3 is 0, write `$0011` to `$F16002`, wait until bit 3 is 1.

1. Write `$0010`: ask for a packet.
2. Handshake.
3. Send the command word, then a word with the size of the parameters.
4. Write `$0010`: the request is complete.
5. Handshake, then read the response.
6. Write `$0000`: end of packet.

The program has no timeout. Without a GameDrive the second half of the first handshake never
completes and the program hangs (claim 3).

| Command | Response |
|---|---|
| 12 | A longword: firmware version in the high word, ASIC version in the low word, both BCD |
| `$80` | One word with the size of the GDBIOS block. `$0010` ends that part. The block follows in parts of at most 512 bytes, each after a handshake and ended with `$0010` |

Both published commands have no parameters. The program first discards any byte left in the receive
latch before command `$80`. It accepts firmware 1.11 (`$0111`) or later and a GDBIOS version of at least
`$0100`. No other command is published
([U-3774](../../unknowns/U-3774-jag-gamedrive-link-commands.md)).

### GDBIOS block

| Offset | Content |
|---|---|
| +0 | Version, BCD |
| +2 | Highest function number |
| +4 × N | Entry of function N, starting at 1 |

A caller compares the function number with +2, puts the block address in A6 and calls the entry.
D0, D1, A0 and A1 can change; other registers are preserved. A result is in D0 (claims 5 and 6).

| N | Function | Input | Result |
|---|---|---|---|
| 1 | Initialise; called once after the block is loaded | none | none |
| 2 | Install the GPU read handler | A0: 224-byte block in GPU RAM; D0: 0 preserves registers, 1 is faster | none |
| 3 | GDBIOS version | none | BCD word |
| 4 | Enable writes to the cartridge area | D0: 0 or 1 | none |
| 5 | Set one page | D0: page in the high word, bank in the low word | none |
| 6 | Set all pages | D0: one bank per nibble, page 0 in the lowest | none |
| 7, 8 | Serial number of the cartridge or of the card | A0: 16-byte buffer | 0 if successful |
| 9 | Card present | none | 0 or 1 |
| 10 | Open a file | A0: name; D0: mode | Handle, or negative |
| 11 | Close a file | D0: handle | 0, or negative |
| 12 | Seek | D0: origin (0 start, 1 current, 2 end) in the high word, handle in the low; D1: offset | 0, or negative |
| 13 | Read | D0: method (0 CPU, 1 GPU, 2 GPU in the background) in the high word, handle in the low; A0: buffer; D1: size | 0, or negative |
| 14 | Write | D0: handle; A0: buffer; D1: size | 0, or negative |
| 15, 16 | Position; size | D0: handle | Value, or −1 |
| 17 | Position of a background read | none | Position |
| 18 | Wait for the end of a background read | none | none |
| 19 | Background read active | none | Whether one is in progress; the values are not stated |
| 20 | File information | A0: name; A1: buffer; D0: 1 adds the long name | Not negative if successful |
| 21–23 | Open, read and close a directory | A0: name, then D0: handle; for the read, A0: buffer and D0 high word: 1 adds the long name | As for files |
| 24 | Reset the console | D0: 0 normal, 1 to the menu, 2 to the debug stub | A word; its meaning is not stated |
| 25 | Set the LED | D0: state | A word; its meaning is not stated |
| 26 | Send text to the USB serial port | A0: string | none |

Open modes: 1 read and 2 write, combined with one of 0 (must exist), 4 (must be new), 8 (always
create), `$10` (create if missing) or `$30` (append).

File information is 22 bytes: size (long), date (word), time (word), attributes (byte) and a
13-byte short name. The long form adds 256 bytes of long name. The published comments on the date and time words do not match their field names
([U-3775](../../unknowns/U-3775-jag-gamedrive-file-semantics.md)).

The GPU read handler uses the interrupt that Jerry forwards for its external input. It stores 32 bytes
per interrupt, so it can write past the requested size up to a multiple of 32 (claim 7).

### Pages

| Page | Console range |
|---|---|
| 0 to 5 | `$800000`, `$900000`, `$A00000`, `$B00000`, `$C00000`, `$D00000`, 1 MiB each |

Each page shows one of 16 banks of 1 MiB. Several pages can show the same bank. Function 6 ignores
bits above the sixth nibble (claim 1).

The map after reset is not published. A cartridge image of up to 6 MiB can only boot if page 0 shows
its first bank, and the simplest map that fits is page N on bank N. Whether function 4 covers all
pages or some is not published either. Both are in U-3772.

### Host tool and upload

The host sends commands over USB to the cartridge, not to the console (claims 8 and 9).

| Command | Effect | Needs the debug stub |
|---|---|---|
| Reset | To the menu, to the debug stub, or to the loaded ROM | no |
| Write a file | Copies a file to the memory card | no |
| Upload | Writes data to `$2000–$1FFFFF` or to cartridge memory from `$800000`, and can start it | yes |
| Execute | Calls an address, or restarts the console through its normal boot | yes |
| EEPROM | Selects a file on the card as save memory of 128, 256/512 or 1024/2048 bytes | yes |

The tool takes ABS, COFF, JagServer and ROM files and reads the load and start addresses from them.

The debug stub is console code that the cartridge supplies. How it receives data and what state it
leaves for the program are not published
([U-3776](../../unknowns/U-3776-jag-gamedrive-debug-stub.md)). An emulated upload does not need it:
the development sideload of TopEmu already places the same files in DRAM.

USB details, for reference: device `03EB:800E`; commands go in vendor control requests to interface 0
and data on bulk endpoint 2. An address of `$FFFFFFFF` in the execute command means "restart".

### Save memory

A loaded game sees an ordinary cartridge EEPROM in one of three sizes. How the cartridge serves it
is not published ([U-3777](../../unknowns/U-3777-jag-gamedrive-eeprom.md)).

## Claims, citations and confidence

| # | Claim | Citation | Confidence |
|---|-------|----------|------------|
| 1 | 16 MiB, six pages, 16 banks | \[1\] lines 566–596 | `official` |
| 2 | Registers and named bits | \[1\] lines 37–45, 160–163, 198–208 | `official` for the use |
| 3 | Packet order, handshake, no timeout | \[1\] lines 82–208 | `official` |
| 4 | Byte order of an exchange | \[1\] lines 198–208 | `official` received, inference sent |
| 5 | Block layout and call rule | \[1\] lines 49–60, 171–179 | `official` |
| 6 | Functions, registers, results | \[1\] lines 6–31, 271–596; \[2\] lines 6–70; \[3\] lines 1–10 | `official` |
| 7 | GPU read handler | \[3\] lines 12–23 | `official` |
| 8 | Host commands and stub | \[4\] lines 6–49; \[5\] lines 10–75, 255–356 | `official` |
| 9 | USB identity | \[5\] lines 80–100; \[6\] lines 36–41 | `official`, and the vendor and product numbers `single-source` |

## Divergences

- \[1\] and \[2\] give function 4 a word of "flags" without saying which bits count. The
  table lists 0 and 1.
- \[2\] describes the date word as hour, minute and second, and the time word as year, month and
  day. The field names say the reverse.
- \[4\] gives the DRAM range from `$2000`. The Skunkboard host tool starts above `$2800`. They are
  different loaders.
- **Virtual Jaguar** \[7\], `single-source`: starts with page N on bank N, treats write enable as
  global, answers at once with no busy time, turns the board on by itself for images larger than the
  cartridge window, and serves its own GDBIOS block, whose functions use a private register at
  `$F16006`. That register is its invention and not evidence about the board.

## Open questions

- Page and write-enable registers, map after reset →
  [U-3772](../../unknowns/U-3772-jag-gamedrive-paging-registers.md)
- Link register details → [U-3773](../../unknowns/U-3773-jag-gamedrive-link-registers.md)
- Other commands and response times → [U-3774](../../unknowns/U-3774-jag-gamedrive-link-commands.md)
- File errors and formats → [U-3775](../../unknowns/U-3775-jag-gamedrive-file-semantics.md)
- Debug stub → [U-3776](../../unknowns/U-3776-jag-gamedrive-debug-stub.md)
- EEPROM → [U-3777](../../unknowns/U-3777-jag-gamedrive-eeprom.md)

## Test expectations

All with synthetic images and 68000 code written for the test.

1. A version request returns the configured firmware and ASIC versions.
2. A block request returns a synthetic block of a size that is not a multiple of 512.
3. Every step of a packet out of order leaves the handshake line in a stable, documented state.
4. Without the board the same program waits for ever.
5. Page selection: a 16 MiB image with a different mark in each bank, read through all six pages,
   by the 68000, the GPU and the blitter.
6. Writes to the cartridge area are ignored until enabled, and the original image is never changed.
7. Save and load in the middle of a packet and with pages changed.

## References

\[1\] `ref: RetroHQ/JagGD@8b00d9e219f926b55b8e8f09adebefe82c47e594:gdbios_bindings.s`

\[2\] `ref:` same commit`:gdbios.h`

\[3\] `ref:` same commit`:README.md`

\[4\] `ref: RetroHQ/JagGDCmd@73c677e5570f7ef8644b9737d287ba5789660da9:README.md`

\[5\] `ref:` same commit as \[4\]`:JagGDUSBDevice.cpp`

\[6\] `ref: cubanismo/open_jaggd@4640cd297d6622c3c332bdb9d4f1dc6e93de91b1:jaggd.c`

\[7\] `ref: libretro/virtualjaguar-libretro@128e158ea460cdf0ff76b1341b7ff12f1bc6c78e:src/core/jaggd.c`
and `ref:` same commit`:docs/jgd-interface-notes.md:197-234,296-345`
