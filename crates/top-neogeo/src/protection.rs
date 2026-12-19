// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge runtime protection devices: `PRO-CT0`, KOF98 header
//! overlay, and Metal Slug X serial protection (S-NG-PROT R3–R5, I-NG-PROT1).
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridges that carry one of the three small runtime
//! protection devices:
//!
//! - `fatfury2`, `ssideki`: `PRO-CT0` / `ALPHA-8921` / `SNK-9201` on `PROG-G2` \[1]\[2]
//! - `kof98`, `kof98a`, `kof98k`, `kof98ka`: `PROGSF1` header overlay \[3]
//! - `mslugx`: `PROGEOP` serial protection \[4]
//!
//! The static load-time P descramble for KOF98 (`Kof98P`, S-NG-PROT T9) lives
//! in `top-content::neogeo::kof98`, outside the core.
//!
//! # Overview
//!
//! Each device claims its documented 68000 addresses in the cartridge windows
//! (`top_neogeo::map`). Addresses not claimed by the fitted device keep plain
//! cartridge behaviour (`top_cart::neogeo::PWindows`). All three devices live
//! in [`ProtectionState`], stored in the cartridge slot state chunk (`NGCR` v2).
//!
//! # Register / port map (68000 side)
//!
//! ```text
//! Device        Address             Access        Function
//! ProCt0        $200000..=$2FFFFF   write (any)   LOAD=A1, EVEN=A2, H=A3; parallel load or 2-bit shift
//! ProCt0        $200000..=$2FFFFF   read (any)    EVEN=A2, H=A3 (no clock); D0..D7 response, D8..D15=0
//! Kof98Overlay  $20AAAA             write (word)  $0090 -> Challenge, $00F0 -> Header, others ignored
//! Kof98Overlay  $000100..=$000103   read          overlay words ($00C2/$00FD or "NEO-") or P ROM
//! MslugxSerial  $2FFFE0             write (word)  clear command
//! MslugxSerial  $2FFFE2, $2FFFE4    write (word)  OR data into command
//! MslugxSerial  $2FFFE6             write (word)  no effect
//! MslugxSerial  $2FFFEA             write (word)  clear counter and command
//! MslugxSerial  $2FFFE0..=$2FFFEF   read (word)   command $0001: stream bit + counter++; $0FFF: HACK-0028
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **`PRO-CT0` parallel input and shift (S-NG-PROT quirks 39–40).** State is
//!    a 32-bit shift register `SR` plus input pins `LOAD`, `EVEN` and `H`, all
//!    zero at power-on. Any write in `$200000..=$2FFFFF` latches `LOAD = A1`,
//!    `EVEN = A2`, `H = A3` and clocks once. When `LOAD` is 1, `SR` loads the
//!    32-bit parallel input `C`: `C0..C15` interleave `D0, D4, D1, D5, D2, D6,
//!    D3, D7, D8, D12, D9, D13, D10, D14, D11, D15`, and `C16..C31` interleave
//!    `A4..A19` with the same nibble-interleave pattern. When `LOAD` is 0, each
//!    of the four bytes of `SR` shifts independently by two bits: left by 2
//!    with 0 fill when `H` is 1, right by 2 with 0 fill when `H` is 0.
//!    A 68000 byte write duplicates the byte onto both halves of `D0..D15`
//!    (matching the board's LSPC byte-write convention; byte-lane details for
//!    `LOAD = 1` are open under U-2435).
//!    Confidence: `single-source (MAME)` \[1]\[2].
//! 2. **`PRO-CT0` read output and window ownership (quirks 41–43).** A read
//!    anywhere in `$200000..=$2FFFFF` updates `EVEN = A2` and `H = A3` without
//!    clocking `SR`, extracts 4-bit `GA` and `GB` (bits 31,23,15,7 and
//!    30,22,14,6 when `H = 1`; bits 24,16,8,0 and 25,17,9,1 when `H = 0`),
//!    swaps `GA` and `GB` when `EVEN = 1`, and returns `D0..D7 = GA2, GA3,
//!    GA0, GA1, GB2, GB3, GB0, GB1` with upper byte 0. `PRO-CT0` replaces the
//!    entire `$200000..=$2FFFFF` window including the plain P bank latch.
//!    Confidence: `single-source (MAME)` \[1]\[2]; the six challenge-response
//!    sequences match Geolith and `FBNeo` \[5]\[6].
//! 3. **KOF98 header overlay (quirks 36–38).** Starts in `Default` at power-on.
//!    Only a word write to `$20AAAA` acts: `$0090` selects `Challenge`
//!    (`$000100..=$000103` reads `$00C2, $00FD`) and `$00F0` selects `Header`
//!    (`$4E45, $4F2D`, ASCII `NEO-`). Other values, byte writes and other
//!    addresses leave the state unchanged. Both data reads and instruction
//!    fetches see the overlay. The plain P bank latch at `$2FFFF0..=$2FFFFF`
//!    remains active. Confidence: `consensus (MAME, FBNeo, Geolith)` for
//!    values and triggers; MAME contract for word-only writes \[3]\[5]\[6].
//! 4. **Metal Slug X serial port (quirks 44–48).** `command` and `counter` are
//!    0 at power-on. Word writes to `$2FFFE0..=$2FFFEF` update `command` and
//!    `counter` per the port map above. A read anywhere in `$2FFFE0..=$2FFFEF`
//!    with `command == $0001` returns bit `7 - (counter & 7)` (MSB first) of P
//!    byte `$0DEDD2 + ((counter >> 3) & $0FFF)` in bit 0 and increments
//!    `counter`. With `command == $0FFF`, if `HACK-0028` (`NgMslugxSerialWorkRam`)
//!    is enabled, it returns the same stream bit for index `s.wrapping_sub(1)`
//!    where `s` is the 68000 work RAM word at `$10F00A`, without changing
//!    `counter`; if disabled, it returns `0`. Any other command returns `0`.
//!    The plain P bank latch at `$2FFFF0..=$2FFFFF` remains active.
//!    Confidence: `consensus (MAME, Geolith)` for `$2FFFEA` clearing both
//!    registers and full-window decode; `consensus (MAME, FBNeo, Geolith)` for
//!    the bit stream and `$0FFF` shortcut \[4]\[5]\[6].
//! 5. **Soft reset.** Under the MAME contract all three devices keep their
//!    state across a soft reset (host reset or watchdog expiry) and start
//!    zeroed / `Default` at power-on (U-2434, U-2435, U-2436) \[1]\[3]\[4].
//!
//! # Known unknowns
//!
//! - U-2434: KOF98 overlay across reset, byte writes and other trigger values.
//! - U-2435: `PRO-CT0` register at reset, upper data byte, window decode and
//!   whether reads clock the shift register.
//! - U-2436: Metal Slug X real hardware mechanism behind `$0FFF` (`HACK-0028`),
//!   byte access and reset behaviour.
//!
//! # References
//!
//! 1. MAME Fatal Fury 2 protection wiring (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_fatfury2.cpp:34-73`).
//! 2. MAME `ALPHA-8921` pin model (`ref: MAME@7713cf7:src/devices/machine/alpha_8921.cpp:92-192`).
//! 3. MAME KOF98 overlay (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_kof98.cpp:76-128`).
//! 4. MAME Metal Slug X protection (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_mslugx.cpp:8-87`).
//! 5. Geolith board handlers (`ref: Geolith@b165a0d:src/geo_m68k.c:247-334,492-528,555-617`).
//! 6. `FBNeo` driver (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:4624-4760,7070-7146,7404-7516`).

use top_bus::HackId;
use top_cart::neogeo::ProtectionKind;
use top_state::{pod_enum, pod_struct};

/// Registered hack ID gating the Metal Slug X `$0FFF` work-RAM read shortcut
/// (`docs/hacks/HACK-0028-neogeo-mslugx-serial-workram.md`, U-2436).
pub const MSLUGX_WORKRAM_HACK: HackId = HackId::NgMslugxSerialWorkRam;

/// Interleave the two nibbles of a byte: bit `i` goes to `2i`, bit `i+4` to `2i+1`.
const fn interleave_byte(byte: u8) -> u8 {
    let mut out = 0u8;
    let mut i = 0u32;
    while i < 4 {
        out |= ((byte >> i) & 1) << (2 * i);
        out |= ((byte >> (i + 4)) & 1) << (2 * i + 1);
        i += 1;
    }
    out
}

/// Parallel input `C0..C31` wired to the `PRO-CT0` from `D0..D15` and `A4..A19`
/// (S-NG-PROT quirk 40).
const fn pro_ct0_parallel_input(addr: u32, data: u16) -> u32 {
    let [d_lo, d_hi] = data.to_le_bytes();
    let [a0, a1, a2, _] = addr.to_le_bytes();
    let a_lo = (a0 >> 4) | (a1 << 4);
    let a_hi = (a1 >> 4) | (a2 << 4);
    u32::from_le_bytes([
        interleave_byte(d_lo),
        interleave_byte(d_hi),
        interleave_byte(a_lo),
        interleave_byte(a_hi),
    ])
}

/// `PRO-CT0` (`ALPHA-8921`, `SNK-9201`) challenge-response security mode
/// (S-NG-PROT R4, quirks 39–43, U-2435).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProCt0 {
    sr: u32,
    load: bool,
    even: bool,
    h: bool,
}

pod_struct!(ProCt0 {
    1 => sr: u32,
    2 => load: bool,
    3 => even: bool,
    4 => h: bool,
});

impl ProCt0 {
    /// Power-on state: shift register and input pins all zero (quirk 39).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            sr: 0,
            load: false,
            even: false,
            h: false,
        }
    }

    /// Whether the chip is still at its power-on zero state.
    #[must_use]
    pub const fn is_power_on(self) -> bool {
        self.sr == 0 && !self.load && !self.even && !self.h
    }

    /// Current 32-bit shift register value.
    #[must_use]
    pub const fn shift_register(self) -> u32 {
        self.sr
    }

    /// Last latched `LOAD` pin (`A1` on write).
    #[must_use]
    pub const fn load_pin(self) -> bool {
        self.load
    }

    /// Last latched `EVEN` pin (`A2` on read or write).
    #[must_use]
    pub const fn even_pin(self) -> bool {
        self.even
    }

    /// Last latched `H` pin (`A3` on read or write).
    #[must_use]
    pub const fn h_pin(self) -> bool {
        self.h
    }

    /// Write anywhere in `$200000..=$2FFFFF`: latch `LOAD`, `EVEN`, `H` from
    /// `A1..A3` and clock once (quirk 40).
    pub fn write(&mut self, addr: u32, data: u16) {
        self.load = (addr >> 1) & 1 != 0;
        self.even = (addr >> 2) & 1 != 0;
        self.h = (addr >> 3) & 1 != 0;
        if self.load {
            self.sr = pro_ct0_parallel_input(addr, data);
        } else {
            let [b0, b1, b2, b3] = self.sr.to_le_bytes();
            let shifted = if self.h {
                [b0 << 2, b1 << 2, b2 << 2, b3 << 2]
            } else {
                [b0 >> 2, b1 >> 2, b2 >> 2, b3 >> 2]
            };
            self.sr = u32::from_le_bytes(shifted);
        }
    }

    /// Compute the low data byte `D0..D7` for `addr` without mutating pins
    /// (quirk 41).
    #[must_use]
    pub const fn sample(self, addr: u32) -> u8 {
        let even = (addr >> 2) & 1 != 0;
        let h = (addr >> 3) & 1 != 0;
        let [b0, b1, b2, b3] = self.sr.to_le_bytes();
        let (ga_raw, gb_raw) = if h {
            let ga = (((b3 >> 7) & 1) << 3)
                | (((b2 >> 7) & 1) << 2)
                | (((b1 >> 7) & 1) << 1)
                | ((b0 >> 7) & 1);
            let gb = (((b3 >> 6) & 1) << 3)
                | (((b2 >> 6) & 1) << 2)
                | (((b1 >> 6) & 1) << 1)
                | ((b0 >> 6) & 1);
            (ga, gb)
        } else {
            let ga = ((b3 & 1) << 3) | ((b2 & 1) << 2) | ((b1 & 1) << 1) | (b0 & 1);
            let gb = (((b3 >> 1) & 1) << 3)
                | (((b2 >> 1) & 1) << 2)
                | (((b1 >> 1) & 1) << 1)
                | ((b0 >> 1) & 1);
            (ga, gb)
        };
        let (ga, gb) = if even {
            (gb_raw, ga_raw)
        } else {
            (ga_raw, gb_raw)
        };
        let lo = ((ga >> 2) | (ga << 2)) & 0x0f;
        let hi = ((gb >> 2) | (gb << 2)) & 0x0f;
        lo | (hi << 4)
    }

    /// Side-effect-free byte peek of `$200000..=$2FFFFF`: upper (even) byte is
    /// `0`, lower (odd) byte is [`Self::sample`].
    #[must_use]
    pub const fn peek_byte(self, addr: u32) -> u8 {
        if addr & 1 == 0 { 0 } else { self.sample(addr) }
    }

    /// 68000 word read in `$200000..=$2FFFFF`: updates `EVEN` and `H` (no clock)
    /// and returns `D0..D7` with upper byte `0` (quirk 41).
    pub fn read_word(&mut self, addr: u32) -> u16 {
        self.even = (addr >> 2) & 1 != 0;
        self.h = (addr >> 3) & 1 != 0;
        u16::from(self.sample(addr))
    }

    /// 68000 byte read in `$200000..=$2FFFFF`: updates `EVEN` and `H` (no clock)
    /// and returns the matching byte lane (upper byte `0`, lower byte `D0..D7`).
    pub fn read_byte(&mut self, addr: u32) -> u8 {
        self.even = (addr >> 2) & 1 != 0;
        self.h = (addr >> 3) & 1 != 0;
        self.peek_byte(addr)
    }
}

/// Active mode of the KOF98 `$000100..=$000103` header overlay (S-NG-PROT R3,
/// quirk 36).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Kof98OverlayState {
    /// Power-on state: `$000100..=$000103` shows the normalized P ROM words.
    #[default]
    Default = 0,
    /// Selected by word write `$0090` to `$20AAAA`: `$000100..=$000103` reads `$00C2, $00FD`.
    Challenge = 1,
    /// Selected by word write `$00F0` to `$20AAAA`: `$000100..=$000103` reads `$4E45, $4F2D` (`NEO-`).
    Header = 2,
}

pod_enum!(Kof98OverlayState: u8 {
    Default = 0,
    Challenge = 1,
    Header = 2,
});

/// KOF98 `$000100..=$000103` header overlay device (S-NG-PROT R3, quirks 36–38,
/// U-2434).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Kof98Overlay {
    state: Kof98OverlayState,
}

pod_struct!(Kof98Overlay {
    1 => state: Kof98OverlayState,
});

impl Kof98Overlay {
    /// First overlaid fixed-window byte address.
    pub const OVERLAY_START: u32 = 0x00_0100;
    /// Last overlaid fixed-window byte address.
    pub const OVERLAY_END: u32 = 0x00_0103;
    /// Control word write address in the banked window.
    pub const CONTROL_ADDR: u32 = 0x20_aaaa;
    /// Trigger word selecting [`Kof98OverlayState::Challenge`].
    pub const CMD_CHALLENGE: u16 = 0x0090;
    /// Trigger word selecting [`Kof98OverlayState::Header`].
    pub const CMD_HEADER: u16 = 0x00f0;

    /// Power-on state: [`Kof98OverlayState::Default`].
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: Kof98OverlayState::Default,
        }
    }

    /// Whether the overlay is at its power-on state.
    #[must_use]
    pub const fn is_power_on(self) -> bool {
        matches!(self.state, Kof98OverlayState::Default)
    }

    /// Current overlay mode.
    #[must_use]
    pub const fn state(self) -> Kof98OverlayState {
        self.state
    }

    /// Apply a 68000 write in `$200000..=$2FFFEF`. Only word writes to
    /// `$20AAAA` with `$0090` or `$00F0` change state (quirks 36–37, U-2434).
    pub fn write(&mut self, addr: u32, word: bool, value: u16) {
        if word && (addr & 0xff_ffff) == Self::CONTROL_ADDR {
            match value {
                Self::CMD_CHALLENGE => self.state = Kof98OverlayState::Challenge,
                Self::CMD_HEADER => self.state = Kof98OverlayState::Header,
                _ => {}
            }
        }
    }

    /// Return the overlaid byte at `addr`, or `None` when the address falls
    /// through to the normalized P ROM. Side-effect free.
    #[must_use]
    pub fn read_byte(self, addr: u32) -> Option<u8> {
        let masked = addr & 0xff_ffff;
        if !(Self::OVERLAY_START..=Self::OVERLAY_END).contains(&masked) {
            return None;
        }
        let bytes = match self.state {
            Kof98OverlayState::Default => return None,
            Kof98OverlayState::Challenge => [0x00, 0xc2, 0x00, 0xfd],
            Kof98OverlayState::Header => [0x4e, 0x45, 0x4f, 0x2d],
        };
        let index = usize::try_from(masked - Self::OVERLAY_START).ok()?;
        bytes.get(index).copied()
    }
}

/// Metal Slug X serial protection device (S-NG-PROT R5, quirks 44–48, U-2436).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MslugxSerial {
    command: u16,
    counter: u16,
    workram_hack_fired: bool,
}

pod_struct!(MslugxSerial {
    1 => command: u16,
    2 => counter: u16,
    3 => workram_hack_fired: bool,
});

impl MslugxSerial {
    /// First byte of the protection port range in `$200000..=$2FFFEF`.
    pub const WINDOW_START: u32 = 0x2f_ffe0;
    /// Last byte of the protection port range.
    pub const WINDOW_END: u32 = 0x2f_ffef;
    /// Base offset in P of the serial bit stream (quirk 46).
    pub const STREAM_BASE: usize = 0x0d_edd2;
    /// Byte-offset wrap mask applied to `counter >> 3` (quirk 46).
    pub const STREAM_BYTE_MASK: usize = 0x0fff;
    /// Offset in 68000 work RAM (`$10F00A`) read by `HACK-0028` for command `$0FFF`.
    pub const WORK_RAM_INDEX_ADDR: usize = 0xf00a;
    /// Command that reads the next bit of the P stream and advances `counter`.
    pub const CMD_STREAM: u16 = 0x0001;
    /// Command handled by `HACK-0028` (reading `$10F00A` from work RAM).
    pub const CMD_WORKRAM: u16 = 0x0fff;

    /// Power-on state: `command = 0`, `counter = 0`, hack not fired (quirk 44).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            command: 0,
            counter: 0,
            workram_hack_fired: false,
        }
    }

    /// Whether the device is at its power-on zero state.
    #[must_use]
    pub const fn is_power_on(self) -> bool {
        self.command == 0 && self.counter == 0 && !self.workram_hack_fired
    }

    /// Whether a 24-bit 68000 address falls in `$2FFFE0..=$2FFFEF`.
    #[must_use]
    pub const fn claims(addr: u32) -> bool {
        matches!(addr & 0xff_ffff, Self::WINDOW_START..=Self::WINDOW_END)
    }

    /// Current 16-bit command register.
    #[must_use]
    pub const fn command(self) -> u16 {
        self.command
    }

    /// Current 16-bit serial bit counter.
    #[must_use]
    pub const fn counter(self) -> u16 {
        self.counter
    }

    /// Whether `HACK-0028` (`NgMslugxSerialWorkRam`) has fired in this session.
    #[must_use]
    pub const fn workram_hack_fired(self) -> bool {
        self.workram_hack_fired
    }

    /// Word write to `$2FFFE0..=$2FFFEF` (quirk 45).
    pub fn write(&mut self, addr: u32, word: bool, value: u16) {
        if !word || !Self::claims(addr) {
            return;
        }
        match addr & 0x0f {
            0x0 => self.command = 0,
            0x2 | 0x4 => self.command |= value,
            0xa => {
                self.command = 0;
                self.counter = 0;
            }
            _ => {}
        }
    }

    /// Read a word from `$2FFFE0..=$2FFFEF` (quirks 46–47).
    ///
    /// For `command == $0001`, returns bit `counter mod 8` (MSB first) from P
    /// at `$0DEDD2 + ((counter >> 3) & $0FFF)` and increments `counter`.
    /// For `command == $0FFF`, if `workram_hack_enabled` (`HACK-0028`) is true,
    /// returns the stream bit at `work_ram_index.wrapping_sub(1)`, records that
    /// the hack fired, and leaves `counter` unchanged; otherwise returns `0`.
    pub fn read_word(&mut self, p: &[u8], work_ram_index: u16, workram_hack_enabled: bool) -> u16 {
        match self.command {
            Self::CMD_STREAM => {
                let bit = Self::stream_bit(p, self.counter);
                self.counter = self.counter.wrapping_add(1);
                bit
            }
            Self::CMD_WORKRAM => {
                if workram_hack_enabled {
                    self.workram_hack_fired = true;
                    Self::stream_bit(p, work_ram_index.wrapping_sub(1))
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    fn stream_bit(p: &[u8], index: u16) -> u16 {
        let byte_offset = Self::STREAM_BASE + (usize::from(index >> 3) & Self::STREAM_BYTE_MASK);
        let byte = p.get(byte_offset).copied().unwrap_or(0);
        let shift = 7 - (index & 7);
        u16::from((byte >> shift) & 1)
    }
}

/// Mutable state of the cartridge runtime protection devices in slot 0
/// (`NGCR` v2, S-NG-PROT R3–R5).
///
/// Only the device named by the cartridge's [`ProtectionKind`] mutates at run
/// time; inactive devices remain at their power-on state and [`Self::valid_for`]
/// enforces that invariant on state restore.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProtectionState {
    pub pro_ct0: ProCt0,
    pub kof98: Kof98Overlay,
    pub mslugx: MslugxSerial,
}

pod_struct!(ProtectionState {
    1 => pro_ct0: ProCt0,
    2 => kof98: Kof98Overlay,
    3 => mslugx: MslugxSerial,
});

impl ProtectionState {
    /// Power-on state of all protection devices.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            pro_ct0: ProCt0::power_on(),
            kof98: Kof98Overlay::power_on(),
            mslugx: MslugxSerial::power_on(),
        }
    }

    /// Check that only the fitted device carries non-initial state and that
    /// `HACK-0028` is not recorded as fired when disabled.
    #[must_use]
    pub const fn valid_for(self, kind: ProtectionKind, workram_hack_enabled: bool) -> bool {
        match kind {
            ProtectionKind::None => {
                self.pro_ct0.is_power_on() && self.kof98.is_power_on() && self.mslugx.is_power_on()
            }
            ProtectionKind::ProCt0 => self.kof98.is_power_on() && self.mslugx.is_power_on(),
            ProtectionKind::Kof98Overlay => self.pro_ct0.is_power_on() && self.mslugx.is_power_on(),
            ProtectionKind::MslugxSerial => {
                self.pro_ct0.is_power_on()
                    && self.kof98.is_power_on()
                    && (workram_hack_enabled || !self.mslugx.workram_hack_fired())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};
    use top_state::{Pod, Put, StateError};

    struct Wire(Vec<u8>);

    impl Put for Wire {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    fn round_trip<T: Pod + Default + core::fmt::Debug + Eq>(value: T) -> T {
        let mut buf = Wire(Vec::new());
        value.put(&mut buf);
        assert_eq!(buf.0.len(), T::WIRE_LEN);
        let mut slice = buf.0.as_slice();
        let mut out = T::default();
        out.get(&mut slice).unwrap();
        assert!(slice.is_empty());
        assert_eq!(out, value);
        out
    }

    /// S-NG-PROT quirk 42: all six challenge-response acceptance vectors from
    /// Fatal Fury 2 and Super Sidekicks match the pin-level model, including
    /// `H = 0` / `H = 1` shifts, `EVEN = 1` nibble swaps and upper byte `0`
    /// (seven runs because `$242812/$1824` is symmetric across both `H` modes).
    #[test]
    fn pro_ct0_matches_all_six_acceptance_vectors() {
        // (load address, load word, shift/read H=1?, expected 32-bit response)
        let vectors = [
            (0x21_1112, 0x1111, false, 0xff00_0000),
            (0x23_3332, 0x3333, true, 0x0000_ffff),
            (0x24_2812, 0x1824, false, 0x8142_2418),
            (0x24_2812, 0x1824, true, 0x8142_2418),
            (0x24_4442, 0x4444, true, 0x00ff_0000),
            (0x25_5552, 0x5555, false, 0xff00_ff00),
            (0x25_6782, 0x1234, false, 0xf05a_3601),
        ];
        for (addr, data, high, expected) in vectors {
            let mut chip = ProCt0::power_on();
            chip.write(addr, data);
            assert!(chip.load_pin());
            let (read_even0, read_even1, shift_addr) = if high {
                (0x23_6008, 0x23_600c, 0x23_6009)
            } else {
                (0x20_0000, 0x23_6004, 0x25_5551)
            };
            let mut response = 0u32;
            for step in 0..4 {
                let word = chip.read_word(read_even0);
                // Upper byte is always 0.
                assert_eq!(word >> 8, 0);
                let byte = word.to_le_bytes()[0];
                // EVEN=1 swaps the two nibbles without clocking SR.
                let swapped = chip.read_word(read_even1);
                assert_eq!(swapped, u16::from(byte.rotate_left(4)));
                // Byte reads: even lane returns 0, odd lane returns D0..D7.
                assert_eq!(chip.read_byte(read_even0), 0);
                assert_eq!(chip.read_byte(read_even0 | 1), byte);
                // Peek agrees and never clocks.
                assert_eq!(chip.peek_byte(read_even0), 0);
                assert_eq!(chip.peek_byte(read_even0 | 1), byte);

                response = (response << 8) | u32::from(byte);
                // Mid-sequence Pod round-trip preserves shift register and pins.
                if step == 1 {
                    chip = round_trip(chip);
                }
                chip.write(shift_addr, 0);
                assert!(!chip.load_pin());
            }
            assert_eq!(response, expected, "vector {addr:#x} / {data:#06x}");
        }
    }

    #[test]
    fn pro_ct0_reads_never_clock_the_shift_register() {
        let mut chip = ProCt0::power_on();
        chip.write(0x25_6782, 0x1234);
        let sr = chip.shift_register();
        assert_eq!(chip.read_word(0x20_0000), 0x00f0);
        assert_eq!(chip.read_word(0x23_6004), 0x000f);
        assert!(chip.even_pin());
        assert!(!chip.h_pin());
        assert_eq!(chip.shift_register(), sr);
        assert_eq!(chip.read_word(0x20_0000), 0x00f0);
        assert!(!chip.even_pin());
    }

    #[test]
    fn kof98_overlay_transitions_and_ignores_other_writes() {
        let mut overlay = Kof98Overlay::power_on();
        assert_eq!(overlay.state(), Kof98OverlayState::Default);
        assert_eq!(overlay.read_byte(0x00_0100), None);
        assert_eq!(overlay.read_byte(0x00_0103), None);

        // Byte write and unrelated values leave the state unchanged (quirk 37).
        overlay.write(0x20_aaaa, false, 0x0090);
        assert_eq!(overlay.state(), Kof98OverlayState::Default);
        overlay.write(0x20_aaaa, true, 0x00aa);
        overlay.write(0x20_5554, true, 0x0055);
        assert_eq!(overlay.state(), Kof98OverlayState::Default);

        // $0090 selects Challenge: $00C2, $00FD.
        overlay.write(0x20_aaaa, true, 0x0090);
        overlay = round_trip(overlay);
        assert_eq!(overlay.state(), Kof98OverlayState::Challenge);
        let challenge = [
            overlay.read_byte(0x00_0100),
            overlay.read_byte(0x00_0101),
            overlay.read_byte(0x00_0102),
            overlay.read_byte(0x00_0103),
        ];
        assert_eq!(challenge, [Some(0x00), Some(0xc2), Some(0x00), Some(0xfd)]);
        assert_eq!(overlay.read_byte(0x00_00ff), None);
        assert_eq!(overlay.read_byte(0x00_0104), None);

        // $00F0 selects Header: "NEO-".
        overlay.write(0x20_aaaa, true, 0x00f0);
        overlay = round_trip(overlay);
        assert_eq!(overlay.state(), Kof98OverlayState::Header);
        let header = [
            overlay.read_byte(0x00_0100),
            overlay.read_byte(0x00_0101),
            overlay.read_byte(0x00_0102),
            overlay.read_byte(0x00_0103),
        ];
        assert_eq!(header, [Some(b'N'), Some(b'E'), Some(b'O'), Some(b'-')]);

        // Unrecognized values keep the current state.
        overlay.write(0x20_aaaa, true, 0x0000);
        assert_eq!(overlay.state(), Kof98OverlayState::Header);
    }

    #[test]
    fn kof98_overlay_rejects_invalid_pod_discriminant() {
        let bad = [3u8];
        let mut slice = bad.as_slice();
        let mut state = Kof98Overlay::power_on();
        assert_eq!(state.get(&mut slice), Err(StateError::InvalidScalar));
    }

    #[test]
    fn mslugx_serial_streams_msb_first_and_gates_hack_0028() {
        let mut p = vec![0u8; MslugxSerial::STREAM_BASE + 0x1000];
        // Byte 0 at $0DEDD2: 0b1011_0010; byte 1: 0b0100_1101; last byte ($0FFF): 0b1000_0001.
        p[MslugxSerial::STREAM_BASE] = 0b1011_0010;
        p[MslugxSerial::STREAM_BASE + 1] = 0b0100_1101;
        p[MslugxSerial::STREAM_BASE + 0x0fff] = 0b1000_0001;

        let mut dev = MslugxSerial::power_on();
        assert_eq!(MSLUGX_WORKRAM_HACK, HackId::NgMslugxSerialWorkRam);
        // Command 0 returns 0 and never advances counter.
        assert_eq!(dev.read_word(&p, 1, true), 0);
        assert_eq!(dev.counter(), 0);

        // Byte writes are ignored; word writes OR into command.
        dev.write(0x2f_ffe2, false, 0x0001);
        assert_eq!(dev.command(), 0);
        dev.write(0x2f_ffe2, true, 0x0001);
        dev.write(0x2f_ffe6, true, 0xffff); // no effect
        assert_eq!(dev.command(), 0x0001);

        let mut bits = Vec::new();
        for i in 0..16 {
            if i == 5 {
                dev = round_trip(dev);
            }
            bits.push(dev.read_word(&p, 0, true));
        }
        assert_eq!(bits, vec![1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1, 0, 1]);
        assert_eq!(dev.counter(), 16);
        assert!(!dev.workram_hack_fired());

        // Build command $0FFF by ORing $2FFFE2 and $2FFFE4 after clearing at $2FFFE0.
        dev.write(0x2f_ffe0, true, 0);
        assert_eq!(dev.command(), 0);
        assert_eq!(dev.counter(), 16); // $2FFFE0 clears command only
        dev.write(0x2f_ffe2, true, 0x0f0f);
        dev.write(0x2f_ffe4, true, 0x00f0);
        assert_eq!(dev.command(), 0x0fff);

        // With HACK-0028 disabled, $0FFF returns 0 and does not fire or advance counter.
        assert_eq!(dev.read_word(&p, 1, false), 0);
        assert!(!dev.workram_hack_fired());
        assert_eq!(dev.counter(), 16);

        // With HACK-0028 enabled, s = 1 -> index 0 (bit 7 of byte 0 = 1), s = 2 -> index 1 (= 0),
        // s = 0 -> index 0xFFFF -> byte offset 0x0FFF, bit 0 (= 1).
        assert_eq!(dev.read_word(&p, 1, true), 1);
        assert!(dev.workram_hack_fired());
        assert_eq!(dev.read_word(&p, 2, true), 0);
        assert_eq!(dev.read_word(&p, 0, true), 1);
        assert_eq!(dev.counter(), 16); // counter unchanged by $0FFF

        // $2FFFEA clears both command and counter.
        dev.write(0x2f_ffea, true, 0);
        assert_eq!(dev.command(), 0);
        assert_eq!(dev.counter(), 0);
        assert_eq!(dev.read_word(&p, 1, true), 0);
    }

    #[test]
    fn protection_state_validation_rejects_inactive_devices_and_disabled_hack_firing() {
        let clean = ProtectionState::power_on();
        for kind in [
            ProtectionKind::None,
            ProtectionKind::ProCt0,
            ProtectionKind::Kof98Overlay,
            ProtectionKind::MslugxSerial,
        ] {
            assert!(clean.valid_for(kind, true));
            assert!(clean.valid_for(kind, false));
        }

        let mut with_ct0 = ProtectionState::power_on();
        with_ct0.pro_ct0.write(0x21_1112, 0x1111);
        assert!(with_ct0.valid_for(ProtectionKind::ProCt0, true));
        assert!(!with_ct0.valid_for(ProtectionKind::None, true));
        assert!(!with_ct0.valid_for(ProtectionKind::Kof98Overlay, true));
        assert!(!with_ct0.valid_for(ProtectionKind::MslugxSerial, true));

        let mut with_mslugx = ProtectionState::power_on();
        with_mslugx.mslugx.write(0x2f_ffe2, true, 0x0fff);
        let _ = with_mslugx.mslugx.read_word(&[], 1, true);
        assert!(with_mslugx.mslugx.workram_hack_fired());
        assert!(with_mslugx.valid_for(ProtectionKind::MslugxSerial, true));
        assert!(!with_mslugx.valid_for(ProtectionKind::MslugxSerial, false));
        assert!(!with_mslugx.valid_for(ProtectionKind::None, true));
    }
}
