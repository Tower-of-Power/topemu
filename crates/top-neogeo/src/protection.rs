// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge runtime protection devices: `NEO-SMA`, `NEO-PVC`,
//! `PRO-CT0`, KOF98 header overlay, and Metal Slug X serial protection
//! (S-NG-PROT R1–R5; I-NG-PROT1, I-NG-PVC1 #921, I-NG-SMA1 #914).
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridges that carry runtime protection devices:
//!
//! - `kof99*`, `garou*`, `mslug3*`, `kof2000`: `NEO-SMA` \[7]\[8]
//! - `mslug5`, `mslug5h`, `svc`, `kof2003`, `kof2003h`: `NEO-PVC` \[9]
//! - `fatfury2`, `ssideki`: `PRO-CT0` / `ALPHA-8921` / `SNK-9201` on `PROG-G2` \[1]\[2]
//! - `kof98`, `kof98a`, `kof98k`, `kof98ka`: `PROGSF1` header overlay \[3]
//! - `mslugx`: `PROGEOP` serial protection \[4]
//!
//! The static load-time P descrambles live in `top-content::neogeo::{kof98, pvc, sma}`,
//! outside the core.
//!
//! # Overview
//!
//! Each device claims its documented 68000 addresses in the cartridge windows
//! (`top_neogeo::map`). Addresses not claimed by the fitted device keep plain
//! cartridge behaviour (`top_cart::neogeo::PWindows`). Device scalar state lives
//! in [`ProtectionState`], stored in the cartridge slot state chunk (`NGCR` v4);
//! `NEO-PVC`'s 8 KiB volatile cartridge RAM is stored as `NCS0` memory block
//! key 1 in `top-core`.
//!
//! # Register / port map (68000 side)
//!
//! ```text
//! Device        Address             Access        Function
//! SmaDevice     $2FE446..=$2FE447   read (w/b)    ID register: $9A37 ($9A even, $37 odd)
//! SmaDevice     per-variant RNG     read (w/b)    16-bit LFSR (value before step, advances once)
//! SmaDevice     per-variant bank    write (word)  6-bit selector index into 64-entry P offset table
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
//! 0. **`NEO-SMA` ID, RNG, banks and reset (S-NG-PROT R1, quirks 24–29).**
//!    - **ID register.** Word read at `$2FE446` returns `$9A37`; byte reads
//!      return `$9A` at `$2FE446` and `$37` at `$2FE447`. Confidence:
//!      `consensus (MAME, FBNeo)` \[7]\[8].
//!    - **RNG.** 16-bit LFSR reset to `$2345`. Reads at either variant RNG
//!      address (`kof99`: `$2FFFF8`/`$2FFFFA`; `garou`/`garouh`:
//!      `$2FFFCC`/`$2FFFF0`; `kof2000`: `$2FFFD8`/`$2FFFDA`; `mslug3`/`mslug3a`:
//!      none) return the pre-step value (matching big-endian byte lane on byte
//!      reads) and then advance once: shift left by 1 with bit 0 set to the XOR
//!      of old bits 2, 3, 5, 6, 7, 11, 12 and 15. Confidence: `consensus (MAME,
//!      FBNeo, Geolith)` for seed and polynomial; MAME/`FBNeo` contract for
//!      pre-step return, byte reads and `mslug3` having no RNG \[5]\[6]\[7]\[8].
//!    - **Bank register.** Only word writes to the variant register (`kof99`:
//!      `$2FFFF0`; `garou`/`garouh`: `$2FFFC0`; `mslug3`/`mslug3a`: `$2FFFE4`;
//!      `kof2000`: `$2FFFEC`) update the bank index; byte writes are ignored.
//!      Six selected bits (MSB to LSB) index a 64-entry byte-offset table
//!      relative to `$100000` (unlisted trailing entries are `$000000`, so they
//!      map `$100000`). Confidence: `consensus (MAME, FBNeo, Geolith)` for
//!      selector bits and populated tables; MAME contract for trailing entries
//!      and leaving the plain latch active on other `$2FFFF0..=$2FFFFF`
//!      addresses (quirk 28) \[5]\[6]\[7]\[8].
//!    - **Reset.** Resets RNG to `$2345`, bank index to `0` (`$100000`), and
//!      clears plain-latch override (quirk 27).
//!    - **No RNG window collision.** On `garou`/`garouh`, reads of `$2FFFF0`
//!      return the LFSR and never select a bank (quirk 29).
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
//!
//!    Reads in `$2FE000..=$2FFFFF` return RAM bytes with no side effects. Reads
//!    in `$200000..=$2FDFFF` map to `P[bank_base + (addr - $200000)]`, returning
//!    `$00` past the end of P. Confidence: `consensus (MAME, FBNeo, Geolith)`
//!    for RAM-first ordering, colour conversion and bank formula; MAME contract
//!    for trigger ranges and unmasked base \[5]\[6]\[7].
//!
//! # Known unknowns
//!
//! - U-2431: `NEO-SMA` random numbers (per-title sequence, byte reads, value
//!   before/after step, `mslug3` addresses, seed on soft reset).
//! - U-2432: `NEO-SMA` register decode (bank register width/lanes, unlisted
//!   indices, whether plain latch stays live, ID mirrors).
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
//! 5. Geolith board handlers (`ref: Geolith@b165a0d:src/geo_m68k.c:57,89-121,247-389,492-528,555-617,1287`; `src/geo_sma.h:36-126`).
//! 6. `FBNeo` driver (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:2035-2200,4624-4760,7070-7146,7404-7516,7592-8576`).
//! 7. MAME SMA (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_sma.cpp:24-27,172-349`; `src/mame/snk/neogeo.cpp:1442-1476`).
//! 8. S-NG-PROT specification (`crates/top-cart/src/neogeo/protection.rs:792-976`).
//! 9. MAME `NEO-PVC` (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_pvc.cpp:33-94`).

use top_bus::HackId;
use top_cart::neogeo::{MIB, PWindows, ProtectionKind, SmaVariant};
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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

impl Default for ProCt0 {
    fn default() -> Self {
        Self::power_on()
    }
}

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
        let (first, second) = if h {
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
            (second, first)
        } else {
            (first, second)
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Kof98Overlay {
    state: Kof98OverlayState,
}

pod_struct!(Kof98Overlay {
    1 => state: Kof98OverlayState,
});

impl Default for Kof98Overlay {
    fn default() -> Self {
        Self::power_on()
    }
}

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
        self.try_write(addr, word, value);
    }

    /// Apply a command and report whether it was decoded.
    pub fn try_write(&mut self, addr: u32, word: bool, value: u16) -> bool {
        if !word || (addr & 0xff_ffff) != Self::CONTROL_ADDR {
            return false;
        }
        self.state = match value {
            Self::CMD_CHALLENGE => Kof98OverlayState::Challenge,
            Self::CMD_HEADER => Kof98OverlayState::Header,
            _ => return false,
        };
        true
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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

impl Default for MslugxSerial {
    fn default() -> Self {
        Self::power_on()
    }
}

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
        self.try_write(addr, word, value);
    }

    /// Apply a serial register write and report whether it was decoded.
    pub fn try_write(&mut self, addr: u32, word: bool, value: u16) -> bool {
        if !word || !Self::claims(addr) {
            return false;
        }
        match addr & 0x0f {
            0x0 => self.command = 0,
            0x2 | 0x4 => self.command |= value,
            0xa => {
                self.command = 0;
                self.counter = 0;
            }
            _ => return false,
        }
        true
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
            Self::CMD_WORKRAM if workram_hack_enabled => {
                self.workram_hack_fired = true;
                Self::stream_bit(p, work_ram_index.wrapping_sub(1))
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

/// Per-variant `NEO-SMA` register addresses, selector bit list and 64-entry
/// banked P offset table (S-NG-PROT R1, quirks 24–26) \[7]\[8].
struct SmaParams {
    /// Word-aligned bank register address in `$200000..=$2FFFFF`.
    bank_reg: u32,
    /// Optional pair of word-aligned RNG read addresses.
    rng_addrs: Option<(u32, u32)>,
    /// Six bit positions extracted from the bank word (index bit 5 MSB to bit 0 LSB).
    selector_bits: [u8; 6],
    /// 64-entry byte-offset table relative to `$100000` (trailing entries are `0`).
    bank_offsets: [u32; 64],
}

/// Hardware-fact `NEO-SMA` tables indexed by [`SmaVariant::index`] \[5]\[6]\[7]\[8].
const SMA_TABLE: [SmaParams; 6] = [
    // kof99: 33 populated entries; indices 33..63 are $000000.
    SmaParams {
        bank_reg: 0x2f_fff0,
        rng_addrs: Some((0x2f_fff8, 0x2f_fffa)),
        selector_bits: [5, 12, 10, 8, 6, 14],
        bank_offsets: [
            0x00_0000, 0x10_0000, 0x20_0000, 0x30_0000, // 00..03
            0x3c_c000, 0x4c_c000, 0x3f_2000, 0x4f_2000, // 04..07
            0x40_7800, 0x50_7800, 0x40_d000, 0x50_d000, // 08..11
            0x41_7800, 0x51_7800, 0x42_0800, 0x52_0800, // 12..15
            0x42_4800, 0x52_4800, 0x42_9000, 0x52_9000, // 16..19
            0x42_e800, 0x52_e800, 0x43_1800, 0x53_1800, // 20..23
            0x54_d000, 0x55_1000, 0x56_7000, 0x59_2800, // 24..27
            0x58_8800, 0x58_1800, 0x59_9800, 0x59_4800, // 28..31
            0x59_8000, 0x00_0000, 0x00_0000, 0x00_0000, // 32..35
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 36..39
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 40..43
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 44..47
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 48..51
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 52..55
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 56..59
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 60..63
        ],
    },
    // garou: 55 populated entries; indices 55..63 are $000000.
    SmaParams {
        bank_reg: 0x2f_ffc0,
        rng_addrs: Some((0x2f_ffcc, 0x2f_fff0)),
        selector_bits: [12, 14, 6, 7, 9, 5],
        bank_offsets: [
            0x00_0000, 0x10_0000, 0x20_0000, 0x30_0000, // 00..03
            0x28_0000, 0x38_0000, 0x2d_0000, 0x3d_0000, // 04..07
            0x2f_0000, 0x3f_0000, 0x40_0000, 0x50_0000, // 08..11
            0x42_0000, 0x52_0000, 0x44_0000, 0x54_0000, // 12..15
            0x49_8000, 0x59_8000, 0x4a_0000, 0x5a_0000, // 16..19
            0x4a_8000, 0x5a_8000, 0x4b_0000, 0x5b_0000, // 20..23
            0x4b_8000, 0x5b_8000, 0x4c_0000, 0x5c_0000, // 24..27
            0x4c_8000, 0x5c_8000, 0x4d_0000, 0x5d_0000, // 28..31
            0x45_8000, 0x55_8000, 0x46_0000, 0x56_0000, // 32..35
            0x46_8000, 0x56_8000, 0x47_0000, 0x57_0000, // 36..39
            0x47_8000, 0x57_8000, 0x48_0000, 0x58_0000, // 40..43
            0x48_8000, 0x58_8000, 0x49_0000, 0x59_0000, // 44..47
            0x5d_0000, 0x5d_8000, 0x5e_0000, 0x5e_8000, // 48..51
            0x5f_0000, 0x5f_8000, 0x60_0000, 0x00_0000, // 52..55
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 56..59
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 60..63
        ],
    },
    // garouh: 55 non-zero entries; indices 55..63 are $000000.
    SmaParams {
        bank_reg: 0x2f_ffc0,
        rng_addrs: Some((0x2f_ffcc, 0x2f_fff0)),
        selector_bits: [13, 11, 2, 14, 8, 4],
        bank_offsets: [
            0x00_0000, 0x10_0000, 0x20_0000, 0x30_0000, // 00..03
            0x28_0000, 0x38_0000, 0x2d_0000, 0x3d_0000, // 04..07
            0x2c_8000, 0x3c_8000, 0x40_0000, 0x50_0000, // 08..11
            0x42_0000, 0x52_0000, 0x44_0000, 0x54_0000, // 12..15
            0x59_8000, 0x69_8000, 0x5a_0000, 0x6a_0000, // 16..19
            0x5a_8000, 0x6a_8000, 0x5b_0000, 0x6b_0000, // 20..23
            0x5b_8000, 0x6b_8000, 0x5c_0000, 0x6c_0000, // 24..27
            0x5c_8000, 0x6c_8000, 0x5d_0000, 0x6d_0000, // 28..31
            0x45_8000, 0x55_8000, 0x46_0000, 0x56_0000, // 32..35
            0x46_8000, 0x56_8000, 0x47_0000, 0x57_0000, // 36..39
            0x47_8000, 0x57_8000, 0x48_0000, 0x58_0000, // 40..43
            0x48_8000, 0x58_8000, 0x49_0000, 0x59_0000, // 44..47
            0x5d_8000, 0x6d_8000, 0x5e_0000, 0x6e_0000, // 48..51
            0x5e_8000, 0x6e_8000, 0x6e_8000, 0x00_0000, // 52..55
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 56..59
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 60..63
        ],
    },
    // mslug3: 49 populated entries; indices 49..63 are $000000; no RNG addresses.
    SmaParams {
        bank_reg: 0x2f_ffe4,
        rng_addrs: None,
        selector_bits: [9, 3, 6, 15, 12, 14],
        bank_offsets: [
            0x00_0000, 0x02_0000, 0x04_0000, 0x06_0000, // 00..03
            0x07_0000, 0x09_0000, 0x0b_0000, 0x0d_0000, // 04..07
            0x0e_0000, 0x0f_0000, 0x12_0000, 0x13_0000, // 08..11
            0x14_0000, 0x15_0000, 0x18_0000, 0x19_0000, // 12..15
            0x1a_0000, 0x1b_0000, 0x1e_0000, 0x1f_0000, // 16..19
            0x20_0000, 0x21_0000, 0x24_0000, 0x25_0000, // 20..23
            0x26_0000, 0x27_0000, 0x2a_0000, 0x2b_0000, // 24..27
            0x2c_0000, 0x2d_0000, 0x30_0000, 0x31_0000, // 28..31
            0x32_0000, 0x33_0000, 0x36_0000, 0x37_0000, // 32..35
            0x38_0000, 0x39_0000, 0x3c_0000, 0x3d_0000, // 36..39
            0x40_0000, 0x41_0000, 0x44_0000, 0x45_0000, // 40..43
            0x46_0000, 0x47_0000, 0x4a_0000, 0x4b_0000, // 44..47
            0x4c_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 48..51
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 52..55
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 56..59
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 60..63
        ],
    },
    // mslug3a: 49 populated entries; indices 49..63 are $000000; no RNG addresses.
    SmaParams {
        bank_reg: 0x2f_ffe4,
        rng_addrs: None,
        selector_bits: [11, 12, 6, 1, 3, 15],
        bank_offsets: [
            0x00_0000, 0x03_0000, 0x04_0000, 0x07_0000, // 00..03
            0x08_0000, 0x0a_0000, 0x0c_0000, 0x0e_0000, // 04..07
            0x0f_0000, 0x10_0000, 0x13_0000, 0x14_0000, // 08..11
            0x15_0000, 0x16_0000, 0x19_0000, 0x1a_0000, // 12..15
            0x1b_0000, 0x1c_0000, 0x1f_0000, 0x20_0000, // 16..19
            0x21_0000, 0x22_0000, 0x25_0000, 0x26_0000, // 20..23
            0x27_0000, 0x28_0000, 0x2b_0000, 0x2c_0000, // 24..27
            0x2d_0000, 0x2e_0000, 0x31_0000, 0x32_0000, // 28..31
            0x33_0000, 0x34_0000, 0x37_0000, 0x38_0000, // 32..35
            0x39_0000, 0x3a_0000, 0x3d_0000, 0x3e_0000, // 36..39
            0x40_0000, 0x41_0000, 0x44_0000, 0x45_0000, // 40..43
            0x46_0000, 0x47_0000, 0x4a_0000, 0x4b_0000, // 44..47
            0x4c_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 48..51
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 52..55
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 56..59
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 60..63
        ],
    },
    // kof2000: 36 populated entries; indices 36..63 are $000000.
    SmaParams {
        bank_reg: 0x2f_ffec,
        rng_addrs: Some((0x2f_ffd8, 0x2f_ffda)),
        selector_bits: [5, 10, 3, 7, 14, 15],
        bank_offsets: [
            0x00_0000, 0x10_0000, 0x20_0000, 0x30_0000, // 00..03
            0x3f_7800, 0x4f_7800, 0x3f_f800, 0x4f_f800, // 04..07
            0x40_7800, 0x50_7800, 0x40_f800, 0x50_f800, // 08..11
            0x41_6800, 0x51_6800, 0x41_d800, 0x51_d800, // 12..15
            0x42_4000, 0x52_4000, 0x52_3800, 0x62_3800, // 16..19
            0x52_6000, 0x62_6000, 0x52_8000, 0x62_8000, // 20..23
            0x52_a000, 0x62_a000, 0x52_b800, 0x62_b800, // 24..27
            0x52_d000, 0x62_d000, 0x52_e800, 0x62_e800, // 28..31
            0x61_8000, 0x61_9000, 0x61_a000, 0x61_a800, // 32..35
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 36..39
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 40..43
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 44..47
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 48..51
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 52..55
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 56..59
            0x00_0000, 0x00_0000, 0x00_0000, 0x00_0000, // 60..63
        ],
    },
];

/// `NEO-SMA` runtime protection device: ID register, 16-bit LFSR RNG and
/// banked P window (S-NG-PROT R1, quirks 24–29, U-2431, U-2432).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmaDevice {
    rng: u16,
    bank_index: u8,
    plain_latch_active: bool,
}

impl Default for SmaDevice {
    fn default() -> Self {
        Self::power_on()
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

pod_struct!(SmaDevice {
    1 => rng: u16,
    2 => bank_index: u8 => 0..64,
    3 => plain_latch_active: bool,
});

impl SmaDevice {
    /// Fixed 68000 word address of the `NEO-SMA` ID register (quirk 24).
    pub const ID_ADDR: u32 = 0x2f_e446;
    /// Fixed 16-bit ID returned at [`Self::ID_ADDR`] (big-endian `$9A`, `$37`).
    pub const ID_VALUE: u16 = 0x9a37;
    /// Reset seed of the 16-bit LFSR random number generator (quirks 25, 27).
    pub const RESET_RNG: u16 = 0x2345;

    /// Power-on and reset state: LFSR at `$2345`, bank index `0` (`$100000`),
    /// plain latch inactive (quirk 27).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            rng: Self::RESET_RNG,
            bank_index: 0,
            plain_latch_active: false,
        }
    }

    /// Restore reset state (quirk 27).
    pub fn reset(&mut self) {
        *self = Self::power_on();
    }

    /// Whether the device is at its power-on / reset state.
    #[must_use]
    pub const fn is_power_on(self) -> bool {
        self.rng == Self::RESET_RNG && self.bank_index == 0 && !self.plain_latch_active
    }

    /// Current 16-bit LFSR state without advancing it.
    #[must_use]
    pub const fn rng(self) -> u16 {
        self.rng
    }

    /// Current 6-bit bank table index (`0..64`).
    #[must_use]
    pub const fn bank_index(self) -> u8 {
        self.bank_index
    }

    /// Whether a write to another address in `$2FFFF0..=$2FFFFF` selected the
    /// plain P bank latch (S-NG-PROT quirk 28, MAME contract).
    #[must_use]
    pub const fn plain_latch_active(self) -> bool {
        self.plain_latch_active
    }

    /// Record whether the plain P bank latch overrides the SMA bank offset
    /// (S-NG-PROT quirk 28).
    pub fn set_plain_latch(&mut self, active: bool) {
        self.plain_latch_active = active;
    }

    /// Whether `addr` (masked to 24 bits) hits either byte of `$2FE446..=$2FE447`.
    #[must_use]
    pub const fn claims_id(addr: u32) -> bool {
        let masked = addr & 0xff_ffff;
        masked == Self::ID_ADDR || masked == (Self::ID_ADDR | 1)
    }

    /// Read one side-effect-free byte of the ID register, if `addr` hits it.
    #[must_use]
    pub const fn id_byte(addr: u32) -> Option<u8> {
        let masked = addr & 0xff_ffff;
        let [hi, lo] = Self::ID_VALUE.to_be_bytes();
        if masked == Self::ID_ADDR {
            Some(hi)
        } else if masked == (Self::ID_ADDR | 1) {
            Some(lo)
        } else {
            None
        }
    }

    /// Word addresses that interrupt the banked program mapping.
    #[must_use]
    pub const fn rng_addresses(variant: SmaVariant) -> Option<(u32, u32)> {
        SMA_TABLE[variant.index()].rng_addrs
    }

    /// Whether `addr` (masked to 24 bits) hits either byte of a variant's RNG
    /// read addresses (always `false` for `mslug3` and `mslug3a`).
    #[must_use]
    pub const fn claims_rng(variant: SmaVariant, addr: u32) -> bool {
        let masked = addr & 0xff_fffe;
        match Self::rng_addresses(variant) {
            Some((a, b)) => masked == a || masked == b,
            None => false,
        }
    }

    /// Whether `addr` (masked to 24 bits) hits either byte of a variant's bank
    /// register word.
    #[must_use]
    pub const fn claims_bank_reg(variant: SmaVariant, addr: u32) -> bool {
        (addr & 0xff_fffe) == SMA_TABLE[variant.index()].bank_reg
    }

    /// Bank register word address for `variant`.
    #[must_use]
    pub const fn bank_reg_addr(variant: SmaVariant) -> u32 {
        SMA_TABLE[variant.index()].bank_reg
    }

    /// Extract the 6-bit bank table index from a written 16-bit bank word
    /// (MSB-to-LSB bit selector list, quirk 26).
    #[must_use]
    pub const fn extract_bank_index(variant: SmaVariant, value: u16) -> u8 {
        let bits = SMA_TABLE[variant.index()].selector_bits;
        let mut index = 0_u8;
        let mut i = 0_usize;
        while i < 6 {
            let bit = (value >> bits[i]) & 1;
            index = (index << 1) | (bit.to_le_bytes()[0]);
            i += 1;
        }
        index
    }

    /// Byte offset relative to `$100000` for the current bank index (quirk 26).
    #[must_use]
    pub const fn bank_offset(self, variant: SmaVariant) -> usize {
        SMA_TABLE[variant.index()].bank_offsets[self.bank_index as usize] as usize
    }

    /// Absolute normalized P byte offset mapped to `$200000` by the SMA bank
    /// register (`$100000 + table[index]`, quirk 26).
    #[must_use]
    pub const fn banked_base(self, variant: SmaVariant) -> usize {
        MIB + self.bank_offset(variant)
    }

    /// Read the 16-bit LFSR RNG value (pre-step) and advance it once (quirk 25).
    pub fn read_rng_word(&mut self) -> u16 {
        let current = self.rng;
        let feedback = ((current >> 2)
            ^ (current >> 3)
            ^ (current >> 5)
            ^ (current >> 6)
            ^ (current >> 7)
            ^ (current >> 11)
            ^ (current >> 12)
            ^ (current >> 15))
            & 1;
        self.rng = (current << 1) | feedback;
        current
    }

    /// Read either byte lane of an RNG word address, advancing the LFSR once
    /// and returning the matching big-endian byte (quirk 25).
    pub fn read_rng_byte(&mut self, addr: u32) -> u8 {
        let [hi, lo] = self.read_rng_word().to_be_bytes();
        if addr & 1 == 0 { hi } else { lo }
    }

    /// Apply a write to the variant's bank register. Byte writes are ignored;
    /// word writes extract the 6-bit index and deactivate plain-latch override
    /// (quirks 26, 28).
    pub fn write_bank(&mut self, variant: SmaVariant, word: bool, value: u16) {
        if word {
            self.bank_index = Self::extract_bank_index(variant, value);
            self.plain_latch_active = false;
        }
    }

    /// Read one byte from the SMA-banked window `$200000..=$2FFFFF` (quirk 26).
    #[must_use]
    pub fn read_banked(self, variant: SmaVariant, p: &[u8], addr: u32) -> u8 {
        let offset = self.banked_base(variant) + PWindows::window_offset(addr);
        p.get(offset).copied().unwrap_or(0)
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

    /// PVC RAM takes precedence over P for both reads and writes.
    #[must_use]
    pub fn ram_offset(addr: u32) -> Option<usize> {
        let masked = addr & 0xff_ffff;
        (Self::RAM_START..=Self::RAM_END)
            .contains(&masked)
            .then(|| (masked - Self::RAM_START) as usize)
    }

    /// Read one byte from `$200000..=$2FFFFF` with no side effects (quirk 30).
    ///
    /// `$2FE000..=$2FFFFF` reads `ram`; `$200000..=$2FDFFF` reads
    /// `p[bank_base + (addr - $200000)]`, returning `$00` past the end of `p`.
    #[must_use]
    pub fn read_byte(self, p: &[u8], ram: &[u8], addr: u32) -> u8 {
        let masked = addr & 0xff_ffff;
        if let Some(offset) = Self::ram_offset(masked) {
            return ram.get(offset).copied().unwrap_or(0);
        }
        if (Self::BANK_WINDOW_START..=Self::BANK_WINDOW_END).contains(&masked) {
            let rel = PWindows::window_offset(masked);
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
    ///
    /// # Panics
    ///
    /// Panics if `ram` is shorter than [`Self::RAM_BYTES`].
    pub fn write(&mut self, ram: &mut [u8], addr: u32, word: bool, hi: u8, lo: u8) {
        assert!(ram.len() >= Self::RAM_BYTES, "PVC RAM must be 8 KiB");
        let masked = addr & 0xff_ffff;
        let trigger_addr = if word { masked & !1 } else { masked };
        let Some(offset) = Self::ram_offset(trigger_addr) else {
            return;
        };
        if word {
            ram[offset] = hi;
            ram[offset | 1] = lo;
        } else {
            ram[offset] = lo;
        }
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
/// (`NGCR` v4, S-NG-PROT R1–R5).
///
/// Only the device named by the cartridge's [`ProtectionKind`] mutates at run
/// time; inactive devices remain at their power-on state and [`Self::valid_for`]
/// enforces that invariant on state restore. `NEO-PVC`'s 8 KiB volatile RAM
/// lives in the slot's `NCS0` memory block key 1 in `top-core`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProtectionState {
    pub pro_ct0: ProCt0,
    pub kof98: Kof98Overlay,
    pub mslugx: MslugxSerial,
    pub pvc: PvcDevice,
    pub sma: SmaDevice,
}

pod_struct!(ProtectionState {
    1 => pro_ct0: ProCt0,
    2 => kof98: Kof98Overlay,
    3 => mslugx: MslugxSerial,
    4 => pvc: PvcDevice,
    5 => sma: SmaDevice,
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
            sma: SmaDevice::power_on(),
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
                    && self.sma.is_power_on()
            }
            ProtectionKind::ProCt0 => {
                self.kof98.is_power_on()
                    && self.mslugx.is_power_on()
                    && self.pvc.is_power_on()
                    && self.sma.is_power_on()
            }
            ProtectionKind::Kof98Overlay => {
                self.pro_ct0.is_power_on()
                    && self.mslugx.is_power_on()
                    && self.pvc.is_power_on()
                    && self.sma.is_power_on()
            }
            ProtectionKind::MslugxSerial => {
                self.pro_ct0.is_power_on()
                    && self.kof98.is_power_on()
                    && self.pvc.is_power_on()
                    && self.sma.is_power_on()
                    && (workram_hack_enabled || !self.mslugx.workram_hack_fired())
            }
            ProtectionKind::Pvc => {
                self.pro_ct0.is_power_on()
                    && self.kof98.is_power_on()
                    && self.mslugx.is_power_on()
                    && self.sma.is_power_on()
                    && self.pvc.valid()
            }
            ProtectionKind::SmaKof99
            | ProtectionKind::SmaGarou
            | ProtectionKind::SmaGarouh
            | ProtectionKind::SmaMslug3
            | ProtectionKind::SmaMslug3a
            | ProtectionKind::SmaKof2000 => {
                self.pro_ct0.is_power_on()
                    && self.kof98.is_power_on()
                    && self.mslugx.is_power_on()
                    && self.pvc.is_power_on()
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
    fn sma_id_rng_mid_sequence_restore_and_bank_tables() {
        // ID register (quirk 24): $9A37, big-endian byte reads $9A / $37.
        assert!(SmaDevice::claims_id(0x2f_e446));
        assert!(SmaDevice::claims_id(0x2f_e447));
        assert!(!SmaDevice::claims_id(0x2f_e448));
        assert_eq!(SmaDevice::id_byte(0x2f_e446), Some(0x9a));
        assert_eq!(SmaDevice::id_byte(0x2f_e447), Some(0x37));
        assert_eq!(SmaDevice::id_byte(0x2f_e448), None);

        // RNG LFSR sequence from reset seed $2345 (quirk 25, pre-step return).
        let mut dev = SmaDevice::power_on();
        assert!(dev.is_power_on());
        assert_eq!(dev.rng(), 0x2345);
        assert_eq!(dev.read_rng_word(), 0x2345);
        assert_eq!(dev.read_rng_word(), 0x468a);
        // Save and restore mid-sequence preserves exact continuation.
        let mut dev = round_trip(dev);
        assert_eq!(dev.rng(), 0x8d14);
        // Byte reads advance once and return matching big-endian lane.
        assert_eq!(dev.read_rng_byte(0x2f_fff8), 0x8d); // old $8D14 -> new $1A29
        assert_eq!(dev.read_rng_byte(0x2f_fffb), 0x29); // old $1A29 -> new $3452
        assert_eq!(dev.read_rng_word(), 0x3452);

        // Reset restores RNG to $2345, bank_index to 0, plain_latch_active to false.
        dev.write_bank(SmaVariant::Kof99, true, 1 << 14); // bit 0 of index -> 1
        assert_eq!(dev.bank_index(), 1);
        dev.set_plain_latch(true);
        dev.reset();
        assert!(dev.is_power_on());
        assert_eq!(dev.rng(), 0x2345);
        assert_eq!(dev.bank_index(), 0);
        assert!(!dev.plain_latch_active());

        // Address decode per variant, including garou $2FFFF0 RNG and mslug3 no RNG.
        assert!(SmaDevice::claims_rng(SmaVariant::Kof99, 0x2f_fff8));
        assert!(SmaDevice::claims_rng(SmaVariant::Kof99, 0x2f_fffb));
        assert!(SmaDevice::claims_rng(SmaVariant::Garou, 0x2f_ffcc));
        assert!(SmaDevice::claims_rng(SmaVariant::Garou, 0x2f_fff0));
        assert!(SmaDevice::claims_rng(SmaVariant::Garouh, 0x2f_fff1));
        assert!(!SmaDevice::claims_rng(SmaVariant::Mslug3, 0x2f_fff8));
        assert!(!SmaDevice::claims_rng(SmaVariant::Mslug3a, 0x2f_fffa));
        assert!(SmaDevice::claims_rng(SmaVariant::Kof2000, 0x2f_ffd8));
        assert!(SmaDevice::claims_rng(SmaVariant::Kof2000, 0x2f_ffdb));

        // Bank writes are word-only; byte writes are ignored (quirk 26).
        let mut bank_dev = SmaDevice::power_on();
        bank_dev.write_bank(SmaVariant::Kof99, false, 0xffff);
        assert_eq!(bank_dev.bank_index(), 0);
        // kof99 selector bits MSB..LSB: 5, 12, 10, 8, 6, 14.
        // Build index 0b10_0001 = 33 (first trailing $000000 entry) -> maps $100000.
        let word_33 = (1_u16 << 5) | (1_u16 << 14);
        bank_dev.write_bank(SmaVariant::Kof99, true, word_33);
        assert_eq!(bank_dev.bank_index(), 33);
        assert_eq!(bank_dev.bank_offset(SmaVariant::Kof99), 0);
        assert_eq!(bank_dev.banked_base(SmaVariant::Kof99), MIB);
        // Build index 0b10_0000 = 32 -> $598000 (last populated kof99 entry).
        bank_dev.write_bank(SmaVariant::Kof99, true, 1_u16 << 5);
        assert_eq!(bank_dev.bank_index(), 32);
        assert_eq!(bank_dev.bank_offset(SmaVariant::Kof99), 0x59_8000);
        assert_eq!(bank_dev.banked_base(SmaVariant::Kof99), 0x69_8000);

        // Verify table[0] == 0 and all banked windows stay strictly inside 9 MiB.
        for &variant in &SmaVariant::ALL {
            assert_eq!(
                SMA_TABLE[variant.index()].bank_offsets[0],
                0,
                "{variant:?} table[0]"
            );
            for (idx, &offset) in SMA_TABLE[variant.index()].bank_offsets.iter().enumerate() {
                assert!(
                    MIB + (offset as usize) + MIB <= 9 * MIB,
                    "{variant:?} entry {idx} exceeds 9 MiB"
                );
            }
        }
        // garouh max offset is $6E8000 -> window end $8E8000 < $900000.
        assert_eq!(
            SMA_TABLE[SmaVariant::Garouh.index()].bank_offsets[54],
            0x6e_8000
        );
        assert_eq!(SMA_TABLE[SmaVariant::Garouh.index()].bank_offsets[55], 0);
        assert_eq!(
            SMA_TABLE[SmaVariant::Garou.index()].bank_offsets[54],
            0x60_0000
        );
        assert_eq!(SMA_TABLE[SmaVariant::Garou.index()].bank_offsets[55], 0);
        assert_eq!(
            SMA_TABLE[SmaVariant::Mslug3.index()].bank_offsets[48],
            0x4c_0000
        );
        assert_eq!(SMA_TABLE[SmaVariant::Mslug3.index()].bank_offsets[49], 0);
        assert_eq!(
            SMA_TABLE[SmaVariant::Mslug3a.index()].bank_offsets[48],
            0x4c_0000
        );
        assert_eq!(SMA_TABLE[SmaVariant::Mslug3a.index()].bank_offsets[49], 0);
        assert_eq!(
            SMA_TABLE[SmaVariant::Kof2000.index()].bank_offsets[35],
            0x61_a800
        );
        assert_eq!(SMA_TABLE[SmaVariant::Kof2000.index()].bank_offsets[36], 0);
    }

    #[test]
    fn sma_device_rejects_out_of_range_bank_index_on_decode() {
        // Wire layout: rng (u16 BE: 2 bytes) + bank_index (u8: 1 byte) + plain_latch (u8: 1 byte).
        let bad = [0x23, 0x45, 64, 0];
        let mut slice = bad.as_slice();
        let mut dev = SmaDevice::power_on();
        assert_eq!(dev.get(&mut slice), Err(StateError::InvalidScalar));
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
            let byte = ram[off];
            pvc.write(&mut ram, addr, false, 0, byte);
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
            ProtectionKind::SmaKof99,
            ProtectionKind::SmaGarou,
            ProtectionKind::SmaGarouh,
            ProtectionKind::SmaMslug3,
            ProtectionKind::SmaMslug3a,
            ProtectionKind::SmaKof2000,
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
        assert!(!with_ct0.valid_for(ProtectionKind::SmaKof99, true));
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
        assert!(!with_mslugx.valid_for(ProtectionKind::SmaGarou, true));

        let mut with_sma = ProtectionState::power_on();
        let _ = with_sma.sma.read_rng_word();
        assert!(with_sma.valid_for(ProtectionKind::SmaKof99, true));
        assert!(with_sma.valid_for(ProtectionKind::SmaGarou, false));
        assert!(!with_sma.valid_for(ProtectionKind::None, true));
        assert!(!with_sma.valid_for(ProtectionKind::ProCt0, true));
        assert!(!with_sma.valid_for(ProtectionKind::Kof98Overlay, true));
        assert!(!with_sma.valid_for(ProtectionKind::MslugxSerial, true));
    }
}
