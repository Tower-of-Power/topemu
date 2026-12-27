// SPDX-License-Identifier: MPL-2.0
//! # Magnavox Odyssey² / Philips Videopac board
//!
//! **Models:** Magnavox Odyssey² (North America), Philips Videopac G7000
//! and Philips C52 (Europe), Philips Odyssey (Brazil). See [`plus`] for the Videopac+
//! G7400 and Brandt Jopac JO7400 variants with separate clocks.
//!
//! ## Overview
//!
//! An Intel 8048 with the firmware in its mask ROM, an Intel 8244 (NTSC)
//! or 8245 (PAL) for picture and sound, 128 bytes of external RAM, a
//! 48-key membrane keyboard, two joysticks and one cartridge slot that is
//! also the expansion port. The processor's port 1 selects what its
//! external data accesses reach and which cartridge bank is fetched; port
//! 2 scans the keyboard. (Single-source \[1], corroborated \[2].)
//!
//! One crystal clocks the processor and the video chip:
//!
//! | | NTSC (Odyssey², Brazil) | PAL (G7000) |
//! |---|---|---|
//! | Crystal | 7.159090 MHz (315/44 MHz) | 17.734475 MHz |
//! | Processor oscillator | crystal × 3/4 | crystal ÷ 3 |
//! | Video chip clock | crystal ÷ 2 | crystal ÷ 5 |
//! | Machine cycle | 10 video clocks | 9 video clocks |
//! | Scan line | 227.5 video clocks = 22.75 cycles | 228 video clocks = 25.33 cycles |
//! | Frame | 263 lines | 313 lines |
//!
//! (Dividers single-source \[2] and the same in the reference \[4]; lines
//! from the video chip's header; machine cycle from the 8048's fixed 15
//! oscillator periods.) The C52 is a PAL board with a 17.812 MHz crystal
//! (reference \[4]). The family time grid is 3 ticks per crystal period on
//! NTSC and 2 on PAL, which makes every edge an integer, half dots of the
//! video chip included (plan decision D4). See [`profile::Clock`].
//!
//! ## Address decode and port wiring
//!
//! Program memory: `$000–$3FF` is the firmware inside the 8048;
//! `$400–$FFF` is fetched from the cartridge with A0–A9 and A11 (A10 is
//! on the connector and standard boards ignore it).
//!
//! ```text
//! Port 1 (outputs)
//!   b0  cartridge bank select, low bit       b1  cartridge bank select, high bit
//!   b2  keyboard scan enable, active low     b3  video chip enable, active low
//!   b4  external RAM enable, active low      b5  not connected (second video chip on the G7400)
//!   b6  copy mode                            b7  luminance
//!
//! Port 2
//!   b0-b2  keyboard row select (out); values 0 and 1 also put a joystick on the bus
//!   b3     unused for scanning
//!   b4     in: 0 = a key of the selected row is down
//!   b5-b7  in: 7 minus the column number of that key
//!   b0-b3 carry program address bits 8-11 during every cartridge fetch
//!
//! External data access (MOVX), by port 1
//!   b3=0 b4=1        video chip registers $00-$FF
//!   b3=1 b4=0        external RAM $00-$7F; writes to $80-$FF reach add-ons
//!   b3=0 b4=0 b6=1   copy mode: reads from RAM, writes to the video chip
//!   b3=1 b4=1        nothing selected; INS A,BUS reads the selected joystick
//!
//! T0   cartridge connector pin 1 (the Voice's load request)
//! T1   video chip blanking output       INT  video chip interrupt output
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Keyboard and joysticks need the firmware.** Port 2 bits 0–3 are
//!    the row select and also the high program address during an
//!    external fetch, and the joysticks are read from the data bus, so
//!    only code running from the internal ROM can read either.
//!    (Single-source \[1], consistent with the MCS-48 manual.)
//! 2. **Keyboard matrix.** 6 rows of 8 keys; the key code is
//!    `row × 8 + column`. RESET is wired to the processor's reset pin.
//!    (Single-source \[1] appendix A.) The encoder is a priority encoder
//!    with active-low outputs: port 2 bits 5–7 carry 7 minus the column,
//!    bit 5 lowest, and the highest column wins when several keys of the
//!    row are down. (Reference \[4], which names a 74148; U-4193.)
//! 3. **Joysticks.** Bits 0–4 are up, right, down, left and the button,
//!    low when pressed. Row select 0 puts the left joystick on the bus
//!    and 1 the right one (reference \[4]; \[1] §1.2 and §5 contradict
//!    each other). Titles do not agree on which one player 1 holds, so
//!    the host needs a quick swap (U-4193).
//! 4. **Copy mode.** Port 1 b6 disables video chip reads, RAM writes and
//!    the cartridge write strobe \[2]; with b3 and b4 low, reads come
//!    from RAM and writes go to the video chip \[1]. With b3 and b4 low
//!    and b6 low both devices answer a read and the result is the AND of
//!    the two bytes (reference \[4], U-4192).
//! 5. **External RAM.** 128 bytes at `$00–$7F`, deselected by A7. An
//!    address nobody drives reads `$FF` (reference \[4], U-4192).
//! 6. **Standard cartridges.** A bank holds 2 KiB: processor addresses
//!    `$400–$7FF` read bank offset `$000–$3FF` and `$800–$BFF` (and its
//!    mirror `$C00–$FFF`) read `$400–$7FF`. Port 1 b0 and b1 select one
//!    of up to four banks; all port lines are high after reset, so the
//!    console starts in the highest bank. (Corroborated \[1]\[2].) Boards
//!    that decode A10 hold 3 KiB per bank; a dump of the 16 KiB part
//!    keeps an unused KiB before each bank. Bank n is at offset
//!    `n × bank size` of a dump, and a dump with fewer banks ignores the
//!    upper select bits. (Reference \[4], U-4194.)
//! 7. **Luminance.** Clearing port 1 b7 makes the dark background and
//!    grid colours bright. (Single-source \[2].)
//! 8. **The Brazilian Philips Odyssey** is modelled as the North
//!    American board with its own model value until its crystal, video
//!    chip marking and firmware are documented (U-4180, plan decision
//!    D9).
//! 9. **Data-readable board.** One 4 KiB ROM whose last 3 KiB are the
//!    program at `$400–$FFF`. While port 1 b1 is high it also answers
//!    external data reads, with port 2 bits 0–3 as the high address. The
//!    other devices on the bus still answer, as in note 4. (Reference
//!    \[4], corroborated \[2].)
//! 10. **Latched boards.** 2 KiB banks as in note 6, numbered by a latch
//!     that takes the byte of an external write to `$80–$FF` with port 1
//!     b4 and b6 low. Port 1 b0 low applies the latch; high, the board
//!     shows its last bank, which is where the console starts. The 12 KiB
//!     board has a 4 KiB and an 8 KiB part: banks 0 and 1 are the first
//!     part, and banks 2 to 7 are the whole dump. (Reference \[4],
//!     corroborated \[2]; the power-on value of the latch is 0 there,
//!     and no title can see it. U-4194.)
//! 11. **The Voice** sits in the cartridge slot and has a slot of its own.
//!     An external write to `$80–$FF` with port 1 b4 and b6 low reaches it.
//!     Data b5 low holds its SP0256B in reset; high, address bits 0–6
//!     start a phrase, unless the write is the one that ends the reset. T0
//!     is low while the chip can take a phrase. (Single-source \[1],
//!     details from the reference \[4].) The speech ROMs share one serial
//!     address space: the 2 KiB inside the chip at `$1000`, the module's
//!     16 KiB at `$4000` and those of a cartridge at `$8000`; the rest
//!     reads zero. The phrases of the inner ROM choose the others by their
//!     own jumps, so the bank writes of \[1] need no logic here. The
//!     cartridge behind the module gets the program bus and port 1 b0 and
//!     b1, but no external reads or writes: boards that need those do not
//!     work there. The crystal is 3.12 MHz. (Reference \[4], U-4196.)
//! 12. **The C7010 chess module** sits in the cartridge slot with a 2 KiB
//!     console ROM (`Board::Standard`), an 8 KiB ROM and 2 KiB of RAM for
//!     its own NSC800 processor run at 4.433619 MHz (MAME's CPU clock;
//!     divider open in U-4197), and two 8-bit communication latches. Port 1
//!     b1 low holds the NSC800 in reset. With port 1 b0 and b4 low, a
//!     console read with address bits 7 and 5 set reads the
//!     module-to-console latch, and a write with address bit 7 set (and
//!     port 1 b6 low) writes the console-to-module latch.
//!     (Reference \[4], U-4197.)
//!
//! ## Known unknowns
//!
//! - U-4180 — Brazilian Philips Odyssey: crystal, video chip, firmware.
//! - U-4181 — how the NTSC board derives 3/4 of the crystal for the 8048.
//! - U-4192 — reads that nobody or two devices answer.
//! - U-4193 — which joystick is player 1; several keys at once.
//! - U-4194 — dump layouts of cartridges and the boards with a latch.
//! - U-4196 — The Voice: crystal, serial ROM part and level.
//! - U-4197 — C7010 chess module: schematic confirmation of clock, map,
//!   latches and handshake.
//!
//! ## References
//!
//! 1. Daniel Boris, *Odyssey 2 Technical Specs* V1.1, 1998
//!    (<https://atarihq.com/danb/files/o2doc.pdf>), §1 to §5 and
//!    appendix A.
//! 2. Soeren Gust, *Videopac G7000 / Odyssey² for homebrew developers*,
//!    hardware page, PAL/NTSC page, chapter 10 and tricks page, archived
//!    at
//!    <http://web.archive.org/web/20131105063118/http://soeren.informationstheater.de/g7000/hardware.html>.
//! 3. Tower of Power, `docs/research/odyssey2/README.md` §1, §2.2, §2.5
//!    and §2.6, and `docs/research/odyssey2/plan.md` (decisions D4, D8,
//!    D9).
//! 4. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!    `src/mame/philips/odyssey2.cpp:36-53` (crystals), `:355-450` (ports
//!    and external accesses), `:700-906` (machine configurations),
//!    `:908-932` (firmware identities); `src/devices/video/i8244.cpp:105-109`
//!    (character ROM identity); `src/devices/bus/odyssey2/rom.cpp`,
//!    `ktaa.cpp`, `4in1.cpp` and `rally.cpp` (cartridge boards);
//!    `voice.cpp` (The Voice); `chess.cpp` (C7010 chess module);
//!    `hash/videopac.xml` (dump lengths per board, The Voice speech ROM
//!    identities, and the C7010 chess module identities). Read for
//!    behaviour; no code was taken.
#![no_std]
#![forbid(unsafe_code)]

pub mod cartridge;
pub mod chess;
pub mod controls;
pub mod plus;
pub mod ports;
pub mod profile;
pub mod voice;

#[cfg(test)]
mod tests;

/// The family machine tag for chunked state files.
pub const MACHINE_TAG: [u8; 4] = *b"ODY2";

/// Bytes of the firmware inside the 8048.
pub const FIRMWARE_LEN: usize = 1024;
/// Bytes of external RAM (note 5).
pub const EXTERNAL_RAM_LEN: usize = 128;
/// First program address fetched from the cartridge.
pub const CARTRIDGE_BASE: u16 = 0x400;
