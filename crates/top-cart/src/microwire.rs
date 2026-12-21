// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar cartridge media — 93Cxx Microwire serial EEPROM, image containers and load rules.
//!
//! # Used in
//!
//! Atari Jaguar cartridges and development uploads. The I²C parts of Mega Drive cartridges are a
//! different protocol and live in `eeprom`.
//!
//! # Overview
//!
//! A Jaguar cartridge saves to a three-wire serial EEPROM wired to Jerry strobes. The retail part is a
//! 93C46 in 16-bit organisation: 64 words, 128 bytes. The same command set covers the larger 93C56,
//! 93C66, 93C76 and 93C86. The chip model here takes pin events (select, clock, data in) and emulated
//! time, and returns data out.
//!
//! # Register / port map
//!
//! Jaguar wiring (16-bit accesses reach the strobe through the low byte). `consensus` \[1\]\[2\].
//!
//! ```text
//! Address  Access       Effect
//! $F15000  read, write  chip-select pulse: CS low then high, which ends the current command
//! $F14800  write        DI = bit 0, then one SK pulse
//! $F14800  read         one SK pulse with DI ignored
//! $F14000  read         bit 0 = DO (sampling does not clock)
//! ```
//!
//! Sizes, in 16-bit organisation. `official` \[4\]\[5\]\[6\]\[7\], `consensus` with \[3\].
//!
//! ```text
//! Part   Words  Bytes  Address bits clocked  Used bits
//! 93C46  64     128    6                     6
//! 93C56  128    256    8                     7 (top bit ignored)
//! 93C66  256    512    8                     8
//! 93C76  512    1024   10                    9 (top bit ignored)
//! 93C86  1024   2048   10                    10
//! ```
//!
//! Commands. Each is a 1 start bit, a 2-bit opcode, then the address field of the width above,
//! all most significant bit first.
//!
//! ```text
//! Opcode  Address field   Command  Data
//! 10      address         READ     16 bits out
//! 01      address         WRITE    16 bits in
//! 11      address         ERASE    none
//! 00      11 then any     EWEN     none
//! 00      00 then any     EWDS     none
//! 00      10 then any     ERAL     none
//! 00      01 then any     WRAL     16 bits in
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Start bit.** After a select pulse, clocks with DI = 0 are ignored. The first 1 starts a command.
//!    A select pulse at any point abandons an incomplete command with no effect. `official` \[4\], \[3\].
//! 2. **READ.** After the last address bit DO is 0 (dummy bit). Each following SK pulse presents the next
//!    data bit, D15 first. Sampling `$F14000` any number of times between pulses returns the same bit, so
//!    a controller poll inside an interrupt cannot steal data. After D0, DO reads 1 until a select pulse.
//!    Real Microchip parts instead continue with the next word. `single-source (Virtual Jaguar)` \[1\],
//!    `U-2877`.
//! 3. **Write protection.** The part powers on protected. WRITE, ERASE, ERAL and WRAL do nothing until
//!    EWEN, and EWDS protects again. A select pulse and a console reset keep the latch; only power-off
//!    clears it. `official` \[4\], `consensus` with \[3\]. Virtual Jaguar enables writes on every select
//!    pulse \[1\]; that divergence is not adopted, because the manufacturer documents the behaviour.
//! 4. **Commit.** WRITE and WRAL commit on the clock of the last data bit, ERASE and ERAL on the clock of
//!    the last address bit. WRITE erases the word itself; no prior ERASE is needed. ERASE and ERAL set
//!    words to `$FFFF`. `official` for the 93C (5 V) parts \[4\].
//! 5. **Busy.** A committed operation keeps DO = 0 until it completes in **emulated time**, then DO = 1.
//!    A select pulse does not stop it or hide the status. Start bits are ignored while busy. The times
//!    used are MAME's defaults: WRITE 1.75 ms, ERASE 1 ms, ERAL and WRAL 8 ms \[8\]. The 93C46 data sheet
//!    gives maxima of 2 ms (write and erase), 6 ms (ERAL) and 15 ms (WRAL), so MAME's ERAL figure is 2 ms
//!    over \[4\]. Virtual Jaguar reports busy for exactly one DO sample \[1\], which
//!    is not adopted: it depends on the poll count, not on time. `single-source (MAME)`, `U-2875`.
//! 6. **Idle.** Outside a read's data phase and a busy period DO reads 1.
//! 7. **State and saves.** A blank part is all `$FFFF`. The save file is the words in address order, big
//!    endian, exactly the part's size \[9\]. The savestate holds the words, the write latch, the command
//!    shifter and the remaining busy time. A console reset returns the command logic to idle.
//! 8. **Profiles.** The fitted part is a per-cartridge property looked up by the SHA-1 of the normalised
//!    image (copier header removed). Values: none, 93C46, 93C56, 93C66, 93C76, 93C86. **The default is
//!    93C46**, which both references fit to every cartridge \[1\]\[2\]. The exception table starts empty;
//!    rows need a cited source. `U-2874`.
//!
//! # Cartridge images and executables
//!
//! All header fields are big endian, offsets are file offsets. An explicit class chosen by the user wins
//! over everything below. Otherwise apply the copier-header strip (note 10), then take the **first**
//! matching row. A "marker" is `$04040404` at `$400`.
//!
//! ```text
//! #  Test                                              Class        Kind
//! 1  word 0 = $601B                                    ABS          executable
//! 2  word 0 = $0150                                    COFF         executable
//! 3  word 0 = $601A and "JAGR" at $1C                  JagServer    executable
//! 4  word 0 = $601A, sizes consistent (note 15)        DRI/PRG      executable
//! 5  extension .rom and no marker                      Alpine ROM   development cartridge image
//! 6  marker, or size a whole number of MiB,
//!    or extension .j64                                 cartridge    cartridge
//! 7  size + 8 KiB a whole number of MiB                Alpine ROM   development cartridge image
//! 8  anything else (.jag, .bin, no extension, ...)     raw binary   executable, needs a load address
//! ```
//!
//! So a `.jag` file is a cartridge when it matches row 6 and otherwise falls to rows 7 and 8. An exact-MiB
//! `.rom` without a marker is Alpine; with a marker it is a cartridge.
//!
//! 9. **Cartridge (row 6: raw, J64, JAG).** The bytes map at `$800000`. Unbanked image admission
//!    allows bytes through `$DFFEFF`. The board owns the full ROM1 select on the bare cart profile,
//!    including the final 256 bytes without Butch. Reject images above the admission bound. The long at
//!    `$404` is the entry address and the long at `$400` is the ROM configuration word used by the boot
//!    ROM. Booting goes through the boot ROM. Mirroring of 1, 2 and 4 MiB images belongs to the cartridge
//!    bus spec. `single-source (Virtual Jaguar)` \[9\], `consensus` on the load address \[10\].
//! 10. **Copier header.** Strip a leading 512 bytes only if `$04040404` is at file `$600`, the size is not
//!     a whole number of MiB, and either size − 512 is a whole number of MiB, or size − 512 is below 1 MiB
//!     and `$400` does not hold the marker. Hashing, profiles and classification see the stripped image.
//!     `single-source (Virtual Jaguar)` \[9\].
//! 11. **Alpine ROM.** A development-board image written into the cartridge window at `$802000`, with the
//!     first 8 KiB of the window set to `$FF`, and started at `$802000`. It is loaded as a sideload, not
//!     booted as a retail cartridge. An image linked for `$802000` that the table calls a cartridge is
//!     loaded as Alpine only when the user says so; the code is not inspected to guess. \[9\]
//! 12. **ABS.** Text size at `$02`, data size at `$06`, BSS size at `$0A`, load address at `$16`, payload
//!     (text then data) at `$24`. Entry is the load address. `consensus` \[9\]\[10\].
//! 13. **COFF.** Text size at `$18`, data size at `$1C`, BSS size at `$20`, entry at `$24`, text address at
//!     `$28`. Three 40-byte section headers start at `$30`, so text and data begin at `$A8` and load
//!     contiguously at the text address. Reject a file whose text section pointer at `$44` is not `$A8`.
//!     MAME reads the section header instead and enters at the text physical address \[10\].
//!     `single-source (Virtual Jaguar)` \[9\], `U-2879`.
//! 14. **`JagServer`.** Type word at `$20`, load address at `$22`, length at `$26`. Type 2: code at `$2A`,
//!     entry = load address. Type 3 and any other type: entry at `$2A`, code at `$2E` to the end.
//!     `consensus` on the offsets \[9\]\[10\]. For type 3, MAME enters at the load address;
//!     `single-source (Virtual Jaguar)` for the run field, `U-2879`.
//! 15. **DRI/PRG.** `$1C`-byte header: text, data, BSS and symbol sizes at `$02`, `$06`, `$0A`, `$0E`,
//!     absolute flag word at `$1A`. Consistent means text non-zero, BSS at most 2 MiB, and header + text +
//!     data + symbols within the file. Load text and data at the user's address, default `$4000`, entry at
//!     that address. If the flag is 0, a relocation table follows the symbols: a long offset of the first
//!     fixup (0 = none), then bytes: 0 ends, 1 skips 254 bytes, other values advance that far and fix. Each
//!     fixup adds the load address to the long at that offset. `single-source (Virtual Jaguar)` \[9\].
//! 16. **Raw binary.** Copied to the user's load address (default `$4000`, the usual upload base) and
//!     entered there. Virtual Jaguar guesses the address from the code; this project does not guess.
//! 17. **Sideload (development).** An executable is not a cartridge. Every copy and its BSS must fit in
//!     DRAM `$000000..$1FFFFF` (Alpine: in the cartridge window), else the load fails and changes nothing.
//!     BSS is zeroed. The 68000 starts in supervisor mode at the entry address with the stack pointer at
//!     `$200000`. `single-source (Virtual Jaguar)` \[9\]\[11\]; the rest of the machine state at entry
//!     (video setup the boot ROM leaves) is `U-2878`. ADR-0035 requires the console firmware
//!     to reach the developer-ready boundary first. A console reset re-arms the sideload for that boundary. No
//!     cartridge EEPROM is attached unless the user picks one.
//!
//! # Test vectors
//!
//! - 93C46: EWEN, WRITE `$05` = `$A5C3`, wait 2 ms, READ `$05`: DO 0, then `$A5C3` MSB first.
//! - WRITE without EWEN leaves the word `$FFFF`.
//! - Sampling DO ten times between two clocks returns one value and does not advance.
//! - 93C56: address `$80` reads word 0.
//! - A 1 MiB + 512 image with the marker at `$600` hashes as its last 1 MiB.
//!
//! # Known unknowns
//!
//! - `U-2874` — which cartridges carry a larger EEPROM or none.
//! - `U-2875` — the fitted part's real program and erase times.
//! - `U-2877` — DO after the sixteenth data bit on retail parts.
//! - `U-2878` — machine state at executable entry.
//! - `U-2879` — container variants the references read differently.
//!
//! # References
//!
//! `VJ` is [Virtual Jaguar libretro v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e).
//! `MAME` is [`492ba87b`](https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270).
//!
//! \[1\] `VJ`, `src/jerry/eeprom.c:99-150`, `:170-410`.
//!
//! \[2\] `MAME`, `src/mame/atari/jaguar.cpp:1088-1117`, `:1742`.
//!
//! \[3\] `MAME`, `src/devices/machine/eepromser.cpp` (command table and state machine), `:1147-1152`.
//!
//! \[4\] Microchip, *93AA46A/B/C, 93LC46A/B/C, 93C46A/B/C*, DS20001749K,
//! <https://ww1.microchip.com/downloads/en/DeviceDoc/20001749K.pdf>.
//!
//! \[5\] Microchip, 93xx56 data sheet, DS21794G,
//! <https://ww1.microchip.com/downloads/en/DeviceDoc/21794G.pdf>.
//!
//! \[6\] Microchip, 93xx66 data sheet, DS21795E,
//! <https://ww1.microchip.com/downloads/en/DeviceDoc/21795E.pdf>.
//!
//! \[7\] Microchip, 93xx76/86 data sheet, DS21796M,
//! <https://ww1.microchip.com/downloads/en/DeviceDoc/21796M.pdf>.
//!
//! \[8\] `MAME`, `src/devices/machine/eeprom.cpp:42-45`.
//!
//! \[9\] `VJ`, `src/core/file.c:25-86`, `:355-540`, `:568-860`; `libretro.c:253-272`.
//!
//! \[10\] `MAME`, `src/mame/atari/jaguar.cpp`, `quickload_cb` and `cart_load`.
//!
//! \[11\] `VJ`, `src/core/jaguar.c:163-202`, `:1503-1665`.
