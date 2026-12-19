// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge runtime protection devices: `PRO-CT0`, KOF98 header
//! overlay, Metal Slug X serial protection, and `NEO-PVC` (S-NG-PROT R2–R5,
//! I-NG-PROT1, I-NG-PVC1 #921).
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridges that carry runtime protection devices:
//!
//! - `mslug5`, `mslug5h`, `svc`, `kof2003`, `kof2003h`: `NEO-PVC` \[7]
//! - `fatfury2`, `ssideki`: `PRO-CT0` / `ALPHA-8921` / `SNK-9201` on `PROG-G2` \[1]\[2]
//! - `kof98`, `kof98a`, `kof98k`, `kof98ka`: `PROGSF1` header overlay \[3]
//! - `mslugx`: `PROGEOP` serial protection \[4]
//!
//! The static load-time P descrambles live in `top-content::neogeo::{kof98, pvc}`,
//! outside the core.
//!
//! # Overview
//!
//! Each device claims its documented 68000 addresses in the cartridge windows
//! (`top_neogeo::map`). Addresses not claimed by the fitted device keep plain
//! cartridge behaviour (`top_cart::neogeo::PWindows`). Device scalar state lives
//! in [`ProtectionState`], stored in the cartridge slot state chunk (`NGCR` v3);
//! `NEO-PVC`'s 8 KiB volatile cartridge RAM is stored as `NCS0` memory block
//! key 1 in `top-core`.
//!
//! # Register / port map (68000 side)
//!
//! ```text
//! Device        Address             Access        Function
//! PvcDevice     $200000..=$2FDFFF   read          banked P window: P[bank_base + (addr - $200000)] ($00 past end)
//! PvcDevice     $2FE000..=$2FFFFF   read/write    8 KiB volatile big-endian RAM (reads have no side effects)
//! PvcDevice     $2FFFE0..=$2FFFE1   write (any)   RAM-first, then unpack Neo Geo palette word -> $2FFFE2..=$2FFFE5
//! PvcDevice     $2FFFE8..=$2FFFEB   write (any)   RAM-first, then pack G/B/dark/R -> $2FFFEC..=$2FFFED
//! PvcDevice     $2FFFF0..=$2FFFFF   write (any)   RAM-first, then bank switch from $2FFFF0/$2FFFF2/$2FFFF3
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
//! 5. **Soft reset.** Under the MAME contract all four devices keep their
//!    state across a soft reset (host reset or watchdog expiry) and start
//!    zeroed / `Default` / `bank_base = $100000` at power-on (U-2433, U-2434,
//!    U-2435, U-2436) \[1]\[3]\[4]\[7].
//! 6. **`NEO-PVC` RAM-first writes, colour conversion and banking (S-NG-PROT
//!    quirks 30–35).** A write in `$2FE000..=$2FFFFF` always updates the 8 KiB
//!    big-endian RAM first (respecting byte lanes), then executes any side
//!    effect on the updated RAM:
//!    - `$2FFFE0..=$2FFFE1` (word or either byte lane): unpack the big-endian
//!      Neo Geo palette word at `$2FFFE0` into 5-bit G (`$2FFFE2`), 5-bit B
//!      (`$2FFFE3`), 1-bit dark (`$2FFFE4`), and 5-bit R (`$2FFFE5`), clearing
//!      upper bits.
//!    - `$2FFFE8..=$2FFFEB` (word or either byte lane): pack G (`$2FFFE8 & $1F`),
//!      B (`$2FFFE9 & $1F`), dark (`$2FFFEA & 1`), and R (`$2FFFEB & $1F`) into
//!      the big-endian palette word at `$2FFFEC..=$2FFFED`.
//!    - `$2FFFF0..=$2FFFFF` (word or either byte lane; MAME contract, `FBNeo`/
//!      Geolith decode `$2FFFF0..=$2FFFF3`): read `ram[$1FF0]`, `ram[$1FF2]`,
//!      `ram[$1FF3]` **before** modification, set
//!      `bank_base = $100000 + (hi << 16 | mid << 8 | lo)` with no extra mask,
//!      then set `ram[$1FF1] = $A0`, `ram[$1FF0] &= $FE`, and `ram[$1FF2] &= $7F`.
//!    Reads in `$2FE000..=$2FFFFF` return RAM bytes with no side effects. Reads
//!    in `$200000..=$2FDFFF` map to `P[bank_base + (addr - $200000)]`, returning
//!    `$00` past the end of P. Confidence: `consensus (MAME, FBNeo, Geolith)`
//!    for RAM-first ordering, colour conversion and bank formula; MAME contract
//!    for trigger ranges and unmasked base \[5]\[6]\[7].
//!
//! # Known unknowns
//!
//! - U-2433: `NEO-PVC` trigger ranges, RAM at power-on and reset, bases past P.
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
//! 7. MAME `NEO-PVC` (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_pvc.cpp:33-94`).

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

/// Side effect to apply after a RAM-first write in `$2FE000..=$2FFFFF`
/// (S-NG-PROT R2, quirks 30–34).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PvcTrigger {
    /// Ordinary RAM write; no side effect.
    None,
    /// Write to `$2FFFE0..=$2FFFE1`: unpack palette word to `$2FFFE2..=$2FFFE5`.
    Unpack,
    /// Write to `$2FFFE8..=$2FFFEB`: pack G/B/dark/R into `$2FFFEC..=$2FFFED`.
    Pack,
    /// Write to `$2FFFF0..=$2FFFFF`: update `bank_base` and mask `$2FFFF0..=$2FFFF2`.
    BankSwitch,
}

/// `NEO-PVC` runtime device state (`bank_base`; 8 KiB volatile RAM lives in
/// the cartridge slot's memory block `NCS0` key 1) (S-NG-PROT R2, quirks 30–35,
/// U-2433).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PvcDevice {
    bank_base: u32,
}

impl Default for PvcDevice {
    fn default() -> Self {
        Self::power_on()
    }
}

pod_struct!(PvcDevice {
    1 => bank_base: u32 => 0x10_0000..0x110_0000,
});

impl PvcDevice {
    /// First byte of the banked P window served by `NEO-PVC`.
    pub const BANK_WINDOW_START: u32 = 0x20_0000;
    /// Last byte of the banked P window served by `NEO-PVC`.
    pub const BANK_WINDOW_END: u32 = 0x2f_dfff;
    /// First byte of the 8 KiB cartridge RAM window.
    pub const RAM_START: u32 = 0x2f_e000;
    /// Last byte of the 8 KiB cartridge RAM window.
    pub const RAM_END: u32 = 0x2f_ffff;
    /// Size of the volatile cartridge RAM in bytes (8 KiB).
    pub const RAM_BYTES: usize = 0x2000;
    /// Power-on `bank_base` byte offset (`$100000`, quirk 35).
    pub const RESET_BANK_BASE: u32 = 0x10_0000;
    /// Maximum `bank_base` reachable without an additional mask (`$10FFFFF`, quirk 33).
    pub const MAX_BANK_BASE: u32 = 0x10f_ffff;

    /// First address triggering colour unpack (`$2FFFE0`).
    pub const UNPACK_START: u32 = 0x2f_ffe0;
    /// Last address triggering colour unpack (`$2FFFE1`).
    pub const UNPACK_END: u32 = 0x2f_ffe1;
    /// RAM offset of the big-endian Neo Geo palette word input (`$2FFFE0`).
    pub const UNPACK_IN_OFFSET: usize = 0x1fe0;
    /// RAM offset of the 4-byte unpack output `[G, B, dark, R]` (`$2FFFE2..=$2FFFE5`).
    pub const UNPACK_GB_OFFSET: usize = 0x1fe2;

    /// First address triggering colour pack (`$2FFFE8`).
    pub const PACK_START: u32 = 0x2f_ffe8;
    /// Last address triggering colour pack (`$2FFFEB`).
    pub const PACK_END: u32 = 0x2f_ffeb;
    /// RAM offset of the 4-byte pack input `[G, B, dark, R]` (`$2FFFE8..=$2FFFEB`).
    pub const PACK_IN_OFFSET: usize = 0x1fe8;
    /// RAM offset of the big-endian packed palette word output (`$2FFFEC..=$2FFFED`).
    pub const PACK_OUT_OFFSET: usize = 0x1fec;

    /// First address triggering bank switch (`$2FFFF0`, MAME contract).
    pub const BANK_START: u32 = 0x2f_fff0;
    /// Last address triggering bank switch (`$2FFFFF`, MAME contract).
    pub const BANK_END: u32 = 0x2f_ffff;
    /// RAM offset of bank register low byte (`$2FFFF0`).
    pub const BANK_LO_OFFSET: usize = 0x1ff0;
    /// RAM offset of bank marker byte (`$2FFFF1`, set to `$A0`).
    pub const BANK_MARKER_OFFSET: usize = 0x1ff1;
    /// RAM offset of bank register high byte (`$2FFFF2`).
    pub const BANK_HI_OFFSET: usize = 0x1ff2;
    /// RAM offset of bank register middle byte (`$2FFFF3`).
    pub const BANK_MID_OFFSET: usize = 0x1ff3;
    /// Value written to `$2FFFF1` after a bank switch (quirk 33).
    pub const BANK_MARKER_VALUE: u8 = 0xa0;

    /// Power-on state: `bank_base = $100000` (quirk 35).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            bank_base: Self::RESET_BANK_BASE,
        }
    }

    /// Whether `bank_base` is still at its power-on value.
    #[must_use]
    pub const fn is_power_on(self) -> bool {
        self.bank_base == Self::RESET_BANK_BASE
    }

    /// Whether `bank_base` is within the valid unmasked range `$100000..=$10FFFFF`.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.bank_base >= Self::RESET_BANK_BASE && self.bank_base <= Self::MAX_BANK_BASE
    }

    /// Current banked P window base byte offset (`$100000..=$10FFFFF`).
    #[must_use]
    pub const fn bank_base(self) -> u32 {
        self.bank_base
    }

    /// Classify the side effect triggered by a write at `addr` (quirks 33–34).
    #[must_use]
    pub const fn trigger(addr: u32) -> PvcTrigger {
        match addr & 0xff_ffff {
            Self::UNPACK_START..=Self::UNPACK_END => PvcTrigger::Unpack,
            Self::PACK_START..=Self::PACK_END => PvcTrigger::Pack,
            Self::BANK_START..=Self::BANK_END => PvcTrigger::BankSwitch,
            _ => PvcTrigger::None,
        }
    }

    /// Unpack a big-endian Neo Geo palette word into `[G, B, dark, R]`
    /// (5-bit colours, 1-bit dark; upper bits 0) (quirk 31).
    #[must_use]
    pub const fn unpack_word(word: u16) -> [u8; 4] {
        let b = (((word & 0x000f) << 1) | ((word >> 12) & 1)).to_le_bytes()[0];
        let g = ((((word >> 4) & 0x000f) << 1) | ((word >> 13) & 1)).to_le_bytes()[0];
        let r = ((((word >> 8) & 0x000f) << 1) | ((word >> 14) & 1)).to_le_bytes()[0];
        let dark = ((word >> 15) & 1).to_le_bytes()[0];
        [g, b, dark, r]
    }

    /// Pack `[G, B, dark, R]` into a big-endian Neo Geo palette word, ignoring
    /// upper bits of every source byte (quirk 32).
    #[must_use]
    pub const fn pack_word(g: u8, b: u8, dark: u8, r: u8) -> u16 {
        let g = u16::from_le_bytes([g & 0x1f, 0]);
        let b = u16::from_le_bytes([b & 0x1f, 0]);
        let r = u16::from_le_bytes([r & 0x1f, 0]);
        let dark = u16::from_le_bytes([dark & 0x01, 0]);
        (dark << 15)
            | ((r & 1) << 14)
            | ((g & 1) << 13)
            | ((b & 1) << 12)
            | ((r >> 1) << 8)
            | ((g >> 1) << 4)
            | (b >> 1)
    }

    /// Compute the new `bank_base` from the pre-modification bytes
    /// `lo = ram[$1FF0]`, `hi = ram[$1FF2]`, `mid = ram[$1FF3]`, and return the
    /// post-switch RAM bytes `[new_lo, $A0, new_hi]` for `$1FF0..=$1FF2`
    /// (quirk 33).
    pub fn apply_bank_switch(&mut self, lo: u8, hi: u8, mid: u8) -> [u8; 3] {
        self.bank_base =
            Self::RESET_BANK_BASE + ((u32::from(hi) << 16) | (u32::from(mid) << 8) | u32::from(lo));
        [lo & 0xfe, Self::BANK_MARKER_VALUE, hi & 0x7f]
    }

    /// Read one byte from `$200000..=$2FFFFF` with no side effects (quirk 30).
    ///
    /// `$2FE000..=$2FFFFF` reads `ram`; `$200000..=$2FDFFF` reads
    /// `p[bank_base + (addr - $200000)]`, returning `$00` past the end of `p`.
    #[must_use]
    pub fn read_byte(self, p: &[u8], ram: &[u8], addr: u32) -> u8 {
        let masked = addr & 0xff_ffff;
        if (Self::RAM_START..=Self::RAM_END).contains(&masked) {
            let offset = (masked - Self::RAM_START) as usize;
            return ram.get(offset).copied().unwrap_or(0);
        }
        if (Self::BANK_WINDOW_START..=Self::BANK_WINDOW_END).contains(&masked) {
            let rel = (masked - Self::BANK_WINDOW_START) as usize;
            return (self.bank_base as usize)
                .checked_add(rel)
                .and_then(|offset| p.get(offset))
                .copied()
                .unwrap_or(0);
        }
        0
    }

    /// Side-effect-free byte peek of `$200000..=$2FFFFF` (identical to
    /// [`Self::read_byte`] because reads never mutate state).
    #[must_use]
    pub fn peek_byte(self, p: &[u8], ram: &[u8], addr: u32) -> u8 {
        self.read_byte(p, ram, addr)
    }

    /// Read one big-endian word from `$200000..=$2FFFFF` with no side effects.
    #[must_use]
    pub fn read_word(self, p: &[u8], ram: &[u8], addr: u32) -> u16 {
        u16::from_be_bytes([
            self.read_byte(p, ram, addr & !1),
            self.read_byte(p, ram, addr | 1),
        ])
    }

    /// Perform a RAM-first write into `ram` (`ram.len() >= RAM_BYTES`) and run
    /// any triggered side effect (quirks 30–34).
    ///
    /// For a word write, `hi` is the even/high byte and `lo` is the odd/low
    /// byte. For a byte write, `lo` is written at `addr`.
    pub fn write(&mut self, ram: &mut [u8], addr: u32, word: bool, hi: u8, lo: u8) {
        assert!(ram.len() >= Self::RAM_BYTES, "PVC RAM must be 8 KiB");
        let masked = addr & 0xff_ffff;
        if !(Self::RAM_START..=Self::RAM_END).contains(&masked) {
            return;
        }
        if word {
            let base = ((masked & !1) - Self::RAM_START) as usize;
            ram[base] = hi;
            ram[base | 1] = lo;
        } else {
            let off = (masked - Self::RAM_START) as usize;
            ram[off] = lo;
        }
        let trigger_addr = if word { masked & !1 } else { masked };
        match Self::trigger(trigger_addr) {
            PvcTrigger::None => {}
            PvcTrigger::Unpack => {
                let in_word = u16::from_be_bytes([
                    ram[Self::UNPACK_IN_OFFSET],
                    ram[Self::UNPACK_IN_OFFSET + 1],
                ]);
                let unpacked = Self::unpack_word(in_word);
                ram[Self::UNPACK_GB_OFFSET..Self::UNPACK_GB_OFFSET + 4].copy_from_slice(&unpacked);
            }
            PvcTrigger::Pack => {
                let packed = Self::pack_word(
                    ram[Self::PACK_IN_OFFSET],
                    ram[Self::PACK_IN_OFFSET + 1],
                    ram[Self::PACK_IN_OFFSET + 2],
                    ram[Self::PACK_IN_OFFSET + 3],
                );
                ram[Self::PACK_OUT_OFFSET..Self::PACK_OUT_OFFSET + 2]
                    .copy_from_slice(&packed.to_be_bytes());
            }
            PvcTrigger::BankSwitch => {
                let lo_byte = ram[Self::BANK_LO_OFFSET];
                let hi_byte = ram[Self::BANK_HI_OFFSET];
                let mid_byte = ram[Self::BANK_MID_OFFSET];
                let post = self.apply_bank_switch(lo_byte, hi_byte, mid_byte);
                ram[Self::BANK_LO_OFFSET..Self::BANK_LO_OFFSET + 3].copy_from_slice(&post);
            }
        }
    }
}

/// Mutable scalar state of the cartridge runtime protection devices in slot 0
/// (`NGCR` v3, S-NG-PROT R2–R5).
///
/// Only the device named by the cartridge's [`ProtectionKind`] mutates at run
/// time; inactive devices remain at their power-on state and [`Self::valid_for`]
/// enforces that invariant on state restore. `NEO-PVC`'s 8 KiB volatile RAM
/// lives in the slot's `NCS0` memory block key 1 in `top-core`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProtectionState {
    pub pro_ct0: ProCt0,
    pub kof98: Kof98Overlay,
    pub mslugx: MslugxSerial,
    pub pvc: PvcDevice,
}

pod_struct!(ProtectionState {
    1 => pro_ct0: ProCt0,
    2 => kof98: Kof98Overlay,
    3 => mslugx: MslugxSerial,
    4 => pvc: PvcDevice,
});

impl ProtectionState {
    /// Power-on state of all protection devices.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            pro_ct0: ProCt0::power_on(),
            kof98: Kof98Overlay::power_on(),
            mslugx: MslugxSerial::power_on(),
            pvc: PvcDevice::power_on(),
        }
    }

    /// Check that only the fitted device carries non-initial state and that
    /// `HACK-0028` is not recorded as fired when disabled.
    #[must_use]
    pub const fn valid_for(self, kind: ProtectionKind, workram_hack_enabled: bool) -> bool {
        match kind {
            ProtectionKind::None => {
                self.pro_ct0.is_power_on()
                    && self.kof98.is_power_on()
                    && self.mslugx.is_power_on()
                    && self.pvc.is_power_on()
            }
            ProtectionKind::ProCt0 => {
                self.kof98.is_power_on() && self.mslugx.is_power_on() && self.pvc.is_power_on()
            }
            ProtectionKind::Kof98Overlay => {
                self.pro_ct0.is_power_on() && self.mslugx.is_power_on() && self.pvc.is_power_on()
            }
            ProtectionKind::MslugxSerial => {
                self.pro_ct0.is_power_on()
                    && self.kof98.is_power_on()
                    && self.pvc.is_power_on()
                    && (workram_hack_enabled || !self.mslugx.workram_hack_fired())
            }
            ProtectionKind::Pvc => {
                self.pro_ct0.is_power_on()
                    && self.kof98.is_power_on()
                    && self.mslugx.is_power_on()
                    && self.pvc.valid()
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
    fn pvc_unpack_pack_colour_conversion_and_byte_lane_triggers() {
        let mut pvc = PvcDevice::power_on();
        let mut ram = vec![0u8; PvcDevice::RAM_BYTES];

        // Word write to $2FFFE0 stores RAM first and unpacks $FABC -> G=$17, B=$19, dark=1, R=$15.
        pvc.write(&mut ram, 0x2f_ffe0, true, 0xfa, 0xbc);
        assert_eq!(&ram[0x1fe0..0x1fe6], &[0xfa, 0xbc, 0x17, 0x19, 0x01, 0x15]);
        assert_eq!(pvc.read_word(&[], &ram, 0x2f_ffe2), 0x1719);
        assert_eq!(pvc.read_word(&[], &ram, 0x2f_ffe4), 0x0115);

        // Byte write to even lane $2FFFE0 updates word to $00BC -> G=$16, B=$18, dark=0, R=$00.
        pvc.write(&mut ram, 0x2f_ffe0, false, 0, 0x00);
        assert_eq!(&ram[0x1fe2..0x1fe6], &[0x16, 0x18, 0x00, 0x00]);
        // Byte write to odd lane $2FFFE1 triggers unpack using the updated word ($0001 -> B=$02).
        pvc.write(&mut ram, 0x2f_ffe1, false, 0, 0x01);
        assert_eq!(&ram[0x1fe2..0x1fe6], &[0x00, 0x02, 0x00, 0x00]);

        // Writing $2FFFE2 does not trigger unpack (MAME contract; Geolith diverges).
        ram[0x1fe0..0x1fe2].copy_from_slice(&[0xff, 0xff]);
        pvc.write(&mut ram, 0x2f_ffe2, true, 0x12, 0x34);
        assert_eq!(&ram[0x1fe2..0x1fe6], &[0x12, 0x34, 0x00, 0x00]);

        // Pack round-trip across representative Neo Geo palette words, ignoring upper bits.
        for word in [
            0x0000_u16, 0x0001, 0x1000, 0x2000, 0x4000, 0x8000, 0x7fff, 0xfabc, 0xffff,
        ] {
            let [g, b, dark, r] = PvcDevice::unpack_word(word);
            // Set ignored high bits to prove pack masks G/B/R to 5 bits and dark to 1 bit.
            ram[0x1fe8..0x1fec].copy_from_slice(&[g | 0xe0, b | 0xe0, dark | 0xfe, r | 0xe0]);
            pvc.write(&mut ram, 0x2f_ffeb, false, 0, r | 0xe0);
            assert_eq!(pvc.read_word(&[], &ram, 0x2f_ffec), word);
        }

        // Byte writes to every address in $2FFFE8..=$2FFFEB trigger pack.
        for addr in 0x2f_ffe8..=0x2f_ffeb {
            ram[0x1fec..0x1fee].copy_from_slice(&[0, 0]);
            let [g, b, dark, r] = PvcDevice::unpack_word(0xfabc);
            ram[0x1fe8..0x1fec].copy_from_slice(&[g, b, dark, r]);
            let off = (addr - PvcDevice::RAM_START) as usize;
            pvc.write(&mut ram, addr, false, 0, ram[off]);
            assert_eq!(pvc.read_word(&[], &ram, 0x2f_ffec), 0xfabc, "{addr:#x}");
        }
    }

    #[test]
    fn pvc_bank_switch_reads_pre_modification_ram_and_handles_out_of_bounds_reads() {
        let mut p = vec![0u8; 0x30_0000];
        p[0x10_0000] = 0xaa;
        p[0x12_3455] = 0x55;
        p[0x12_3456] = 0x66;
        p[0x12_3454] = 0x44;
        p[0x2f_dfff] = 0x77;

        let mut pvc = PvcDevice::power_on();
        let mut ram = vec![0u8; PvcDevice::RAM_BYTES];
        assert_eq!(pvc.bank_base(), 0x10_0000);
        assert_eq!(pvc.read_byte(&p, &ram, 0x20_0000), 0xaa);

        // Program offset $023455 with bit 7 of $2FFFF2 set ($82) and bit 0 of $2FFFF0 set ($55).
        // Writing $2FFFF0 triggers the switch: bank_base must read the unmodified bytes first.
        pvc.write(&mut ram, 0x2f_fff2, true, 0x82, 0x34);
        assert_eq!(pvc.bank_base(), 0x10_0000 + 0x82_3400);
        assert_eq!(ram[0x1ff1], 0xa0);
        assert_eq!(ram[0x1ff2], 0x02);

        // Re-arm $2FFFF2 with bit 7 set via RAM, then trigger via byte write at $2FFFF0 = $55.
        ram[0x1ff2] = 0x82;
        ram[0x1ff3] = 0x34;
        pvc.write(&mut ram, 0x2f_fff0, false, 0, 0x55);
        assert_eq!(pvc.bank_base(), 0x10_0000 + 0x82_3455);
        assert_eq!(ram[0x1ff0], 0x54);
        assert_eq!(ram[0x1ff1], 0xa0);
        assert_eq!(ram[0x1ff2], 0x02);
        assert_eq!(ram[0x1ff3], 0x34);
        // Past end of P reads $00 with no side effects.
        assert_eq!(pvc.read_byte(&p, &ram, 0x20_0000), 0x00);

        // Mid-operation Pod round-trip preserves bank_base.
        pvc = round_trip(pvc);
        assert_eq!(pvc.bank_base(), 0x10_0000 + 0x82_3455);

        // Triggering again at $2FFFFF uses the masked RAM values ($02, $34, $54).
        pvc.write(&mut ram, 0x2f_ffff, false, 0, 0xee);
        assert_eq!(pvc.bank_base(), 0x12_3454);
        assert_eq!(ram[0x1fff], 0xee);
        assert_eq!(pvc.read_byte(&p, &ram, 0x20_0000), 0x44);
        assert_eq!(pvc.read_byte(&p, &ram, 0x20_0001), 0x55);
        assert_eq!(pvc.read_byte(&p, &ram, 0x20_0002), 0x66);
        assert_eq!(pvc.peek_byte(&p, &ram, 0x20_0002), 0x66);
        assert_eq!(pvc.read_byte(&p, &ram, 0x2f_e000), ram[0]);

        // Out-of-range bank_base is rejected by Pod::get.
        let bad = 0x000f_ffff_u32.to_be_bytes();
        let mut slice = bad.as_slice();
        let mut decoded = PvcDevice::power_on();
        assert_eq!(decoded.get(&mut slice), Err(StateError::InvalidScalar));
    }

    #[test]
    fn protection_state_validation_rejects_inactive_devices_and_disabled_hack_firing() {
        let clean = ProtectionState::power_on();
        for kind in [
            ProtectionKind::None,
            ProtectionKind::ProCt0,
            ProtectionKind::Kof98Overlay,
            ProtectionKind::MslugxSerial,
            ProtectionKind::Pvc,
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
        assert!(!with_ct0.valid_for(ProtectionKind::Pvc, true));

        let mut with_pvc = ProtectionState::power_on();
        let _ = with_pvc.pvc.apply_bank_switch(0x10, 0x02, 0x34);
        assert!(with_pvc.valid_for(ProtectionKind::Pvc, true));
        assert!(!with_pvc.valid_for(ProtectionKind::None, true));
        assert!(!with_pvc.valid_for(ProtectionKind::ProCt0, true));
        assert!(!with_pvc.valid_for(ProtectionKind::Kof98Overlay, true));
        assert!(!with_pvc.valid_for(ProtectionKind::MslugxSerial, true));

        let mut with_mslugx = ProtectionState::power_on();
        with_mslugx.mslugx.write(0x2f_ffe2, true, 0x0fff);
        let _ = with_mslugx.mslugx.read_word(&[], 1, true);
        assert!(with_mslugx.mslugx.workram_hack_fired());
        assert!(with_mslugx.valid_for(ProtectionKind::MslugxSerial, true));
        assert!(!with_mslugx.valid_for(ProtectionKind::MslugxSerial, false));
        assert!(!with_mslugx.valid_for(ProtectionKind::None, true));
    }
}
