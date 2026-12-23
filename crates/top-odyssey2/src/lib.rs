// SPDX-License-Identifier: MPL-2.0
//! # Magnavox Odyssey² / Philips Videopac board
//!
//! **Models:** Magnavox Odyssey² (North America), Philips Videopac G7000
//! and Philips C52 (Europe), Philips Odyssey (Brazil). The Videopac+
//! G7400 is a later board variant (plan milestone M3).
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
//! | | NTSC (Odyssey², Brazil) | PAL (G7000, C52) |
//! |---|---|---|
//! | Crystal | 7.159090 MHz (315/44 MHz) | 17.734475 MHz |
//! | Processor oscillator | crystal × 3/4 | crystal ÷ 3 |
//! | Video chip clock | crystal ÷ 2 | crystal ÷ 5 |
//! | Machine cycle | 10 video clocks | 9 video clocks |
//! | Scan line | 228 video clocks = 22.8 cycles | 228 video clocks = 25.33 cycles |
//!
//! (Single-source \[2]; machine cycle from the 8048's fixed 15
//! oscillator periods.) The family time grid is 3 ticks per crystal
//! period on NTSC and 1 tick per crystal period on PAL, which makes every
//! edge an integer (plan decision D4). See [`profile::Clock`].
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
//!   b5-b7  in: column number of that key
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
//!    (Single-source \[1] appendix A.) With several keys down in one row
//!    the encoder's choice is not documented, and neither is which of
//!    bits 5–7 is the low bit of the column number (U-4193); this crate
//!    reports the lowest column, with bit 5 as the low bit.
//! 3. **Joysticks.** Bits 0–4 are up, right, down, left and the button,
//!    low when pressed (the polarity is inferred). Row select 1 puts the
//!    first joystick on the bus and 0 the second, by \[1] §1.2; §5 of the
//!    same document differs (U-4193).
//! 4. **Copy mode.** Port 1 b6 disables video chip reads, RAM writes and
//!    the cartridge write strobe \[2]; with b3 and b4 low, reads come
//!    from RAM and writes go to the video chip \[1]. With b3 and b4 low
//!    and b6 low both devices are selected and what a read returns is
//!    U-4192.
//! 5. **External RAM.** 128 bytes at `$00–$7F`. What the base console
//!    returns for `$80–$FF` is U-4192; this crate reports those
//!    addresses as not driven by the RAM.
//! 6. **Standard cartridges.** A bank holds 2 KiB: processor addresses
//!    `$400–$7FF` read bank offset `$000–$3FF` and `$800–$BFF` (and its
//!    mirror `$C00–$FFF`) read `$400–$7FF`. Port 1 b0 and b1 select one
//!    of up to four banks; all port lines are high after reset, so the
//!    console starts in the highest bank. (Corroborated \[1]\[2].) Boards
//!    that decode A10 hold 3 KiB per bank. The order of the banks inside
//!    a dump file is U-4194; this crate takes bank n at offset
//!    `n × bank size`.
//! 7. **Luminance.** Clearing port 1 b7 makes the dark background and
//!    grid colours bright. (Single-source \[2].)
//! 8. **The Brazilian Philips Odyssey** is modelled as the North
//!    American board with its own model value until its crystal, video
//!    chip marking and firmware are documented (U-4180, plan decision
//!    D9).
//!
//! ## Known unknowns
//!
//! - U-4180 — Brazilian Philips Odyssey: crystal, video chip, firmware.
//! - U-4181 — how the NTSC board derives 3/4 of the crystal for the 8048.
//! - U-4192 — external RAM above `$7F`, and RAM and video chip selected
//!   together.
//! - U-4193 — joystick select values and the keyboard encoder's output.
//! - U-4194 — dump layouts of cartridges and the boards with a latch.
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
#![no_std]
#![forbid(unsafe_code)]

pub mod cartridge;
pub mod controls;
pub mod ports;
pub mod profile;

/// The family machine tag for chunked state files.
pub const MACHINE_TAG: [u8; 4] = *b"ODY2";

/// Bytes of the firmware inside the 8048.
pub const FIRMWARE_LEN: usize = 1024;
/// Bytes of external RAM (note 5).
pub const EXTERNAL_RAM_LEN: usize = 128;
/// First program address fetched from the cartridge.
pub const CARTRIDGE_BASE: u16 = 0x400;
