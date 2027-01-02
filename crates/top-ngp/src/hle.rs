// SPDX-License-Identifier: MPL-2.0
//! Clean-room high-level emulation (HLE) BIOS support for the Neo Geo Pocket
//! and Neo Geo Pocket Color (ADR-0005 enhancement, ADR-0019).
//!
//! # Overview
//!
//! The optional HLE BIOS lets cartridges boot without a user-supplied 64 KiB
//! SNK firmware dump. It is an ADR-0005 **machine-altering** enhancement: off
//! by default, listed in the run report, and refused under `Hardcore`,
//! `Ranked` and `Verify`.
//!
//! This module owns every part of the HLE BIOS that needs no `top-core`
//! dependency:
//!
//! - the deterministic 64 KiB synthetic system ROM (`$FF0000–$FFFFFF`) with
//!   the system-call vector table at `$FFFE00–$FFFEFF`, the hardware interrupt
//!   vector table at `$FFFF00–$FFFF83` and the minimal `NOP` + `RET`/`RETI`/`HALT`
//!   stubs;
//! - trap address classification ([`trap_at`]);
//! - system-call argument decoders (`VECT_INTLVSET` source routing, BCD alarm
//!   validation);
//! - an original 8×8 bitmap font expanded into K1GE/K2GE 2-bit pattern format
//!   for `VECT_SYSFONTSET` (`$05`);
//! - the default K2GE compatibility greyscale ramp; and
//! - the serializable HLE runtime state ([`Hle`] / [`HleState`], chunk `NHLE`
//!   v1, path `NPHL`), including the 64-byte serial communication rings of
//!   `VECT_COM*` (`$10–$1A`).
//!
//! Hardware integration (boot initialization, CPU/MCU/RTC/KxGE/Flash dispatch
//! and interrupt trampolines) lives in `top-core::ngp::hle`.
//!
//! # Synthetic ROM map
//!
//! ```text
//! Address         Bytes          Purpose
//! $FF0000–$FF0003 00 05 68 FD    Reset / cold-boot trap, fallback HALT loop
//! $FF0010–$FF0012 05 68 FD       Shutdown STOP-mode HALT loop
//! $FF0020–$FF0021 00 07          SWI 1 dispatch trap + RETI
//! $FF0030–$FF0033 00 05 68 FD    NMI (Power) shutdown trap
//! $FF0040–$FF0041 00 07          INT0 (RTC alarm) trap + RETI
//! $FF0044–$FF0045 00 07          INT4 (VBlank) trap + RETI
//! $FF0048–$FF0083 15 × (00 07)   Trampoline traps to RAM hooks $6FB8–$6FFC
//! $FF00FE         07             Default RETI handler for unhooked vectors
//! $FF0100–$FF01FF 64 × (00 0E)   Subroutine call traps + RET for slots $00–$3F
//! $FFFE00–$FFFEFF 64 × LE32      System-call table pointing to $FF0100 + 4*id
//! $FFFF00–$FFFF83 33 × LE32      TMP95C061 reset, SWI and hardware vectors
//! ```
//!
//! # Known limits
//!
//! - No BIOS setup screens, language/clock menus or no-cartridge utility mode.
//! - Limited shutdown and resume: `VECT_SHUTDOWN` and Power NMI complete the
//!   `$B6=$50` + STOP-mode HALT sequence so durable flash saves commit, but
//!   powered-off alarm wake and BIOS resume protocols (`$6F84`/`$6F86`) are
//!   not emulated.
//! - Titles that branch into internal SNK ROM addresses or rely on
//!   undocumented BIOS calls (`$03`, `$0A`, `$0C`, `$0F`) or exact stock BIOS
//!   cycle timing may behave differently from the stock firmware.
//!
//! - `VECT_FLASHERS` refuses a block the fitted chip does not have (RA3 `$FF`),
//!   where the stock Color BIOS erases another block and reports success
//!   (`top-cart::ngp`, §6). A game that retries without a limit then loops on
//!   three register loads and `SWI 1`, so an interrupt soon lands between two
//!   of the loads. If the game's handler makes its own BIOS call, which
//!   overwrites RB3, the game's next request names the handler's value. That
//!   request is valid and is carried out (#5455: block 0 was erased). It is
//!   the game's own register use; the cause there was the wrong chip size.
//!
//! # Known unknowns
//!
//! - `U-1331` — Unnamed BIOS vectors (`$03`, `$0A`, `$0C`, `$0F`), exact error
//!   status encodings and RAM hook slot conventions beyond `$6FC8` and `$6FD0`.
//! - `U-1332` — Stock BIOS power-off retention and resume handshake.
//!
//! # References
//!
//! 1. `top-core::ngp` module header (S-NGP-SYS, #321), §§5–10 (cartridge
//!    header, system work RAM, system-call table `$00–$1A`, shutdown and
//!    K2GE compatibility mode).
//! 2. `top-core::ngp::mcu` module header (#320), interrupt vector map and
//!    RTC alarm rules (§§1–6, 20–21).
//! 3. `top-k2ge` module header (#322), §§3, 5, 7 (2-bit pattern layout,
//!    shade LUTs, K2GE compatibility palette and MODE register).
//! 4. `top-cart::ngp` module header (#324), §§1, 4, 6 (NOR flash block table,
//!    protection and `VECT_FLASH*` calls).
//! 5. ADR-0005 (enhancement classes and integrity claims) and ADR-0019 (NGP
//!    family contracts).

use alloc::{boxed::Box, vec};
use top_state::{MemBlock, Pod, StateError, Stateful};

/// Length of the synthetic system ROM in bytes (64 KiB, `$FF0000–$FFFFFF`).
pub const BIOS_LEN: usize = 0x1_0000;
/// Base address of the system ROM on the TLCS-900/H bus.
pub const BIOS_BASE: u32 = 0x00ff_0000;
/// Start of the 64-entry BIOS system-call pointer table (`$FFFE00`).
pub const CALL_TABLE: u32 = 0x00ff_fe00;
/// Start of the TMP95C061 hardware interrupt and SWI vector table (`$FFFF00`).
pub const VECTOR_TABLE: u32 = 0x00ff_ff00;
/// Number of 4-byte slots in the system-call table (`$00..=$3F`).
pub const CALL_SLOTS: usize = 64;

/// Cold reset / boot trap address.
pub const BOOT_TRAP: u32 = 0x00ff_0000;
/// STOP-mode HALT loop entered by `VECT_SHUTDOWN` and Power NMI.
pub const SHUTDOWN_HALT: u32 = 0x00ff_0010;
/// `SWI 1` system-call dispatch trap (`RETI` sits at `SWI1_TRAP + 1`).
pub const SWI1_TRAP: u32 = 0x00ff_0020;
/// Power `NMI` trap.
pub const NMI_TRAP: u32 = 0x00ff_0030;
/// `INT0` (RTC alarm) trap (`RETI` sits at `ALARM_TRAP + 1`).
pub const ALARM_TRAP: u32 = 0x00ff_0040;
/// `INT4` (`VBlank`) trap (`RETI` sits at `VBLANK_TRAP + 1`).
pub const VBLANK_TRAP: u32 = 0x00ff_0044;
/// Default `RETI` target installed into unused hardware vectors and RAM hooks.
pub const DEFAULT_RETI: u32 = 0x00ff_00fe;
/// First subroutine-call stub address (`$FF0100 + 4 * id`, `RET` at `+ 1`).
pub const CALL_STUB_BASE: u32 = 0x00ff_0100;
/// Stride in bytes between consecutive subroutine-call stubs.
pub const CALL_STUB_STRIDE: u32 = 4;

/// Start of the 18-slot game interrupt-hook table in work RAM (`$6FB8–$6FFF`).
/// Slot 14 (`$6FEC`) is reserved/unwired and retains `DEFAULT_RETI` (see U-1331).
pub const RAM_HOOK_BASE: u32 = 0x0000_6fb8;
/// Number of 4-byte entries in `$6FB8–$6FFF` (17 wired hooks plus reserved `$6FEC`).
pub const RAM_HOOK_SLOTS: usize = 18;
/// Game RTC alarm hook (`INT0`, S-NGP-SYS §8).
pub const RAM_HOOK_ALARM: u32 = 0x0000_6fc8;
/// Game `VBlank` hook (`INT4`).
pub const RAM_HOOK_VBLANK: u32 = 0x0000_6fcc;

/// Capacity in bytes of the BIOS serial transmit and receive rings (S-NGP-SYS §8).
pub const COM_RING_LEN: usize = 64;

/// Hardware interrupt/SWI trampolines that forward straight to a RAM hook in
/// `$6FB8–$6FFF`: `(trap_pc, vector_table_offset, ram_hook_address)`.
pub const HOOK_TRAMPOLINES: [(u32, u8, u32); 15] = [
    (0x00ff_0048, 0x0c, 0x6fb8), // SWI 3
    (0x00ff_004c, 0x10, 0x6fbc), // SWI 4
    (0x00ff_0050, 0x14, 0x6fc0), // SWI 5
    (0x00ff_0054, 0x18, 0x6fc4), // SWI 6
    (0x00ff_0058, 0x30, 0x6fd0), // INT5 (Z80, S-NGP-SYS §4)
    (0x00ff_005c, 0x40, 0x6fd4), // INTT0 (Timer 0 / HBlank)
    (0x00ff_0060, 0x44, 0x6fd8), // INTT1 (Timer 1)
    (0x00ff_0064, 0x48, 0x6fdc), // INTT2 (Timer 2)
    (0x00ff_0068, 0x4c, 0x6fe0), // INTT3 (Timer 3)
    (0x00ff_006c, 0x64, 0x6fe4), // INTTX0 (Serial 0 TX)
    (0x00ff_0070, 0x60, 0x6fe8), // INTRX0 (Serial 0 RX)
    (0x00ff_0074, 0x74, 0x6ff0), // INTTC0 (DMA 0)
    (0x00ff_0078, 0x78, 0x6ff4), // INTTC1 (DMA 1)
    (0x00ff_007c, 0x7c, 0x6ff8), // INTTC2 (DMA 2)
    (0x00ff_0080, 0x80, 0x6ffc), // INTTC3 (DMA 3)
];

// TLCS-900/H 1-byte opcodes verified against `top-tlcs900` tables.
const OP_NOP: u8 = 0x00;
const OP_HALT: u8 = 0x05;
const OP_RETI: u8 = 0x07;
const OP_RET: u8 = 0x0e;
const OP_JR_T: u8 = 0x68;
/// Relative branch offset `-3` (jumps from after `HALT; JR -3` back to `HALT`).
const REL_MINUS_3: u8 = 0xfd;

/// Which HLE trap sits at a given 24-bit PC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trap {
    /// Reset / cold boot (`$FF0000`).
    Boot,
    /// `SWI 1` system-call dispatch (`$FF0020`, `RETI` at `$FF0021`).
    Swi1,
    /// Power button `NMI` (`$FF0030`).
    Nmi,
    /// RTC alarm `INT0` (`$FF0040`, `RETI` at `$FF0041`).
    Alarm,
    /// `VBlank` `INT4` (`$FF0044`, `RETI` at `$FF0045`).
    VBlank,
    /// Generic interrupt/SWI trampoline forwarding to a RAM hook (`$6FB8–$6FFC`).
    Hook(u32),
    /// Subroutine-form system call for table slot `id` (`$FF0100 + 4*id`, `RET` at `+1`).
    Call(u8),
}

/// Classify a 24-bit PC as an HLE BIOS trap, if any.
#[must_use]
pub fn trap_at(pc: u32) -> Option<Trap> {
    let pc = pc & 0x00ff_ffff;
    match pc {
        BOOT_TRAP => Some(Trap::Boot),
        SWI1_TRAP => Some(Trap::Swi1),
        NMI_TRAP => Some(Trap::Nmi),
        ALARM_TRAP => Some(Trap::Alarm),
        VBLANK_TRAP => Some(Trap::VBlank),
        0x00ff_0048..=0x00ff_0080 if pc % 4 == 0 => {
            let idx = ((pc - 0x00ff_0048) / 4) as usize;
            HOOK_TRAMPOLINES
                .get(idx)
                .map(|&(_, _, ram)| Trap::Hook(ram))
        }
        0x00ff_0100..=0x00ff_01fc if pc % 4 == 0 => {
            u8::try_from((pc - CALL_STUB_BASE) / CALL_STUB_STRIDE)
                .ok()
                .map(Trap::Call)
        }
        _ => None,
    }
}

/// The return stub address (`RET` or `RETI`) immediately following a trap.
#[must_use]
pub const fn return_pc(trap: Trap) -> u32 {
    match trap {
        Trap::Swi1 => SWI1_TRAP + 1,
        Trap::Alarm => ALARM_TRAP + 1,
        Trap::VBlank => VBLANK_TRAP + 1,
        Trap::Call(id) => CALL_STUB_BASE + (id as u32) * CALL_STUB_STRIDE + 1,
        Trap::Boot | Trap::Nmi | Trap::Hook(_) => DEFAULT_RETI,
    }
}

/// Build the deterministic 64 KiB synthetic HLE BIOS ROM image (`$FF0000–$FFFFFF`).
///
/// Contains only our own minimal TLCS-900/H trap stubs and vector tables—no
/// third-party code, data or font tables.
#[must_use]
pub fn rom() -> Box<[u8]> {
    let mut image = vec![0xffu8; BIOS_LEN];
    let put_bytes = |img: &mut [u8], addr: u32, bytes: &[u8]| {
        let off = (addr - BIOS_BASE) as usize;
        img[off..off + bytes.len()].copy_from_slice(bytes);
    };
    let put_vec = |img: &mut [u8], addr: u32, target: u32| {
        put_bytes(img, addr, &target.to_le_bytes());
    };

    // Boot trap + fallback HALT loop if no cartridge is fitted.
    put_bytes(
        &mut image,
        BOOT_TRAP,
        &[OP_NOP, OP_HALT, OP_JR_T, REL_MINUS_3],
    );
    // Shutdown STOP-mode HALT loop.
    put_bytes(&mut image, SHUTDOWN_HALT, &[OP_HALT, OP_JR_T, REL_MINUS_3]);
    // SWI 1 dispatch trap + RETI.
    put_bytes(&mut image, SWI1_TRAP, &[OP_NOP, OP_RETI]);
    // Power NMI trap + fallback HALT loop.
    put_bytes(
        &mut image,
        NMI_TRAP,
        &[OP_NOP, OP_HALT, OP_JR_T, REL_MINUS_3],
    );
    // INT0 (RTC alarm) and INT4 (VBlank) traps + RETI.
    put_bytes(&mut image, ALARM_TRAP, &[OP_NOP, OP_RETI]);
    put_bytes(&mut image, VBLANK_TRAP, &[OP_NOP, OP_RETI]);
    // Default RETI handler.
    put_bytes(&mut image, DEFAULT_RETI, &[OP_RETI]);

    // Generic RAM-hook trampolines.
    for &(trap_pc, _, _) in &HOOK_TRAMPOLINES {
        put_bytes(&mut image, trap_pc, &[OP_NOP, OP_RETI]);
    }

    // 64 system-call subroutine stubs ($FF0100 + 4 * id) and pointer table ($FFFE00 + 4 * id).
    for id in 0..u32::try_from(CALL_SLOTS).unwrap_or(64) {
        let stub = CALL_STUB_BASE + id * CALL_STUB_STRIDE;
        put_bytes(&mut image, stub, &[OP_NOP, OP_RET]);
        put_vec(&mut image, CALL_TABLE + id * 4, stub);
    }

    // Fill every hardware vector slot $FFFF00..=$FFFFFC with DEFAULT_RETI first.
    for slot in 0..64u32 {
        put_vec(&mut image, VECTOR_TABLE + slot * 4, DEFAULT_RETI);
    }
    // Wire reset, SWI 1, NMI, INT0, INT4 and every trampoline slot.
    put_vec(&mut image, VECTOR_TABLE, BOOT_TRAP);
    put_vec(&mut image, VECTOR_TABLE + 0x04, SWI1_TRAP);
    put_vec(&mut image, VECTOR_TABLE + 0x20, NMI_TRAP);
    put_vec(&mut image, VECTOR_TABLE + 0x28, ALARM_TRAP);
    put_vec(&mut image, VECTOR_TABLE + 0x2c, VBLANK_TRAP);
    for &(trap_pc, offset, _) in &HOOK_TRAMPOLINES {
        put_vec(&mut image, VECTOR_TABLE + u32::from(offset), trap_pc);
    }

    image.into_boxed_slice()
}

/// System-call identifiers documented in S-NGP-SYS §8 (`$00–$1A`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SysCall {
    Shutdown,
    ClockGearSet,
    RtcGet,
    IntLvSet,
    SysFontSet,
    FlashWrite,
    FlashAllErs,
    FlashErs,
    AlarmSet,
    AlarmDownSet,
    FlashProtect,
    GeModeSet,
    ComInit,
    ComSendStart,
    ComReceiveStart,
    ComCreateData,
    ComGetData,
    ComOnRts,
    ComOffRts,
    ComSendStatus,
    ComReceiveStatus,
    ComCreateBufData,
    ComGetBufData,
    /// Undocumented (`$03`, `$0A`, `$0C`, `$0F`) or out-of-table slot.
    Unnamed(u8),
}

impl SysCall {
    #[must_use]
    pub const fn from_id(id: u8) -> Self {
        match id {
            0x00 => Self::Shutdown,
            0x01 => Self::ClockGearSet,
            0x02 => Self::RtcGet,
            0x04 => Self::IntLvSet,
            0x05 => Self::SysFontSet,
            0x06 => Self::FlashWrite,
            0x07 => Self::FlashAllErs,
            0x08 => Self::FlashErs,
            0x09 => Self::AlarmSet,
            0x0b => Self::AlarmDownSet,
            0x0d => Self::FlashProtect,
            0x0e => Self::GeModeSet,
            0x10 => Self::ComInit,
            0x11 => Self::ComSendStart,
            0x12 => Self::ComReceiveStart,
            0x13 => Self::ComCreateData,
            0x14 => Self::ComGetData,
            0x15 => Self::ComOnRts,
            0x16 => Self::ComOffRts,
            0x17 => Self::ComSendStatus,
            0x18 => Self::ComReceiveStatus,
            0x19 => Self::ComCreateBufData,
            0x1a => Self::ComGetBufData,
            other => Self::Unnamed(other),
        }
    }
}

/// Interrupt source selector for `VECT_INTLVSET` (`RC3` = `0..=9`, S-NGP-SYS §8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntSource {
    Alarm,
    Z80,
    Timer0,
    Timer1,
    Timer2,
    Timer3,
    Dma0,
    Dma1,
    Dma2,
    Dma3,
}

impl IntSource {
    /// Decode `RC3` (`0..=9`). Out-of-range values return `None`.
    #[must_use]
    pub const fn from_rc3(rc3: u8) -> Option<Self> {
        match rc3 {
            0 => Some(Self::Alarm),
            1 => Some(Self::Z80),
            2 => Some(Self::Timer0),
            3 => Some(Self::Timer1),
            4 => Some(Self::Timer2),
            5 => Some(Self::Timer3),
            6 => Some(Self::Dma0),
            7 => Some(Self::Dma1),
            8 => Some(Self::Dma2),
            9 => Some(Self::Dma3),
            _ => None,
        }
    }
}

/// Validate a packed BCD byte within `min..=max` (inclusive), or `$FF` wildcard.
#[must_use]
pub const fn valid_alarm_field(value: u8, min: u8, max: u8) -> bool {
    if value == 0xff {
        return true;
    }
    let hi = value >> 4;
    let lo = value & 0x0f;
    if hi > 9 || lo > 9 {
        return false;
    }
    let dec = hi * 10 + lo;
    dec >= min && dec <= max
}

/// Validate the three BCD alarm fields of `VECT_ALARMSET` / `VECT_ALARMDOWNSET`:
/// day (`01..=31` or `$FF`), hour (`00..=23` or `$FF`), minute (`00..=59` or `$FF`).
#[must_use]
pub const fn valid_alarm(day: u8, hour: u8, minute: u8) -> bool {
    valid_alarm_field(day, 1, 31)
        && valid_alarm_field(hour, 0, 23)
        && valid_alarm_field(minute, 0, 59)
}

/// Default K2GE compatibility 8-shade greyscale ramp (RGB444, shade 0 = white
/// through shade 7 = black, matching K1GE's linear intensity scale).
pub const COMPAT_PALETTE: [u16; 8] = [
    0x0fff, 0x0ddd, 0x0bbb, 0x0999, 0x0777, 0x0555, 0x0333, 0x0000,
];

/// Default shade LUT bytes (`$8100–$8117`): each 4-entry bank maps pixels
/// 1..=3 to shades 2, 5, 7 (leaving reserved pixel-0 slots at 0).
pub const DEFAULT_SHADE_LUTS: [u8; 24] = [
    0, 2, 5, 7, 0, 2, 5, 7, // Sprite LUT 0, 1
    0, 2, 5, 7, 0, 2, 5, 7, // Plane 1 LUT 0, 1
    0, 2, 5, 7, 0, 2, 5, 7, // Plane 2 LUT 0, 1
];

/// Alarm mode recorded by `VECT_ALARMSET` / `VECT_ALARMDOWNSET`.
pub const ALARM_NONE: u8 = 0;
pub const ALARM_RUNNING: u8 = 1;
pub const ALARM_WAKE: u8 = 2;

/// Serializable runtime state owned by the HLE BIOS enhancement.
///
/// Always zeroed when the machine boots with a stock or synthetic BIOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct HleState {
    /// `VECT_CLOCKGEARSET` auto-restore flag (`RC3 != 0`): restore gear 0 on panel input.
    #[id(1)]
    pub gear_auto_restore: bool,
    /// `0` = none, `1` = running alarm (`VECT_ALARMSET`), `2` = wake alarm (`VECT_ALARMDOWNSET`).
    #[id(2)]
    pub alarm_mode: u8,
    /// 64-byte serial transmit ring buffer (`VECT_COM*`).
    #[id(3)]
    pub com_tx: [u8; COM_RING_LEN],
    #[id(4)]
    pub com_tx_head: u8,
    #[id(5)]
    pub com_tx_len: u8,
    #[id(6)]
    pub com_tx_overflow: bool,
    /// 64-byte serial receive ring buffer (`VECT_COM*`).
    #[id(7)]
    pub com_rx: [u8; COM_RING_LEN],
    #[id(8)]
    pub com_rx_head: u8,
    #[id(9)]
    pub com_rx_len: u8,
    /// Receive error flags in bits 0..3: overflow, framing, parity, hardware overrun.
    #[id(10)]
    pub com_rx_errors: u8,
    /// `VECT_COMRECIVESTART` enable latch.
    #[id(11)]
    pub com_rx_enabled: bool,
}

impl Default for HleState {
    fn default() -> Self {
        Self::NEW
    }
}

impl HleState {
    pub const NEW: Self = Self {
        gear_auto_restore: false,
        alarm_mode: ALARM_NONE,
        com_tx: [0; COM_RING_LEN],
        com_tx_head: 0,
        com_tx_len: 0,
        com_tx_overflow: false,
        com_rx: [0; COM_RING_LEN],
        com_rx_head: 0,
        com_rx_len: 0,
        com_rx_errors: 0,
        com_rx_enabled: false,
    };

    /// Structural invariant check for savestate validation.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.alarm_mode <= ALARM_WAKE
            && usize::from(self.com_tx_head) < COM_RING_LEN
            && usize::from(self.com_tx_len) <= COM_RING_LEN
            && usize::from(self.com_rx_head) < COM_RING_LEN
            && usize::from(self.com_rx_len) <= COM_RING_LEN
            && self.com_rx_errors <= 0x0f
    }

    /// `VECT_COMINIT` (`$10`): reset serial rings and error flags.
    pub fn com_init(&mut self) {
        self.com_tx = [0; COM_RING_LEN];
        self.com_tx_head = 0;
        self.com_tx_len = 0;
        self.com_tx_overflow = false;
        self.com_rx = [0; COM_RING_LEN];
        self.com_rx_head = 0;
        self.com_rx_len = 0;
        self.com_rx_errors = 0;
        self.com_rx_enabled = false;
    }

    /// `VECT_COMSENDSTART` (`$11`): drain queued transmit bytes (no peer is attached).
    pub fn com_send_start(&mut self) {
        self.com_tx_head = 0;
        self.com_tx_len = 0;
    }

    /// `VECT_COMRECIVESTART` (`$12`): enable reception.
    pub fn com_receive_start(&mut self) {
        self.com_rx_enabled = true;
    }

    /// `VECT_COMCREATEDATA` (`$13`): enqueue one byte into the 64-byte TX ring.
    /// Returns `$00` on success or `$FF` if full (setting the TX overflow flag).
    pub fn com_create_data(&mut self, byte: u8) -> u8 {
        if usize::from(self.com_tx_len) >= COM_RING_LEN {
            self.com_tx_overflow = true;
            return 0xff;
        }
        let tail = (usize::from(self.com_tx_head) + usize::from(self.com_tx_len)) % COM_RING_LEN;
        self.com_tx[tail] = byte;
        self.com_tx_len += 1;
        0x00
    }

    /// `VECT_COMGETDATA` (`$14`): dequeue one byte from the 64-byte RX ring.
    /// Returns `Some(byte)` on success (`RA3 = $00`) or `None` when empty (`RA3 = $01`).
    pub fn com_get_data(&mut self) -> Option<u8> {
        if self.com_rx_len == 0 {
            return None;
        }
        let byte = self.com_rx[usize::from(self.com_rx_head)];
        self.com_rx_head = (self.com_rx_head + 1) & 0x3f;
        self.com_rx_len -= 1;
        Some(byte)
    }

    /// Push a received byte into the RX ring (for tests and future peer integration).
    pub fn com_push_rx(&mut self, byte: u8) -> bool {
        if !self.com_rx_enabled {
            return false;
        }
        if usize::from(self.com_rx_len) >= COM_RING_LEN {
            self.com_rx_errors |= 1;
            return false;
        }
        let tail = (usize::from(self.com_rx_head) + usize::from(self.com_rx_len)) % COM_RING_LEN;
        self.com_rx[tail] = byte;
        self.com_rx_len += 1;
        true
    }

    /// `VECT_COMSENDSTATUS` (`$17`): low byte = TX occupancy, bit 8 = overflow.
    #[must_use]
    pub const fn com_send_status(&self) -> u16 {
        (self.com_tx_len as u16) | ((self.com_tx_overflow as u16) << 8)
    }

    /// `VECT_COMRECIVESTATUS` (`$18`): low byte = RX occupancy, bits 8..11 =
    /// overflow/framing/parity/overrun; clears receive error flags on read.
    pub fn com_receive_status(&mut self) -> u16 {
        let status = u16::from(self.com_rx_len) | (u16::from(self.com_rx_errors & 0x0f) << 8);
        self.com_rx_errors = 0;
        status
    }
}

/// Stateful wrapper for [`HleState`] (chunk `NHLE` v1, instance path `NPHL`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hle {
    pub state: HleState,
}

impl Hle {
    pub const PATH: [u8; 4] = *b"NPHL";

    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: HleState::NEW,
        }
    }
}

impl Stateful for Hle {
    type Scalars = HleState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"NHLE";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut HleState) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &HleState) {
        self.state = *src;
    }

    fn validate(s: &HleState, (): &()) -> Result<(), StateError> {
        if s.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

/// Expand the built-in clean-room 8×8 font into 256 K1GE/K2GE 2-bit tiles
/// (`$00A000–$00AFFF`, 4,096 bytes) for `VECT_SYSFONTSET` (`$05`).
///
/// `colors` follows S-NGP-SYS §8: high nibble = background pixel code (`0..=3`),
/// low nibble = foreground pixel code (`0..=3`). Each 16-bit row word is
/// little-endian with bits 15:14 as the leftmost pixel (`top-k2ge` §3).
pub fn render_sysfont(colors: u8, out: &mut [u8; 0x1000]) {
    let fg = u16::from(colors & 3);
    let bg = u16::from((colors >> 4) & 3);
    for tile in 0..=u8::MAX {
        let glyph = glyph_bitmap(tile);
        let base = usize::from(tile) * 16;
        for (row, &bits) in glyph.iter().enumerate() {
            let mut word = 0u16;
            for col in 0..8u32 {
                let pixel = if (bits >> (7 - col)) & 1 != 0 { fg } else { bg };
                word |= pixel << (14 - col * 2);
            }
            let [lo, hi] = word.to_le_bytes();
            out[base + row * 2] = lo;
            out[base + row * 2 + 1] = hi;
        }
    }
}

/// Original clean-room 8×8 monochrome bitmap for ASCII `$20..=$7E` (and blank
/// outside printable ASCII). Bit 7 is the leftmost column.
#[must_use]
const fn glyph_bitmap(ch: u8) -> [u8; 8] {
    if ch < 0x20 || ch > 0x7e {
        return [0; 8];
    }
    ASCII_FONT[(ch - 0x20) as usize]
}

// Original minimal 8×8 sans-serif ASCII bitmap font ($20..=$7E, 95 glyphs),
// authored directly for TopEmu (MPL-2.0).
const ASCII_FONT: [[u8; 8]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00], // '!'
    [0x66, 0x66, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00], // '"'
    [0x24, 0x7e, 0x24, 0x24, 0x7e, 0x24, 0x00, 0x00], // '#'
    [0x18, 0x3e, 0x58, 0x3c, 0x1a, 0x7c, 0x18, 0x00], // '$'
    [0x62, 0x64, 0x08, 0x10, 0x26, 0x46, 0x00, 0x00], // '%'
    [0x30, 0x48, 0x30, 0x56, 0x4c, 0x36, 0x00, 0x00], // '&'
    [0x18, 0x18, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00], // '\''
    [0x0c, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0c, 0x00], // '('
    [0x30, 0x18, 0x0c, 0x0c, 0x0c, 0x18, 0x30, 0x00], // ')'
    [0x00, 0x24, 0x18, 0x7e, 0x18, 0x24, 0x00, 0x00], // '*'
    [0x00, 0x18, 0x18, 0x7e, 0x18, 0x18, 0x00, 0x00], // '+'
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30], // ','
    [0x00, 0x00, 0x00, 0x7e, 0x00, 0x00, 0x00, 0x00], // '-'
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00], // '.'
    [0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x00, 0x00], // '/'
    [0x3c, 0x46, 0x4a, 0x52, 0x62, 0x42, 0x3c, 0x00], // '0'
    [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7e, 0x00], // '1'
    [0x3c, 0x42, 0x02, 0x1c, 0x20, 0x40, 0x7e, 0x00], // '2'
    [0x3c, 0x42, 0x02, 0x1c, 0x02, 0x42, 0x3c, 0x00], // '3'
    [0x0c, 0x1c, 0x2c, 0x4c, 0x7e, 0x0c, 0x0c, 0x00], // '4'
    [0x7e, 0x40, 0x7c, 0x02, 0x02, 0x42, 0x3c, 0x00], // '5'
    [0x3c, 0x40, 0x7c, 0x42, 0x42, 0x42, 0x3c, 0x00], // '6'
    [0x7e, 0x02, 0x04, 0x08, 0x10, 0x10, 0x10, 0x00], // '7'
    [0x3c, 0x42, 0x42, 0x3c, 0x42, 0x42, 0x3c, 0x00], // '8'
    [0x3c, 0x42, 0x42, 0x3e, 0x02, 0x04, 0x38, 0x00], // '9'
    [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00], // ':'
    [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x30, 0x00], // ';'
    [0x08, 0x10, 0x20, 0x40, 0x20, 0x10, 0x08, 0x00], // '<'
    [0x00, 0x00, 0x7e, 0x00, 0x7e, 0x00, 0x00, 0x00], // '='
    [0x20, 0x10, 0x08, 0x04, 0x08, 0x10, 0x20, 0x00], // '>'
    [0x3c, 0x42, 0x04, 0x18, 0x18, 0x00, 0x18, 0x00], // '?'
    [0x3c, 0x42, 0x4e, 0x52, 0x4e, 0x40, 0x3c, 0x00], // '@'
    [0x3c, 0x42, 0x42, 0x7e, 0x42, 0x42, 0x42, 0x00], // 'A'
    [0x7c, 0x42, 0x42, 0x7c, 0x42, 0x42, 0x7c, 0x00], // 'B'
    [0x3c, 0x42, 0x40, 0x40, 0x40, 0x42, 0x3c, 0x00], // 'C'
    [0x78, 0x44, 0x42, 0x42, 0x42, 0x44, 0x78, 0x00], // 'D'
    [0x7e, 0x40, 0x40, 0x78, 0x40, 0x40, 0x7e, 0x00], // 'E'
    [0x7e, 0x40, 0x40, 0x78, 0x40, 0x40, 0x40, 0x00], // 'F'
    [0x3c, 0x42, 0x40, 0x4e, 0x42, 0x42, 0x3e, 0x00], // 'G'
    [0x42, 0x42, 0x42, 0x7e, 0x42, 0x42, 0x42, 0x00], // 'H'
    [0x3c, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3c, 0x00], // 'I'
    [0x1e, 0x04, 0x04, 0x04, 0x44, 0x44, 0x38, 0x00], // 'J'
    [0x42, 0x44, 0x48, 0x70, 0x48, 0x44, 0x42, 0x00], // 'K'
    [0x40, 0x40, 0x40, 0x40, 0x40, 0x40, 0x7e, 0x00], // 'L'
    [0x42, 0x66, 0x5a, 0x42, 0x42, 0x42, 0x42, 0x00], // 'M'
    [0x42, 0x62, 0x52, 0x4a, 0x46, 0x42, 0x42, 0x00], // 'N'
    [0x3c, 0x42, 0x42, 0x42, 0x42, 0x42, 0x3c, 0x00], // 'O'
    [0x7c, 0x42, 0x42, 0x7c, 0x40, 0x40, 0x40, 0x00], // 'P'
    [0x3c, 0x42, 0x42, 0x42, 0x4a, 0x44, 0x3a, 0x00], // 'Q'
    [0x7c, 0x42, 0x42, 0x7c, 0x48, 0x44, 0x42, 0x00], // 'R'
    [0x3c, 0x42, 0x40, 0x3c, 0x02, 0x42, 0x3c, 0x00], // 'S'
    [0x7e, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00], // 'T'
    [0x42, 0x42, 0x42, 0x42, 0x42, 0x42, 0x3c, 0x00], // 'U'
    [0x42, 0x42, 0x42, 0x42, 0x24, 0x24, 0x18, 0x00], // 'V'
    [0x42, 0x42, 0x42, 0x42, 0x5a, 0x66, 0x42, 0x00], // 'W'
    [0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x42, 0x00], // 'X'
    [0x42, 0x24, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00], // 'Y'
    [0x7e, 0x04, 0x08, 0x10, 0x20, 0x40, 0x7e, 0x00], // 'Z'
    [0x3c, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3c, 0x00], // '['
    [0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x00, 0x00], // '\\'
    [0x3c, 0x0c, 0x0c, 0x0c, 0x0c, 0x0c, 0x3c, 0x00], // ']'
    [0x18, 0x24, 0x42, 0x00, 0x00, 0x00, 0x00, 0x00], // '^'
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7e, 0x00], // '_'
    [0x30, 0x18, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00], // '`'
    [0x00, 0x00, 0x3c, 0x02, 0x3e, 0x42, 0x3e, 0x00], // 'a'
    [0x40, 0x40, 0x7c, 0x42, 0x42, 0x42, 0x7c, 0x00], // 'b'
    [0x00, 0x00, 0x3c, 0x40, 0x40, 0x40, 0x3c, 0x00], // 'c'
    [0x02, 0x02, 0x3e, 0x42, 0x42, 0x42, 0x3e, 0x00], // 'd'
    [0x00, 0x00, 0x3c, 0x42, 0x7e, 0x40, 0x3c, 0x00], // 'e'
    [0x1c, 0x20, 0x78, 0x20, 0x20, 0x20, 0x20, 0x00], // 'f'
    [0x00, 0x00, 0x3e, 0x42, 0x42, 0x3e, 0x02, 0x3c], // 'g'
    [0x40, 0x40, 0x7c, 0x42, 0x42, 0x42, 0x42, 0x00], // 'h'
    [0x18, 0x00, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00], // 'i'
    [0x0c, 0x00, 0x0c, 0x0c, 0x0c, 0x0c, 0x4c, 0x38], // 'j'
    [0x40, 0x40, 0x44, 0x48, 0x70, 0x48, 0x44, 0x00], // 'k'
    [0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x0c, 0x00], // 'l'
    [0x00, 0x00, 0x6c, 0x52, 0x52, 0x52, 0x52, 0x00], // 'm'
    [0x00, 0x00, 0x7c, 0x42, 0x42, 0x42, 0x42, 0x00], // 'n'
    [0x00, 0x00, 0x3c, 0x42, 0x42, 0x42, 0x3c, 0x00], // 'o'
    [0x00, 0x00, 0x7c, 0x42, 0x42, 0x7c, 0x40, 0x40], // 'p'
    [0x00, 0x00, 0x3e, 0x42, 0x42, 0x3e, 0x02, 0x02], // 'q'
    [0x00, 0x00, 0x5c, 0x62, 0x40, 0x40, 0x40, 0x00], // 'r'
    [0x00, 0x00, 0x3e, 0x40, 0x3c, 0x02, 0x7c, 0x00], // 's'
    [0x20, 0x20, 0x78, 0x20, 0x20, 0x20, 0x1c, 0x00], // 't'
    [0x00, 0x00, 0x42, 0x42, 0x42, 0x42, 0x3e, 0x00], // 'u'
    [0x00, 0x00, 0x42, 0x42, 0x24, 0x24, 0x18, 0x00], // 'v'
    [0x00, 0x00, 0x42, 0x42, 0x5a, 0x5a, 0x24, 0x00], // 'w'
    [0x00, 0x00, 0x42, 0x24, 0x18, 0x24, 0x42, 0x00], // 'x'
    [0x00, 0x00, 0x42, 0x42, 0x3e, 0x02, 0x04, 0x38], // 'y'
    [0x00, 0x00, 0x7e, 0x04, 0x18, 0x20, 0x7e, 0x00], // 'z'
    [0x0c, 0x18, 0x18, 0x30, 0x18, 0x18, 0x0c, 0x00], // '{'
    [0x18, 0x18, 0x18, 0x00, 0x18, 0x18, 0x18, 0x00], // '|'
    [0x30, 0x18, 0x18, 0x0c, 0x18, 0x18, 0x30, 0x00], // '}'
    [0x00, 0x32, 0x4c, 0x00, 0x00, 0x00, 0x00, 0x00], // '~'
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_rom_wires_every_call_and_hardware_vector() {
        let image = rom();
        assert_eq!(image.len(), BIOS_LEN);
        let read_u32 = |addr: u32| {
            let off = (addr - BIOS_BASE) as usize;
            u32::from_le_bytes(image[off..off + 4].try_into().unwrap())
        };
        assert_eq!(read_u32(VECTOR_TABLE), BOOT_TRAP);
        assert_eq!(read_u32(VECTOR_TABLE + 0x04), SWI1_TRAP);
        assert_eq!(read_u32(VECTOR_TABLE + 0x20), NMI_TRAP);
        assert_eq!(read_u32(VECTOR_TABLE + 0x28), ALARM_TRAP);
        assert_eq!(read_u32(VECTOR_TABLE + 0x2c), VBLANK_TRAP);
        for &(trap_pc, offset, ram_hook) in &HOOK_TRAMPOLINES {
            assert_eq!(read_u32(VECTOR_TABLE + u32::from(offset)), trap_pc);
            assert_eq!(trap_at(trap_pc), Some(Trap::Hook(ram_hook)));
            assert_eq!(image[(trap_pc - BIOS_BASE) as usize], OP_NOP);
            assert_eq!(image[(trap_pc - BIOS_BASE + 1) as usize], OP_RETI);
        }
        for id in 0..u8::try_from(CALL_SLOTS).unwrap() {
            let stub = CALL_STUB_BASE + u32::from(id) * CALL_STUB_STRIDE;
            assert_eq!(read_u32(CALL_TABLE + u32::from(id) * 4), stub);
            assert_eq!(trap_at(stub), Some(Trap::Call(id)));
            assert_eq!(return_pc(Trap::Call(id)), stub + 1);
            assert_eq!(image[(stub - BIOS_BASE) as usize], OP_NOP);
            assert_eq!(image[(stub - BIOS_BASE + 1) as usize], OP_RET);
        }
        assert_eq!(image[(DEFAULT_RETI - BIOS_BASE) as usize], OP_RETI);
        assert_eq!(trap_at(DEFAULT_RETI), None);
    }

    #[test]
    fn alarm_bcd_validation_accepts_wildcards_and_valid_ranges() {
        assert!(valid_alarm(0xff, 0xff, 0xff));
        assert!(valid_alarm(0x01, 0x00, 0x00));
        assert!(valid_alarm(0x31, 0x23, 0x59));
        assert!(!valid_alarm(0x00, 0x12, 0x30));
        assert!(!valid_alarm(0x32, 0x12, 0x30));
        assert!(!valid_alarm(0x1a, 0x12, 0x30));
        assert!(!valid_alarm(0x15, 0x24, 0x30));
        assert!(!valid_alarm(0x15, 0x12, 0x60));
    }

    #[test]
    fn com_rings_report_occupancy_overflow_and_fifo_order() {
        let mut s = HleState::NEW;
        assert!(s.valid());
        assert_eq!(s.com_get_data(), None);
        for i in 0..u8::try_from(COM_RING_LEN).unwrap() {
            assert_eq!(s.com_create_data(i), 0x00);
        }
        assert_eq!(s.com_send_status(), 64);
        assert_eq!(s.com_create_data(0xaa), 0xff);
        assert_eq!(s.com_send_status(), 0x0140);
        s.com_send_start();
        assert_eq!(s.com_send_status(), 0x0100);
        s.com_init();
        assert_eq!(s.com_send_status(), 0);

        s.com_receive_start();
        assert!(s.com_push_rx(0x12));
        assert!(s.com_push_rx(0x34));
        assert_eq!(s.com_receive_status(), 2);
        assert_eq!(s.com_get_data(), Some(0x12));
        assert_eq!(s.com_get_data(), Some(0x34));
        assert_eq!(s.com_get_data(), None);
    }

    #[test]
    fn sysfont_expands_two_bit_pixels_with_msb_leftmost() {
        let mut tiles = [0u8; 0x1000];
        // Background 1, foreground 3 -> RA3 = 0x13.
        render_sysfont(0x13, &mut tiles);
        // '!' is ASCII 0x21; row 0 is 0x18 = 0b0001_1000 -> pixels [1,1,1,3,3,1,1,1].
        let off = 0x21 * 16;
        let row0 = u16::from_le_bytes([tiles[off], tiles[off + 1]]);
        assert_eq!(row0, 0b01_01_01_11_11_01_01_01);
        // Space (0x20) is all background pixel 1 -> 0x5555.
        let space0 = u16::from_le_bytes([tiles[0x20 * 16], tiles[0x20 * 16 + 1]]);
        assert_eq!(space0, 0x5555);
    }

    #[test]
    fn validation_rejects_out_of_range_hle_state() {
        assert_eq!(Hle::validate(&HleState::NEW, &()), Ok(()));
        for bad in [
            HleState {
                alarm_mode: 3,
                ..HleState::NEW
            },
            HleState {
                com_tx_head: 64,
                ..HleState::NEW
            },
            HleState {
                com_tx_len: 65,
                ..HleState::NEW
            },
            HleState {
                com_rx_head: 64,
                ..HleState::NEW
            },
            HleState {
                com_rx_len: 65,
                ..HleState::NEW
            },
            HleState {
                com_rx_errors: 0x10,
                ..HleState::NEW
            },
        ] {
            assert_eq!(Hle::validate(&bad, &()), Err(StateError::InvalidScalar));
        }
    }
}
