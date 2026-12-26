// SPDX-License-Identifier: MPL-2.0
//! Serial I²C cartridge saves and Mega Drive PCB wirings.
//!
//! # Used in
//!
//! Mega Drive / Genesis cartridges with RA $E8/$A8 $40 header declarations (see `crate::board` for loader defaults).
//!
//! The NES Bandai boards and the `ColecoVision` Activision board use the
//! serial protocol with their own line decode.
//!
//! # Overview
//!
//! A profile chooses both the chip and the PCB decode. The generic RA E8 40 declaration distinguishes neither
//! chip families nor wiring without a board profile.
//! Boards with their own decode can drive [`Eeprom24c`] directly. Both
//! interfaces use the same serial engine and page programming rules.
//!
//! # Register / port map
//!
//!
//!```text
//! PCB family and examples | Part | Host write and mirroring | Device read
//! Sega/Capcom 171-5878, -6111, -6304, -6584. Wonder Boy in Monster World, Wily Wars/Rockman Mega World, Evander Holyfield, Greatest Heavyweights, Sports Talk Baseball, Dodge Danpei, Ninja Burai Densetsu, Game Toshokan | X24C01 | D1 SCL, D0 SDA, odd byte `$200001` or low lane of word. GPGX decodes `$200000–$3FFFFF`. | D0 in same decode.
//! EA P10003/P10004. Rings of Power, NHLPA Hockey 93, Madden 93 incl. Championship Edition, Bill Walsh College Football | X24C01 | D6 SCL, D7 SDA. GPGX decodes `$200000–$3FFFFF`, low lane for byte accesses. | D7 in same decode. jgenesis uses the normalized byte address `$200000` for both directions where GPGX reports low lane. See D4.
//! Acclaim 16-Mbit P/N 670120. Original NBA Jam | X24C02 | GPGX uses D1 SCL, D0 SDA and ignores individual byte strobes in `$200000–$3FFFFF`. Typical software uses a word access at `$200000`. | D1 in same region. Byte-lane aliasing requires a PCB test.
//! Acclaim 32-Mbit P/N 670125/670127, LZ95A53 PAL. NFL Quarterback Club, NBA Jam TE, NFL QBC '96, Frank Thomas, College Slam | 24C02, 24C04, 24C16, 24C65 respectively (last two titles use 24C65); NBA Jam TE part disputed | Within `$200000–$2FFFFF`, even byte's bit 0 drives SCL (physical D8), odd byte's bit 0 drives SDA (D0). A word write changes read mux via D0, 1 ROM and 0 EEPROM. Both byte writes still control lines when ROM is selected. | D0 when EEPROM selected. ROM visible at reset in GPGX.
//! Codemasters SRJCV2-1/-2 and Cricket boards. Brian Lara Cricket, Micro Machines Military, Turbo Tournament 96, Micro Machines 2 Turbo Tournament, Brian Lara Cricket 96/Shane Warne Cricket | Respectively 24C08, 24C08, 24C16, disputed 24C16/24C08, 24C65 | Writes decode `$300000–$37FFFF`; D1 SCL and D0 SDA (GPGX models byte write payload as low bits irrespective of strobe). Typical word access `$300000`. | D7 in `$380000–$3FFFFF`; with J-Cart, share the word with pads. Cricket boards can have EEPROM alone.
//!```
//!
//!```text
//! Device profile | Bytes | First byte after START | Address bytes after write control | Write grouping | Timing evidence
//! Xicor X24C01 | 128 | Seven array address bits then R/W, no `1010` prefix | 0 | 4-byte page | Xicor gives 5 ms typical write cycle (\[3\]).
//! Xicor X24C02 | 256 | `1010`, three select bits, R/W | 1 | 4-byte page | Xicor part section and GPGX model (\[1\], \[3\]).
//! AT24C01C / AT24C02C | 128 / 256 | `1010`, three select bits, R/W | 1 (7 / 8 significant bits) | 8-byte page | 5 ms max (\[4\]).
//! AT24C04C / AT24C08C / AT24C16C | 512 / 1024 / 2048 | `1010`, then device pins/high address bits, then R/W. Low 1 / 2 / 3 bits of the three-bit field carry A8 / A9–A8 / A10–A8. | 1 | 16-byte page | 5 ms max (\[4\]).
//! Microchip 24C65 | 8192 | `1010`, three select bits, R/W | 2, high byte first, 13 significant bits | 64-byte circular input cache, eight 8-byte pages | 2 ms typical per programmed byte or page, with up to eight page programs per cache flush (\[5\]).
//! Microchip 24LC256 | 32768 | `1010`, three select bits, R/W | 2, high byte first, 15 significant bits | 64-byte page | 5 ms max (\[6\]).
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **PCB families, device profiles and I²C transaction rules.**
//!
//! A profile chooses both the chip and the PCB decode. Addresses below are CPU
//! byte addresses and D numbers are word bus bits except where a byte's bit 0
//! is explicitly specified. Route unrelated data bits through the board/bus
//! model. Cart databases give the following game-family associations (\[1\], \[2\]);
//! see crates/top-cart/src/board.rs §2.1 & §5 and
//! board-profiles.csv for loader defaults on `RA E8 40`
//! headers and per-title exceptions/disagreements.
//!
//!
//!```text
//! PCB family and examples | Part | Host write and mirroring | Device read
//! Sega/Capcom 171-5878, -6111, -6304, -6584. Wonder Boy in Monster World, Wily Wars/Rockman Mega World, Evander Holyfield, Greatest Heavyweights, Sports Talk Baseball, Dodge Danpei, Ninja Burai Densetsu, Game Toshokan | X24C01 | D1 SCL, D0 SDA, odd byte `$200001` or low lane of word. GPGX decodes `$200000–$3FFFFF`. | D0 in same decode.
//! EA P10003/P10004. Rings of Power, NHLPA Hockey 93, Madden 93 incl. Championship Edition, Bill Walsh College Football | X24C01 | D6 SCL, D7 SDA. GPGX decodes `$200000–$3FFFFF`, low lane for byte accesses. | D7 in same decode. jgenesis uses the normalized byte address `$200000` for both directions where GPGX reports low lane. See D4.
//! Acclaim 16-Mbit P/N 670120. Original NBA Jam | X24C02 | GPGX uses D1 SCL, D0 SDA and ignores individual byte strobes in `$200000–$3FFFFF`. Typical software uses a word access at `$200000`. | D1 in same region. Byte-lane aliasing requires a PCB test.
//! Acclaim 32-Mbit P/N 670125/670127, LZ95A53 PAL. NFL Quarterback Club, NBA Jam TE, NFL QBC '96, Frank Thomas, College Slam | 24C02, 24C04, 24C16, 24C65 respectively (last two titles use 24C65); NBA Jam TE part disputed | Within `$200000–$2FFFFF`, even byte's bit 0 drives SCL (physical D8), odd byte's bit 0 drives SDA (D0). A word write changes read mux via D0, 1 ROM and 0 EEPROM. Both byte writes still control lines when ROM is selected. | D0 when EEPROM selected. ROM visible at reset in GPGX.
//! Codemasters SRJCV2-1/-2 and Cricket boards. Brian Lara Cricket, Micro Machines Military, Turbo Tournament 96, Micro Machines 2 Turbo Tournament, Brian Lara Cricket 96/Shane Warne Cricket | Respectively 24C08, 24C08, 24C16, disputed 24C16/24C08, 24C65 | Writes decode `$300000–$37FFFF`; D1 SCL and D0 SDA (GPGX models byte write payload as low bits irrespective of strobe). Typical word access `$300000`. | D7 in `$380000–$3FFFFF`; with J-Cart, share the word with pads. Cricket boards can have EEPROM alone.
//!```
//!
//! The generic byte wrappers in GPGX use the bus value for even byte reads
//! and ignore even byte writes for Sega and EA. Its word read returns only
//! the SDA bit with the other bits clear. jgenesis word writes to an EEPROM
//! pass only the low 8 bits and call the even-address byte path, so a word
//! write does not update a line that lives only on the odd byte and does not
//! implement the Acclaim D0 ROM/EEPROM mux. Treat both as reference models
//! pending pin measurements (\[1\], \[2\], D4). Without board-specific evidence, type
//! `RA E8 40` does not distinguish chip families or establish any of this wiring.
//!
//!
//!```text
//!```
//!
//!```text
//! Device profile | Bytes | First byte after START | Address bytes after write control | Write grouping | Timing evidence
//! Xicor X24C01 | 128 | Seven array address bits then R/W, no `1010` prefix | 0 | 4-byte page | Xicor gives 5 ms typical write cycle (\[3\]).
//! Xicor X24C02 | 256 | `1010`, three select bits, R/W | 1 | 4-byte page | Xicor part section and GPGX model (\[1\], \[3\]).
//! AT24C01C / AT24C02C | 128 / 256 | `1010`, three select bits, R/W | 1 (7 / 8 significant bits) | 8-byte page | 5 ms max (\[4\]).
//! AT24C04C / AT24C08C / AT24C16C | 512 / 1024 / 2048 | `1010`, then device pins/high address bits, then R/W. Low 1 / 2 / 3 bits of the three-bit field carry A8 / A9–A8 / A10–A8. | 1 | 16-byte page | 5 ms max (\[4\]).
//! Microchip 24C65 | 8192 | `1010`, three select bits, R/W | 2, high byte first, 13 significant bits | 64-byte circular input cache, eight 8-byte pages | 2 ms typical per programmed byte or page, with up to eight page programs per cache flush (\[5\]).
//! Microchip 24LC256 | 32768 | `1010`, three select bits, R/W | 2, high byte first, 15 significant bits | 64-byte page | 5 ms max (\[6\]).
//!```
//!
//! For ordinary page devices, transmission is MSB first. SDA is open drain
//! and idle with SDA and SCL high. SDA falling/rising while SCL stays high
//! means START/STOP. Capture input on SCL rising edges, update device output
//! while SCL is low. On the ninth clock the receiver owns SDA and pulls it low
//! for ACK. Match the device bits against the board strapping. The write
//! address sets the pointer. A repeated START after addressing can begin random
//! read without programming. A read control can also use the existing
//! pointer, with block bits applied as required by the chip. On reads the
//! device serializes a byte, releases SDA for host ACK/NACK, advances the
//! pointer across the array with capacity wrap, and stops sending on NACK.
//! During ordinary page writes the address wraps within the addressed page and
//! later data replaces staged bytes at wrapped positions. STOP starts the
//! self-timed write, devices with an active write return NACK on address polls
//! until ready, and persistent data reflects completed programming. The 24C65
//! cache starts at byte offset A2–A0, wraps cache slots at 64 bytes, and flushes
//! cache pages starting at the addressed array page, with rollover bytes
//! overwriting the original cache page. Refer to \[3\]–\[5\] for documented device
//! protocol and D5 for simplifications in emulator sources.
//!
//! \[4\]'s AT24C01C–08C fast-mode example specifies a 1.2 µs minimum SCL low,
//! 0.6 µs minimum high, 100 ns minimum input setup, 0 ns input hold,
//! 600 ns START hold and STOP setup, and 100–900 ns clock-low to output valid.
//! These are part/condition bounds. Set timing by part and schedule write
//! completion in emulated time. Store host line levels, device SDA drive, byte
//! and ACK phase, address pointer, pending page/cache contents and completion
//! deadline in deterministic state. A system reset does not remove power from a
//! battery or EEPROM. Board-specific reset of host lines, incomplete transactions
//! and measured write-cycle latency are [U-0162]. Cold serial initialization uses
//! released line drives, idle state and no in-flight write. Initial pointer zero
//! is an emulator convention where reset evidence is absent (\[1\], \[3\]–\[5\]).
//!
//!
//! 2. **24LC256.** The device address selects three strapped pins. The
//!    two address bytes supply A14–A0, high byte first. A write wraps
//!    within a 64-byte page and programs the page as one operation after
//!    STOP (5 ms maximum). Sequential reads wrap at 32 KiB. \[6] (`official`)
//!
//! # Known unknowns
//!
//! - [U-0162] — EEPROM part, straps, PCB decode disputes and behaviour on reset during a write.
//!
//! # References
//!
//! 1. EEPROM part and board map, phase and generic lane wrappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_i2c.c:65–155, 178–264, 286–618, 623–890; [author's Genesis Serial EEPROM notes](https://krikzz.com/pub/support/everdrive-md/v2/gen_eeprom.pdf) | `single-source` for PCB/part mapping
//!
//! 2. Differing EEPROM addresses and part associations | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external/metadata.rs:27–153 | `single-source`
//!
//! 3. X24C01/02 protocol and part timings | [Xicor Data Book](https://bitsavers.trailing-edge.com/components/xicor/1990_Xicor_Data_Book.pdf), X24C01 and X24C02 individual data sheets | `official`
//!
//! 4. Conventional 24C01C/02C/04C/08C/16C protocol, timing and addressing | [Microchip DS20006141A](https://ww1.microchip.com/downloads/en/DeviceDoc/AT24C01C-AT24C02C-AT24C04C-AT24C08C-Data-Sheet-20006141A.pdf), AC characteristics and device operation; [DS20006051](https://ww1.microchip.com/downloads/aemDocuments/documents/MPD/ProductDocuments/DataSheets/AT24C16C-16-Kbit-I2C-Serial-EEPROM-DS20006051.pdf), same sections | `official`
//!
//! 5. 24C65 cache, pointer and programming times | [Microchip DS21073J](https://ww1.microchip.com/downloads/en/DeviceDoc/21073j.pdf), §§1, 3–5, 7–8 | `official`
//!
//! 6. Microchip, [24AA256/24LC256/24FC256](https://ww1.microchip.com/downloads/aemDocuments/documents/MPD/ProductDocuments/DataSheets/24AA256-24LC256-24FC256-256K-I2C-Serial-EEPROM-DS20001203.pdf), Table 1-2, §§5–8.
//!
//! [U-0162]: archived source

use top_state::{MemBlock, StateError, pod_enum, pod_struct};

pub(crate) mod parallel;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    X24c01 = 0,
    X24c02 = 1,
    At24c01 = 2,
    At24c02 = 3,
    At24c04 = 4,
    At24c08 = 5,
    At24c16 = 6,
    C24c65 = 7,
    C24c256 = 8,
}

impl Part {
    #[must_use]
    pub const fn capacity(self) -> u16 {
        match self {
            Self::X24c01 | Self::At24c01 => 128,
            Self::X24c02 | Self::At24c02 => 256,
            Self::At24c04 => 512,
            Self::At24c08 => 1024,
            Self::At24c16 => 2048,
            Self::C24c65 => 8192,
            Self::C24c256 => 32768,
        }
    }

    const fn grouping(self) -> u8 {
        match self {
            Self::X24c01 | Self::X24c02 => 4,
            Self::At24c01 | Self::At24c02 => 8,
            Self::At24c04 | Self::At24c08 | Self::At24c16 => 16,
            Self::C24c65 | Self::C24c256 => 64,
        }
    }

    const fn block_mask(self) -> u8 {
        match self {
            Self::At24c04 => 1,
            Self::At24c08 => 3,
            Self::At24c16 => 7,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Wiring {
    Sega = 0,
    Ea = 1,
    Acclaim16 = 2,
    Acclaim32 = 3,
    Codemasters = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eeprom {
    pub part: Part,
    pub wiring: Wiring,
    /// Three device address pins, with part-specific address bits ignored.
    pub straps: u8,
    /// Programming duration per page in MD ticks. For 24C65, each dirty
    /// eight-byte page contributes one duration.
    pub page_ticks: u32,
}

impl Eeprom {
    #[must_use]
    pub const fn new(part: Part, wiring: Wiring, straps: u8, ticks_per_ms: u32) -> Self {
        let ms = if matches!(part, Part::C24c65) { 2 } else { 5 };
        Self {
            part,
            wiring,
            straps,
            page_ticks: ticks_per_ms.saturating_mul(ms),
        }
    }
}

/// Device properties shared by the cartridge bus and the two-line interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SerialConfig {
    part: Part,
    straps: u8,
    page_ticks: u32,
}

impl From<Eeprom> for SerialConfig {
    fn from(board: Eeprom) -> Self {
        Self {
            part: board.part,
            straps: board.straps,
            page_ticks: board.page_ticks,
        }
    }
}

/// A 24C device independent of the board's address and data bus wiring.
/// The board owns the persistent [`MemBlock`] and supplies the same block
/// on every call. A copy of the device holds the complete serial transaction,
/// including any page still being programmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eeprom24c {
    config: SerialConfig,
    serial: Serial,
}

impl Eeprom24c {
    /// Power on with both lines released. `straps` holds A2..A0 (the part
    /// ignores pins used as address bits). `page_ticks` is the duration of
    /// one page program in the board's time unit, per dirty page on 24C65.
    /// Returns `None` for more than three pin bits or a zero duration.
    #[must_use]
    pub const fn new(part: Part, straps: u8, page_ticks: u32) -> Option<Self> {
        if straps > 7 || page_ticks == 0 {
            return None;
        }
        Some(Self {
            config: SerialConfig {
                part,
                straps,
                page_ticks,
            },
            serial: Serial::cold(),
        })
    }

    /// Transaction and page buffer. The board saves the memory separately.
    #[must_use]
    pub const fn snapshot(&self) -> Serial {
        self.serial
    }

    /// Restore a transaction without changing the configured part or timing.
    ///
    /// # Errors
    /// Rejects impossible states for this part or a switched ROM mux on
    /// the two-line interface. The board checks its own latches and clock.
    pub fn restore(&mut self, state: Serial) -> Result<(), StateError> {
        if !state.mux_rom || !state.valid(self.config.part) {
            return Err(StateError::InvalidScalar);
        }
        self.serial = state;
        Ok(())
    }

    /// Resolved SDA. The line is high only when both sides release it.
    #[must_use]
    pub const fn sda(&self) -> bool {
        self.serial.line()
    }

    /// The next page completion in board ticks, if programming.
    #[must_use]
    pub const fn deadline(&self) -> Option<u64> {
        self.serial.deadline
    }

    /// Complete programming through `at` even if neither line changes.
    /// Supply ticks in nondecreasing order across both entry points.
    ///
    /// # Panics
    /// If the block length differs from [`Part::capacity`].
    pub fn advance(&mut self, at: u64, memory: &mut MemBlock) {
        assert_eq!(memory.len(), usize::from(self.config.part.capacity()));
        self.serial.advance(self.config, at, memory);
    }

    /// Apply the host's SCL and SDA levels (`true` releases SDA) after
    /// completing any programming due at this tick. Returns resolved SDA.
    ///
    /// # Panics
    /// If the block length differs from [`Part::capacity`].
    pub fn drive(&mut self, scl: bool, sda: bool, at: u64, memory: &mut MemBlock) -> bool {
        self.advance(at, memory);
        self.serial.lines(self.config, scl, sda, at, memory);
        self.sda()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Phase {
    Idle,
    Control,
    High,
    Low,
    Receive,
    AckWait,
    Ack,
    Send,
    HostAck,
    HostAckDone,
}
pod_enum!(Phase: u8 { Idle = 0, Control = 1, High = 2, Low = 3, Receive = 4,
    AckWait = 5, Ack = 6, Send = 7, HostAck = 8, HostAckDone = 9 });

/// Scalar state of the shared serial engine, exposed as `Eeprom24cState`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent pin drives and latches.
pub struct Serial {
    pub(crate) scl: bool,
    pub(crate) sda: bool,
    pull_low: bool,
    pub(crate) mux_rom: bool,
    phase: Phase,
    after_ack: Phase,
    ack: bool,
    bits: u8,
    shift: u8,
    ptr: u16,
    high: u16,
    base: u16,
    slot: u8,
    staged: [u8; 64],
    dirty: u64,
    pub(crate) deadline: Option<u64>,
}
pod_struct!(Serial { 1 => scl: bool, 2 => sda: bool, 3 => pull_low: bool, 4 => mux_rom: bool,
    5 => phase: Phase, 6 => after_ack: Phase, 7 => ack: bool, 8 => bits: u8 => 0..9,
    9 => shift: u8, 10 => ptr: u16, 11 => high: u16, 12 => base: u16,
    13 => slot: u8 => 0..64, 14 => staged: [u8; 64], 15 => dirty: u64, 16 => deadline: Option<u64> });

impl Serial {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            scl: true,
            sda: true,
            pull_low: false,
            mux_rom: true,
            phase: Phase::Idle,
            after_ack: Phase::Idle,
            ack: false,
            bits: 0,
            shift: 0,
            ptr: 0,
            high: 0,
            base: 0,
            slot: 0,
            staged: [0; 64],
            dirty: 0,
            deadline: None,
        }
    }

    pub(crate) fn valid(&self, part: Part) -> bool {
        self.bits <= 8
            && self.ptr < part.capacity()
            && self.base < part.capacity()
            && self.high < part.capacity()
            && self.high.trailing_zeros() >= 8
            && (matches!(part, Part::C24c65 | Part::C24c256)
                || (self.phase != Phase::High && self.after_ack != Phase::High))
            && self.slot < part.grouping()
            && (part.grouping() == 64 || self.dirty >> part.grouping() == 0)
            && (!matches!(
                self.phase,
                Phase::Send | Phase::Control | Phase::High | Phase::Low | Phase::Receive
            ) || self.bits < 8)
            && matches!(
                self.after_ack,
                Phase::Idle | Phase::High | Phase::Low | Phase::Receive | Phase::Send
            )
            && (self.deadline.is_none() || self.dirty != 0)
    }

    /// Clock and data as driven by the host, before the device pulls low.
    #[must_use]
    pub const fn pins(&self) -> (bool, bool) {
        (self.scl, self.sda)
    }

    /// Next programming completion, in the caller's ticks.
    #[must_use]
    pub const fn deadline(&self) -> Option<u64> {
        self.deadline
    }

    pub(crate) const fn line(&self) -> bool {
        self.sda && !self.pull_low
    }

    pub(crate) fn advance(&mut self, cfg: impl Into<SerialConfig>, to: u64, mem: &mut MemBlock) {
        let cfg = cfg.into();
        while let Some(edge) = self.deadline.filter(|&edge| edge <= to) {
            let dirty = if cfg.part == Part::C24c65 {
                // Flush populated cache pages in increasing order from the
                // addressed page. The destination wraps at the array end.
                let page = self.dirty.trailing_zeros() / 8;
                self.dirty & (0xff << (page * 8))
            } else {
                self.dirty
            };
            for (i, value) in self.staged.iter_mut().enumerate() {
                if dirty & (1 << i) != 0 {
                    let idx = (usize::from(self.base) + i) % usize::from(cfg.part.capacity());
                    let _ = mem.set(idx, *value);
                    *value = 0;
                }
            }
            self.dirty &= !dirty;
            self.deadline =
                (self.dirty != 0).then(|| edge.saturating_add(u64::from(cfg.page_ticks)));
        }
    }

    pub(crate) fn lines(
        &mut self,
        cfg: impl Into<SerialConfig>,
        scl: bool,
        sda: bool,
        now: u64,
        mem: &MemBlock,
    ) {
        let cfg = cfg.into();
        let before = self.line();
        let old_scl = self.scl;
        self.scl = scl;
        self.sda = sda;
        match (old_scl, scl) {
            (true, true) if before && !self.line() => {
                self.phase = Phase::Control;
                self.bits = 0;
                self.shift = 0;
                self.pull_low = false;
                if self.deadline.is_none() {
                    self.dirty = 0;
                    self.staged = [0; 64];
                }
            }
            (true, true) if !before && self.line() => self.stop(cfg, now),
            (false, true) => self.rise(cfg),
            (true, false) => self.fall(mem),
            _ => {}
        }
    }

    fn stop(&mut self, cfg: SerialConfig, now: u64) {
        self.phase = Phase::Idle;
        self.pull_low = false;
        if self.dirty != 0 && self.deadline.is_none() {
            self.deadline = Some(now.saturating_add(u64::from(cfg.page_ticks)));
        }
    }

    fn rise(&mut self, cfg: SerialConfig) {
        match self.phase {
            Phase::Control | Phase::High | Phase::Low | Phase::Receive => {
                self.shift = (self.shift << 1) | u8::from(self.sda);
                self.bits += 1;
                if self.bits == 8 {
                    self.after_ack = self.receive(cfg, self.shift);
                    self.ack = !matches!(self.after_ack, Phase::Idle);
                    self.phase = Phase::AckWait;
                }
            }
            Phase::HostAck => {
                self.ack = !self.sda;
                self.phase = Phase::HostAckDone;
            }
            _ => {}
        }
    }

    fn fall(&mut self, mem: &MemBlock) {
        match self.phase {
            Phase::AckWait => {
                self.pull_low = self.ack;
                self.phase = Phase::Ack;
            }
            Phase::Ack => {
                self.pull_low = false;
                self.bits = 0;
                self.shift = 0;
                self.phase = self.after_ack;
                if matches!(self.phase, Phase::Send) {
                    self.drive_bit(mem);
                }
            }
            Phase::Send => {
                self.bits += 1;
                if self.bits == 8 {
                    self.pull_low = false;
                    self.ptr = (self.ptr + 1) % u16::try_from(mem.len()).unwrap_or(1).max(1);
                    self.phase = Phase::HostAck;
                } else {
                    self.drive_bit(mem);
                }
            }
            Phase::HostAckDone => {
                self.bits = 0;
                self.phase = if self.ack { Phase::Send } else { Phase::Idle };
                if self.ack {
                    self.drive_bit(mem);
                }
            }
            _ => {}
        }
    }

    fn drive_bit(&mut self, mem: &MemBlock) {
        let byte = mem.get(usize::from(self.ptr)).unwrap_or(0xff);
        self.pull_low = byte & (0x80 >> self.bits) == 0;
    }

    fn receive(&mut self, cfg: SerialConfig, byte: u8) -> Phase {
        let part = cfg.part;
        match self.phase {
            Phase::Control => {
                if self.deadline.is_some() {
                    return Phase::Idle;
                }
                let read = byte & 1 != 0;
                if part == Part::X24c01 {
                    self.set_ptr(part, u16::from(byte >> 1));
                    return if read { Phase::Send } else { Phase::Receive };
                }
                let select = byte >> 1 & 7;
                let mask = part.block_mask();
                if byte >> 4 != 0xa || (select ^ cfg.straps) & !mask != 0 {
                    return Phase::Idle;
                }
                self.high = u16::from(select & mask) << 8;
                if read {
                    if mask != 0 {
                        self.ptr = self.high | (self.ptr & 0xff);
                    }
                    Phase::Send
                } else if matches!(part, Part::C24c65 | Part::C24c256) {
                    Phase::High
                } else {
                    Phase::Low
                }
            }
            Phase::High => {
                self.high = (u16::from(byte) << 8) & (part.capacity() - 1);
                Phase::Low
            }
            Phase::Low => {
                self.set_ptr(part, self.high | u16::from(byte));
                Phase::Receive
            }
            Phase::Receive => {
                self.staged[usize::from(self.slot)] = byte;
                self.dirty |= 1 << self.slot;
                self.slot = (self.slot + 1) % part.grouping();
                self.ptr = (self.base + u16::from(self.slot)) % part.capacity();
                Phase::Receive
            }
            _ => Phase::Idle,
        }
    }

    fn set_ptr(&mut self, part: Part, address: u16) {
        self.ptr = address % part.capacity();
        let page = u16::from(if part == Part::C24c65 {
            8
        } else {
            part.grouping()
        });
        self.base = self.ptr & !(page - 1);
        self.slot = u8::try_from(self.ptr % page).unwrap_or(0);
    }
}
