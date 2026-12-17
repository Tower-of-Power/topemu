// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics: potential hardware compatibility problems in a program.
//!
//! A diagnostic describes the guest program, not the emulator. It is derived
//! from bus activity the machine performs anyway, so collecting it never
//! changes emulation state or timing, and it is never part of a saved state.

/// One diagnostic rule. Each kind is reported at most once per machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum GuestDiagnosticKind {
    /// The 68000 fetched an instruction from the 32X high cartridge window
    /// ($880000–$9FFFFF) while RV=1 unmapped it (32X system spec,
    /// "RV and the live cartridge bus"; R4 pp. 15–16, 75).
    X32RvWindowFetch = 0,
    /// With ADEN=1 and RV=0, the 68000 fetched an instruction from
    /// $000100–$3FFFFF, where the 32X cartridge does not respond (32X system
    /// spec, address decode table; R4 pp. 15–16, `official`). Data accesses
    /// are not reported: a probe whose result is unused is not a fault.
    X32LowRomWithoutRv = 1,
    /// The MD VDP DMA read a cartridge address that the adapter's current
    /// RV state leaves unmapped: $000100–$3FFFFF with RV=0, or the high
    /// windows with RV=1 (32X system spec, "RV and the live cartridge bus").
    X32DmaSourceUnmapped = 2,
    /// The 68000 acknowledged an interrupt while RV=1. The vector page jumps
    /// into the $880200 slot table, which RV=1 unmaps; Sega requires masking
    /// interrupts until RV returns to 0 (R4 pp. 15–16, 75, TB #9).
    X32InterruptWhileRv = 3,
    /// A 68000-to-VDP DMA starts at this source address and fetches past
    /// the last word of its 128 KiB page. Only the low 16 source-word bits
    /// advance, so the next word comes from the same page's start, even for
    /// CRAM (MD VDP spec, DMA and other hazards, `hw-measured`).
    MdDmaSourceWrap = 4,
    /// A 68000 data cycle, or a VDP DMA source read on the same main bus, to
    /// Z80 RAM or YM2612 is denied. The board requires both a bus grant and
    /// released RESET (MD bus and Z80 specs, arbitration, `official`
    /// protocol, `consensus` RESET baseline, U-0097).
    MdSoundBusDenied = 5,
    /// An export TMSS board blocks a cartridge's VDP access at cold boot.
    /// The signature sequence is `official`; regional gating is
    /// `single-source` die-derived (MD bus and TMSS boot ROM specs).
    MdTmssVdpLocked = 6,
    /// The VDP rejects a VRAM copy command with CD5 set and CD4 clear
    /// (MD VDP spec, Copy, `official` command, `hw-measured` CD4 requirement,
    /// U-0300 for the lock-up question).
    MdVramCopyWithoutCd4 = 7,
    /// An Atari 2600 field whose line count is neither 262 nor 312, or
    /// differs from the previous field's (TIA spec §3 and the frame cut,
    /// ADR-0020). `address` is the line count, [`GuestDetail::FieldLines`]
    /// names the previous one and the standard.
    A2600FieldLines = 8,
    /// A VSYNC pulse that did not last three lines (TIA spec §3).
    /// `address` is the length in lines, `cause` the write that raised VSYNC.
    A2600VsyncLength = 9,
    /// The program used a bit that a TIA read leaves undriven (D5–D0 retain
    /// the previous bus byte, TIA spec §9) to decide a branch, to feed a
    /// consumed flag or to build a stored value. `address` is the consuming
    /// instruction, `cause` the TIA read that produced the bits.
    A2600UndrivenBits = 10,
    /// A read of RIOT or cartridge RAM before the program wrote that byte
    /// since power-on (RIOT spec, RAM; ADR-0020 power and seed rules).
    /// `address` is the 13-bit bus address, `cause` the reading instruction.
    A2600UninitialisedRam = 11,
    /// A cartridge bank switched by a dummy or an indexed access rather than
    /// by an access the program asked for (cartridge spec, hotspots).
    /// `address` is the 13-bit bus address, `cause` the accessing instruction.
    A2600DummyBankSwitch = 12,
    /// The 6507 executed a KIL/JAM opcode and halts (6507 spec). `address`
    /// is the opcode's address.
    A2600Jam = 13,
    /// A push or JSR took the stack pointer from $80 below it, where the next
    /// push lands in the TIA mirror at $0100–$017F (RIOT spec, RAM; 6507
    /// spec, stack). `address` is the pushing instruction.
    A2600StackOverflow = 14,
    /// A read of INTIM in the cycle where the counter wraps, which returns
    /// $FF and keeps the timer flag (RIOT spec behaviour 7). `address` is the
    /// reading instruction.
    A2600TimerWrapRead = 15,
    /// A write to HMP0, HMP1, HMM0, HMM1 or HMBL within 24 CPU cycles of an
    /// HMOVE strobe (TIA spec §6). `address` is the writing instruction,
    /// [`GuestDetail::Register`] the register and `cause` the HMOVE strobe.
    A2600HmoveRace = 16,
}

impl GuestDiagnosticKind {
    /// Whether this rule applies to the stand-alone Mega Drive.
    #[must_use]
    pub const fn is_md(self) -> bool {
        matches!(
            self,
            Self::MdDmaSourceWrap
                | Self::MdSoundBusDenied
                | Self::MdTmssVdpLocked
                | Self::MdVramCopyWithoutCd4
        )
    }

    /// Whether this rule applies to the Atari 2600.
    #[must_use]
    pub const fn is_a2600(self) -> bool {
        matches!(
            self,
            Self::A2600FieldLines
                | Self::A2600VsyncLength
                | Self::A2600UndrivenBits
                | Self::A2600UninitialisedRam
                | Self::A2600DummyBankSwitch
                | Self::A2600Jam
                | Self::A2600StackOverflow
                | Self::A2600TimerWrapRead
                | Self::A2600HmoveRace
        )
    }

    /// Stable identifier for logs and settings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::X32RvWindowFetch => "x32-rv-window-fetch",
            Self::X32LowRomWithoutRv => "x32-low-rom-without-rv",
            Self::X32DmaSourceUnmapped => "x32-dma-source-unmapped",
            Self::X32InterruptWhileRv => "x32-interrupt-while-rv",
            Self::MdDmaSourceWrap => "md-dma-source-wrap",
            Self::MdSoundBusDenied => "md-sound-bus-denied",
            Self::MdTmssVdpLocked => "md-tmss-vdp-locked",
            Self::MdVramCopyWithoutCd4 => "md-vram-copy-without-cd4",
            Self::A2600FieldLines => "a2600-field-lines",
            Self::A2600VsyncLength => "a2600-vsync-length",
            Self::A2600UndrivenBits => "a2600-undriven-bits",
            Self::A2600UninitialisedRam => "a2600-uninitialised-ram",
            Self::A2600DummyBankSwitch => "a2600-dummy-bank-switch",
            Self::A2600Jam => "a2600-jam",
            Self::A2600StackOverflow => "a2600-stack-overflow",
            Self::A2600TimerWrapRead => "a2600-timer-wrap-read",
            Self::A2600HmoveRace => "a2600-hmove-race",
        }
    }

    pub(crate) const fn bit(self) -> u32 {
        1 << self as u8
    }
}

/// The processor that performed the offending access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestCpu {
    M68000,
    Z80,
    /// The MD VDP's 68000-bus DMA.
    VdpDma,
    M6507,
}

impl GuestCpu {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::M68000 => "68000",
            Self::Z80 => "Z80",
            Self::VdpDma => "VDP DMA",
            Self::M6507 => "6507",
        }
    }
}

/// The bus operation of the offending access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestAccess {
    Fetch,
    Read,
    Write,
}

/// The earlier write that set up the failure, such as the RV=1 write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestCause {
    /// Start address of the instruction that performed the write, when the
    /// CPU could report it.
    pub pc: Option<u32>,
    /// Register address written.
    pub address: u32,
    /// Value written, in the low bytes.
    pub value: u32,
    /// Machine tick of the write's effect.
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestDiagnostic {
    pub kind: GuestDiagnosticKind,
    pub cpu: GuestCpu,
    pub access: GuestAccess,
    /// Address of the offending access. A DMA source-wrap diagnostic names
    /// the programmed start address.
    pub address: u32,
    /// Machine tick of the offending access.
    pub at: u64,
    pub cause: Option<GuestCause>,
    pub detail: GuestDetail,
}

/// Additional facts captured at the offending bus cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuestDetail {
    #[default]
    None,
    /// This sound access was denied while Z80 RESET was asserted.
    SoundResetAsserted,
    /// An Atari 2600 field of `lines` lines after one of `previous`
    /// (zero when none). `pal` tells a 50 Hz console, where an odd count
    /// also loses the colour.
    FieldLines {
        lines: u16,
        previous: u16,
        pal: bool,
    },
    /// The TIA register (0 to 63) that a write named.
    Register(u8),
    /// The bank switch came from a dummy cycle of the instruction.
    DummyCycle,
    /// The bank switch came from an indexed access.
    IndexedCycle,
}

/// A passive, once-per-kind collector. It holds no emulation state.
#[derive(Clone, Debug, Default)]
pub struct GuestLatch {
    disabled: bool,
    fired: u32,
}

impl GuestLatch {
    /// Turning collection off stops new diagnostics. Emulation is unaffected.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.disabled = !enabled;
    }

    #[must_use]
    pub const fn enabled(&self) -> bool {
        !self.disabled
    }

    /// Whether a diagnostic of this kind should still be produced.
    #[must_use]
    pub const fn wants(&self, kind: GuestDiagnosticKind) -> bool {
        !self.disabled && self.fired & kind.bit() == 0
    }

    /// Record that this kind has fired. Returns false if it already had.
    pub fn fire(&mut self, kind: GuestDiagnosticKind) -> bool {
        if !self.wants(kind) {
            return false;
        }
        self.fired |= kind.bit();
        true
    }

    /// Undo `fire` for an observation from execution that was discarded.
    pub fn release(&mut self, kind: GuestDiagnosticKind) {
        self.fired &= !kind.bit();
    }
}
