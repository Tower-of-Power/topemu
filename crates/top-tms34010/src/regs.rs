// SPDX-License-Identifier: MPL-2.0
//! TMS34010 register definitions, status flags, I/O register indices, and
//! interrupt vectors.

/// Status register (`ST`) bit masks.
pub const ST_N: u32 = 1 << 31;
pub const ST_C: u32 = 1 << 30;
pub const ST_Z: u32 = 1 << 29;
pub const ST_V: u32 = 1 << 28;
pub const ST_PB: u32 = 1 << 25;
pub const ST_IE: u32 = 1 << 21;
pub const ST_FE1: u32 = 1 << 11;
pub const ST_FS1_MASK: u32 = 0x1F << 6;
pub const ST_FE0: u32 = 1 << 5;
pub const ST_FS0_MASK: u32 = 0x1F;

/// Mask of implemented `ST` bits (`N, C, Z, V, PB, IE, FE1, FS1, FE0, FS0`).
pub const ST_MASK: u32 =
    ST_N | ST_C | ST_Z | ST_V | ST_PB | ST_IE | ST_FE1 | ST_FS1_MASK | ST_FE0 | ST_FS0_MASK;

/// Reset value of `ST`: Field 0 = 16-bit unsigned, interrupts disabled.
pub const ST_RESET: u32 = 0x0000_0010;

/// Implied File B register indices for 2D graphics instructions.
pub mod b_reg {
    pub const SADDR: usize = 0;
    pub const SPTCH: usize = 1;
    pub const DADDR: usize = 2;
    pub const DPTCH: usize = 3;
    pub const OFFSET: usize = 4;
    pub const WSTART: usize = 5;
    pub const WEND: usize = 6;
    pub const DYDX: usize = 7;
    pub const COLOR0: usize = 8;
    pub const COLOR1: usize = 9;
    pub const COUNT: usize = 10;
    pub const INC1: usize = 11;
    pub const INC2: usize = 12;
    pub const PATTRN: usize = 13;
    pub const TEMP: usize = 14;
}

/// Base bit address of the on-chip I/O register block (`0xC000_0000..=0xC000_01FF`).
pub const IO_BASE: u32 = 0xC000_0000;
/// Bit address mask matching the 512-bit on-chip I/O block.
pub const IO_MASK: u32 = 0xFFFF_FE00;

/// On-chip 16-bit memory-mapped I/O register indices (`(addr >> 4) & 0x1F`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum IoReg {
    Hesync = 0,
    Heblnk = 1,
    Hsblnk = 2,
    Htotal = 3,
    Vesync = 4,
    Veblnk = 5,
    Vsblnk = 6,
    Vtotal = 7,
    Dpyctl = 8,
    Dpystrt = 9,
    Dpyint = 10,
    Control = 11,
    Hstdata = 12,
    Hstadrl = 13,
    Hstadrh = 14,
    Hstctll = 15,
    Hstctlh = 16,
    Intenb = 17,
    Intpend = 18,
    Convsp = 19,
    Convdp = 20,
    Psize = 21,
    Pmask = 22,
    Dpytap = 27,
    Hcount = 28,
    Vcount = 29,
    Dpyadr = 30,
    Refcnt = 31,
}

impl IoReg {
    /// Convert a 5-bit register index (`0..32`) into a defined [`IoReg`].
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Hesync),
            1 => Some(Self::Heblnk),
            2 => Some(Self::Hsblnk),
            3 => Some(Self::Htotal),
            4 => Some(Self::Vesync),
            5 => Some(Self::Veblnk),
            6 => Some(Self::Vsblnk),
            7 => Some(Self::Vtotal),
            8 => Some(Self::Dpyctl),
            9 => Some(Self::Dpystrt),
            10 => Some(Self::Dpyint),
            11 => Some(Self::Control),
            12 => Some(Self::Hstdata),
            13 => Some(Self::Hstadrl),
            14 => Some(Self::Hstadrh),
            15 => Some(Self::Hstctll),
            16 => Some(Self::Hstctlh),
            17 => Some(Self::Intenb),
            18 => Some(Self::Intpend),
            19 => Some(Self::Convsp),
            20 => Some(Self::Convdp),
            21 => Some(Self::Psize),
            22 => Some(Self::Pmask),
            27 => Some(Self::Dpytap),
            28 => Some(Self::Hcount),
            29 => Some(Self::Vcount),
            30 => Some(Self::Dpyadr),
            31 => Some(Self::Refcnt),
            _ => None,
        }
    }

    /// 5-bit slot index (`0..32`) inside the I/O register array.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// 32-bit bit address of this register (`0xC000_0000 + index * 0x10`).
    #[must_use]
    pub const fn bit_address(self) -> u32 {
        IO_BASE | ((self as u32) << 4)
    }
}

/// Host-accessible register selector on the 16-bit TMS34010 host interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostReg {
    Hstadrl,
    Hstadrh,
    Hstdata,
    Hstctl,
}

/// `DPYCTL` (`0xC000_0080`) bit definitions.
pub const DPYCTL_ENV: u16 = 1 << 15;
pub const DPYCTL_NIL: u16 = 1 << 14;
pub const DPYCTL_DXV: u16 = 1 << 13;
pub const DPYCTL_SRE: u16 = 1 << 12;
pub const DPYCTL_SRT: u16 = 1 << 11;
pub const DPYCTL_ORG: u16 = 1 << 10;
pub const DPYCTL_DUDATE_MASK: u16 = 0x03FC;
pub const DPYCTL_HSD: u16 = 1 << 0;

/// `CONTROL` (`0xC000_00B0`) bit definitions.
pub const CONTROL_CD: u16 = 1 << 15;
pub const CONTROL_PPOP_SHIFT: u32 = 10;
pub const CONTROL_PPOP_MASK: u16 = 0x1F << 10;
pub const CONTROL_PBV: u16 = 1 << 9;
pub const CONTROL_PBH: u16 = 1 << 8;
pub const CONTROL_W_SHIFT: u32 = 6;
pub const CONTROL_W_MASK: u16 = 0x03 << 6;
pub const CONTROL_T: u16 = 1 << 5;
pub const CONTROL_RR: u16 = 1 << 4;
pub const CONTROL_RM_MASK: u16 = 0x03 << 2;

/// `HSTCTLL` (`0xC000_00F0`) bit definitions.
pub const HSTCTLL_INTOUT: u16 = 1 << 7;
pub const HSTCTLL_MSGOUT_MASK: u16 = 0x70;
pub const HSTCTLL_CPU_MASK: u16 = HSTCTLL_INTOUT | HSTCTLL_MSGOUT_MASK;
pub const HSTCTLL_INTIN: u16 = 1 << 3;
pub const HSTCTLL_MSGIN_MASK: u16 = 0x07;
pub const HSTCTLL_HOST_MASK: u16 = HSTCTLL_INTIN | HSTCTLL_MSGIN_MASK;

/// `HSTCTLH` (`0xC000_0100`) bit definitions.
pub const HSTCTLH_HLT: u16 = 1 << 15;
pub const HSTCTLH_CF: u16 = 1 << 14;
pub const HSTCTLH_LBL: u16 = 1 << 13;
pub const HSTCTLH_INCR: u16 = 1 << 12;
pub const HSTCTLH_INCW: u16 = 1 << 11;
pub const HSTCTLH_NMIM: u16 = 1 << 9;
pub const HSTCTLH_NMI: u16 = 1 << 8;
pub const HSTCTLH_MASK: u16 = HSTCTLH_HLT
    | HSTCTLH_CF
    | HSTCTLH_LBL
    | HSTCTLH_INCR
    | HSTCTLH_INCW
    | HSTCTLH_NMIM
    | HSTCTLH_NMI;

/// `INTENB` / `INTPEND` (`0xC000_0110` / `0xC000_0120`) bit definitions.
pub const INT_WV: u16 = 1 << 11;
pub const INT_DI: u16 = 1 << 10;
pub const INT_HI: u16 = 1 << 9;
pub const INT_X2: u16 = 1 << 2;
pub const INT_X1: u16 = 1 << 1;
pub const INT_MASK: u16 = INT_WV | INT_DI | INT_HI | INT_X2 | INT_X1;
/// Bits in `INTPEND` that software clears by writing `0` (`DIP` and `WVP`).
pub const INTPEND_SW_CLEARABLE: u16 = INT_WV | INT_DI;

/// Hardware interrupt and exception vector bit addresses.
pub mod vector {
    pub const RESET: u32 = 0xFFFF_FFE0;
    pub const INT1: u32 = 0xFFFF_FFC0;
    pub const INT2: u32 = 0xFFFF_FFA0;
    pub const NMI: u32 = 0xFFFF_FEE0;
    pub const HI: u32 = 0xFFFF_FEC0;
    pub const DI: u32 = 0xFFFF_FEA0;
    pub const WV: u32 = 0xFFFF_FE80;
    pub const ILLOP: u32 = 0xFFFF_FC20;

    /// Vector bit address for software `TRAP n` (`n` in `0..=31`).
    #[must_use]
    pub const fn trap(n: u8) -> u32 {
        RESET.wrapping_sub(((n & 0x1F) as u32) << 5)
    }
}

/// Hardware interrupt / exception cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interrupt {
    Reset,
    Nmi,
    Int1,
    Int2,
    Host,
    Display,
    WindowViolation,
    IllegalOpcode,
    Trap(u8),
}

impl Interrupt {
    /// Vector bit address in `0xFFFF_FC00..=0xFFFF_FFE0`.
    #[must_use]
    pub const fn vector_address(self) -> u32 {
        match self {
            Self::Reset => vector::RESET,
            Self::Nmi => vector::NMI,
            Self::Int1 => vector::INT1,
            Self::Int2 => vector::INT2,
            Self::Host => vector::HI,
            Self::Display => vector::DI,
            Self::WindowViolation => vector::WV,
            Self::IllegalOpcode => vector::ILLOP,
            Self::Trap(n) => vector::trap(n),
        }
    }
}
