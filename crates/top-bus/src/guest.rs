// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics: known software mistakes that real hardware rejects.
//!
//! A diagnostic describes the guest program, not the emulator. It is derived
//! from bus activity the machine performs anyway, so collecting it never
//! changes emulation state or timing, and it is never part of a saved state.

/// One known homebrew mistake. Each kind is reported at most once per machine.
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
}

impl GuestDiagnosticKind {
    /// Stable identifier for logs and settings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::X32RvWindowFetch => "x32-rv-window-fetch",
            Self::X32LowRomWithoutRv => "x32-low-rom-without-rv",
            Self::X32DmaSourceUnmapped => "x32-dma-source-unmapped",
            Self::X32InterruptWhileRv => "x32-interrupt-while-rv",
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
    /// The MD VDP's 68000-bus DMA.
    VdpDma,
}

impl GuestCpu {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::M68000 => "68000",
            Self::VdpDma => "VDP DMA",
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
    /// Address of the offending access. For an instruction fetch, the
    /// program address that was read.
    pub address: u32,
    /// Machine tick of the offending access.
    pub at: u64,
    pub cause: Option<GuestCause>,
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
