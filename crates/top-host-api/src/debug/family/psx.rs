// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Sony `PlayStation` family.
//!
//! # Overview
//!
//! Exposes side-effect-free snapshots of the `PlayStation` processor package
//! (the `CW33300` / `R3000A` core, its coprocessor 0 registers, the cache
//! control register and the interrupt controller) and coprocessor 2, the
//! Geometry Transformation Engine (GTE), at a published cut \[1]\[2].
//!
//! # Register / port map
//!
//! - **CPU**: 32 general-purpose registers (`zero`..`ra`), `hi`, `lo`, `pc`,
//!   branch/load delay pipeline state, multiply/divide countdown, cache control
//!   (`0xfffe_0130`), and board interrupt registers `I_STAT` (`0x1f80_1070`) /
//!   `I_MASK` (`0x1f80_1074`).
//! - **COP0**: `bpc` (r3), `bda` (r5), `tar` (r6), `dcic` (r7), `badvaddr`
//!   (r8), `bdam` (r9), `bpcm` (r11), `sr` (r12), `cause` (r13, with the live
//!   external interrupt line in bit 10), `epc` (r14), and `prid` (r15).
//! - **GTE (COP2)**: 32 data registers (`VXY0`..`LZCR`) and 32 control
//!   registers (`RT11RT12`..`FLAG`), provided both as raw `MFC2`/`CFC2`
//!   readback words and as decoded vectors, matrices, FIFOs, accumulators and
//!   flags.
//!
//! # References
//!
//! 1. `psx-spx`, "CPU Specifications", "Interrupts" and "Geometry
//!    Transformation Engine (GTE)", <https://psx-spx.consoledev.net/>.
//!    Community specification.
//! 2. IDT, *R30xx Family Software Reference Manual*, 1994.

use crate::{DebugError, Probe};

/// Calling-convention names of the 32 general-purpose registers.
pub const PSX_GPR_NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6",
    "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp",
    "ra",
];

/// Names of the 32 GTE data registers (`MFC2` / `MTC2`, indices 0..=31) \[1].
pub const PSX_GTE_DATA_NAMES: [&str; 32] = [
    "VXY0", "VZ0", "VXY1", "VZ1", "VXY2", "VZ2", "RGBC", "OTZ", "IR0", "IR1", "IR2", "IR3", "SXY0",
    "SXY1", "SXY2", "SXYP", "SZ0", "SZ1", "SZ2", "SZ3", "RGB0", "RGB1", "RGB2", "RES1", "MAC0",
    "MAC1", "MAC2", "MAC3", "IRGB", "ORGB", "LZCS", "LZCR",
];

/// Names of the 32 GTE control registers (`CFC2` / `CTC2`, indices 0..=31) \[1].
pub const PSX_GTE_CONTROL_NAMES: [&str; 32] = [
    "RT11RT12", "RT13RT21", "RT22RT23", "RT31RT32", "RT33", "TRX", "TRY", "TRZ", "L11L12",
    "L13L21", "L22L23", "L31L32", "L33", "RBK", "GBK", "BBK", "LR1LR2", "LR3LG1", "LG2LG3",
    "LB1LB2", "LB3", "RFC", "GFC", "BFC", "OFX", "OFY", "H", "DQA", "DQB", "ZSF3", "ZSF4", "FLAG",
];

/// Branch delay-slot state for the instruction about to run.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PsxDelaySlot {
    /// Not in a branch delay slot.
    #[default]
    None,
    /// In the delay slot of a not-taken branch.
    NotTaken,
    /// In the delay slot of a taken branch or jump.
    Taken,
}

/// A load in flight whose value becomes visible after the next instruction
/// (the `R3000A` load delay slot).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxLoadDelayView {
    /// Destination general register index (`0..=31`).
    pub register: u8,
    /// Value waiting to land.
    pub value: u32,
}

/// Defined coprocessor 0 registers of the `PlayStation` `CW33300` core \[1]\[2].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxCop0View {
    /// r3: breakpoint on execute.
    pub bpc: u32,
    /// r5: breakpoint on data access.
    pub bda: u32,
    /// r6: target address (jump destination).
    pub tar: u32,
    /// r7: breakpoint control (`DCIC`).
    pub dcic: u32,
    /// r8: bad virtual address (`BadVaddr`).
    pub badvaddr: u32,
    /// r9: data access breakpoint mask.
    pub bdam: u32,
    /// r11: execute breakpoint mask.
    pub bpcm: u32,
    /// r12: status register (`SR`).
    pub sr: u32,
    /// r13: cause register (`CAUSE`), with the live external interrupt line in bit 10.
    pub cause: u32,
    /// r14: exception program counter (`EPC`).
    pub epc: u32,
    /// r15: processor revision identifier (`PRID`).
    pub prid: u32,
}

impl PsxCop0View {
    /// `SR` bit 0 (`IEc`): interrupts enabled in the current mode.
    #[must_use]
    pub const fn interrupts_enabled(&self) -> bool {
        self.sr & 1 != 0
    }

    /// `SR` bit 1 (`KUc`): current mode is user mode.
    #[must_use]
    pub const fn user_mode(&self) -> bool {
        self.sr & (1 << 1) != 0
    }

    /// `SR` bit 16 (`IsC`): data accesses go to the instruction cache.
    #[must_use]
    pub const fn cache_isolated(&self) -> bool {
        self.sr & (1 << 16) != 0
    }

    /// `SR` bit 22 (`BEV`): exception vectors are in firmware ROM.
    #[must_use]
    pub const fn boot_vectors(&self) -> bool {
        self.sr & (1 << 22) != 0
    }

    /// `SR` bit 30 (`CU2`): coprocessor 2 (GTE) is usable.
    #[must_use]
    pub const fn cop2_usable(&self) -> bool {
        self.sr & (1 << 30) != 0
    }

    /// `SR` bits 15..8: interrupt mask byte (`IM7..IM0`).
    #[must_use]
    pub const fn interrupt_mask(&self) -> u8 {
        ((self.sr >> 8) & 0xff) as u8
    }

    /// `CAUSE` bits 15..8: pending interrupt bits (`IP7..IP0`).
    #[must_use]
    pub const fn interrupt_pending(&self) -> u8 {
        ((self.cause >> 8) & 0xff) as u8
    }

    /// `CAUSE` bits 6..2: exception code (`Excode`).
    #[must_use]
    pub const fn exception_code(&self) -> u8 {
        ((self.cause >> 2) & 0x1f) as u8
    }

    /// `CAUSE` bit 31 (`BD`): the recorded exception occurred in a branch delay slot.
    #[must_use]
    pub const fn in_branch_delay(&self) -> bool {
        self.cause & (1 << 31) != 0
    }

    /// `CAUSE` bit 30 (`BT`): the branch preceding the faulting delay slot was taken.
    #[must_use]
    pub const fn branch_taken(&self) -> bool {
        self.cause & (1 << 30) != 0
    }
}

/// Processor, coprocessor 0 and board interrupt controller state at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxCpuView {
    /// General-purpose registers `r0..r31` (`zero`..`ra`).
    pub gpr: [u32; 32],
    /// Multiply/divide high register.
    pub hi: u32,
    /// Multiply/divide low register.
    pub lo: u32,
    /// Next instruction address.
    pub pc: u32,
    /// Coprocessor 0 registers.
    pub cop0: PsxCop0View,
    /// Whether the next instruction is in a branch delay slot.
    pub delay_slot: PsxDelaySlot,
    /// Pending load in flight, if any.
    pub load_delay: Option<PsxLoadDelayView>,
    /// Core cycles remaining until the multiply/divide unit finishes.
    pub multiply_cycles_left: u32,
    /// Bus and instruction cache control register (`0xfffe_0130`).
    pub cache_control: u32,
    /// Board interrupt status register (`I_STAT`, `0x1f80_1070`, bits 10..0).
    pub irq_stat: u16,
    /// Board interrupt mask register (`I_MASK`, `0x1f80_1074`, bits 10..0).
    pub irq_mask: u16,
    /// External interrupt line into the processor (`I_STAT & I_MASK != 0`).
    pub irq_line: bool,
}

/// Geometry Transformation Engine (COP2) registers at a cut \[1].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxGteView {
    /// Raw data registers `0..=31` as returned by `MFC2`.
    pub data: [u32; 32],
    /// Raw control registers `0..=31` as returned by `CFC2`.
    pub control: [u32; 32],
    /// Input vectors `V0`, `V1`, `V2` as `[x, y, z]`.
    pub vectors: [[i16; 3]; 3],
    /// Input colour and command code `[r, g, b, code]` (`RGBC`).
    pub rgbc: [u8; 4],
    /// Average Z value (`OTZ`).
    pub otz: u16,
    /// Intermediate registers `IR0..IR3`.
    pub ir: [i16; 4],
    /// Screen XY FIFO `SXY0..SXY2` as `[x, y]`.
    pub sxy: [[i16; 2]; 3],
    /// Screen Z FIFO `SZ0..SZ3`.
    pub sz: [u16; 4],
    /// Colour FIFO `RGB0..RGB2` as `[r, g, b, code]`.
    pub rgb: [[u8; 4]; 3],
    /// Prohibited/scratch register `RES1`.
    pub res1: u32,
    /// Multiply-accumulate registers `MAC0..MAC3`.
    pub mac: [i32; 4],
    /// Packed 15-bit colour readback from `IR1..IR3` (`IRGB` / `ORGB`).
    pub irgb: u16,
    /// Leading-zero count source (`LZCS`).
    pub lzcs: i32,
    /// Leading-zero/one count result (`LZCR`, `1..=32`).
    pub lzcr: u8,
    /// Rotation matrix (`RT`), row-major.
    pub rotation: [[i16; 3]; 3],
    /// Translation vector `[TRX, TRY, TRZ]`.
    pub translation: [i32; 3],
    /// Light source matrix (`LLM`), row-major.
    pub light: [[i16; 3]; 3],
    /// Background colour `[RBK, GBK, BBK]`.
    pub background_colour: [i32; 3],
    /// Light colour matrix (`LCM`), row-major.
    pub light_colour: [[i16; 3]; 3],
    /// Far colour `[RFC, GFC, BFC]`.
    pub far_colour: [i32; 3],
    /// Screen offset `[OFX, OFY]`.
    pub screen_offset: [i32; 2],
    /// Projection plane distance (`H`, unsigned).
    pub projection_distance: u16,
    /// Depth cueing parameter A (`DQA`).
    pub depth_cue_a: i16,
    /// Depth cueing parameter B (`DQB`).
    pub depth_cue_b: i32,
    /// Z scale factors `[ZSF3, ZSF4]`.
    pub z_scale: [i16; 2],
    /// Calculation error flags (`FLAG`, control register 31).
    pub flag: u32,
}

impl PsxGteView {
    /// `FLAG` bit 31: summary error flag (OR of bits 30..23 and 18..13).
    #[must_use]
    pub const fn error(&self) -> bool {
        self.flag & (1 << 31) != 0
    }
}

/// Debugger methods of the Sony `PlayStation` family.
pub trait PsxProbeExt: Probe {
    /// Processor, coprocessor 0 and board interrupt controller state, read
    /// without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no processor to show.
    fn psx_cpu(&self) -> Result<PsxCpuView, DebugError>;

    /// Geometry Transformation Engine (coprocessor 2) registers, read without
    /// side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no geometry engine to show.
    fn psx_gte(&self) -> Result<PsxGteView, DebugError>;
}

/// Debugger commands of the Sony `PlayStation` family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PsxCommand {}

impl PsxCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn PsxProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_name_tables_cover_all_32_slots() {
        assert_eq!(PSX_GPR_NAMES[0], "zero");
        assert_eq!(PSX_GPR_NAMES[29], "sp");
        assert_eq!(PSX_GPR_NAMES[31], "ra");
        assert_eq!(PSX_GTE_DATA_NAMES[0], "VXY0");
        assert_eq!(PSX_GTE_DATA_NAMES[15], "SXYP");
        assert_eq!(PSX_GTE_DATA_NAMES[31], "LZCR");
        assert_eq!(PSX_GTE_CONTROL_NAMES[0], "RT11RT12");
        assert_eq!(PSX_GTE_CONTROL_NAMES[26], "H");
        assert_eq!(PSX_GTE_CONTROL_NAMES[31], "FLAG");
    }

    #[test]
    fn cop0_and_gte_flag_helpers_decode_hardware_bits() {
        let cop0 = PsxCop0View {
            sr: (1 << 30) | (1 << 22) | (1 << 16) | (0xa5 << 8) | 0x03,
            cause: (1 << 31) | (1 << 30) | (0x04 << 8) | (8 << 2),
            ..PsxCop0View::default()
        };
        assert!(cop0.interrupts_enabled());
        assert!(cop0.user_mode());
        assert!(cop0.cache_isolated());
        assert!(cop0.boot_vectors());
        assert!(cop0.cop2_usable());
        assert_eq!(cop0.interrupt_mask(), 0xa5);
        assert_eq!(cop0.interrupt_pending(), 0x04);
        assert_eq!(cop0.exception_code(), 8);
        assert!(cop0.in_branch_delay());
        assert!(cop0.branch_taken());

        let clean = PsxGteView::default();
        assert!(!clean.error());
        let flagged = PsxGteView {
            flag: (1 << 31) | (1 << 17),
            ..PsxGteView::default()
        };
        assert!(flagged.error());
    }
}
