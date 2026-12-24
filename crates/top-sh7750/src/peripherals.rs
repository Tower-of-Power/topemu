// SPDX-License-Identifier: MPL-2.0
//! SH7750 on-chip control registers: addresses, access widths and bit
//! fields, and the store-queue address rule.
//!
//! # Overview
//!
//! **Official · \[2] register address appendix and the chapter of each
//! module; high for addresses and widths of the modules the console uses
//! (CCN, INTC, TMU, DMAC, SCIF, BSC port registers, CPG, RTC), medium for
//! the rest.** The on-chip registers live in the P4 area at
//! `0xFF000000–0xFFFFFFFF`. The same registers answer in area 7 at
//! `0x1F000000–0x1FFFFFFF` when that address is reached through the MMU
//! (\[2] MMU chapter; medium). This module is a map: constants and bit-field
//! masks. The behaviour is in the module of each block.
//!
//! # Register map
//!
//! Addresses are P4. Width is the access size in bits.
//!
//! | Block | Register | Address | Width |
//! |---|---|---|---|
//! | CCN | PTEH, PTEL, TTB, TEA, MMUCR | FF000000, 04, 08, 0C, 10 | 32 |
//! | CCN | BASRA, BASRB | FF000014, 18 | 8 |
//! | CCN | CCR, TRA, EXPEVT, INTEVT | FF00001C, 20, 24, 28 | 32 |
//! | CCN | PVR (version, read only) | FF000030 | 32 |
//! | CCN | PTEA, QACR0, QACR1 | FF000034, 38, 3C | 32 |
//! | UBC | BARA, BAMRA, BBRA | FF200000, 04, 08 | 32, 8, 16 |
//! | UBC | BARB, BAMRB, BBRB | FF20000C, 10, 14 | 32, 8, 16 |
//! | UBC | BDRB, BDMRB, BRCR | FF200018, 1C, 20 | 32, 32, 16 |
//! | BSC | BCR1, BCR2 | FF800000, 04 | 32, 16 |
//! | BSC | WCR1, WCR2, WCR3, MCR | FF800008, 0C, 10, 14 | 32 |
//! | BSC | PCR, RTCSR, RTCNT, RTCOR, RFCR | FF800018, 1C, 20, 24, 28 | 16 |
//! | BSC | PCTRA, PDTRA | FF80002C, 30 | 32, 16 |
//! | BSC | PCTRB, PDTRB, GPIOIC | FF800040, 44, 48 | 32, 16, 16 |
//! | BSC | SDMR2, SDMR3 (write only, address carries the value) | FF90xxxx, FF94xxxx | 8 |
//! | DMAC | SARn, DARn, DMATCRn, CHCRn (n = 0..3) | FFA00000 + 10n + 0, 4, 8, C | 32 |
//! | DMAC | DMAOR | FFA00040 | 32 |
//! | CPG | FRQCR, STBCR, WTCNT, WTCSR, STBCR2 | FFC00000, 04, 08, 0C, 10 | 16, 8, 8/16, 8/16, 8 |
//! | RTC | R64CNT … RYRCNT, RSECAR … RMONAR, RCR1, RCR2 | FFC80000 – FFC8003C step 4 | 8 (RYRCNT 16) |
//! | INTC | ICR, IPRA, IPRB, IPRC | FFD00000, 04, 08, 0C | 16 |
//! | TMU | TOCR, TSTR | FFD80000, 04 | 8 |
//! | TMU | TCORn, TCNTn, TCRn (n = 0..2) | FFD80008 + 0Cn + 0, 4, 8 | 32, 32, 16 |
//! | TMU | TCPR2 | FFD8002C | 32 |
//! | SCI | SCSMR1, SCBRR1, SCSCR1, SCTDR1, SCSSR1, SCRDR1, SCSCMR1, SCSPTR1 | FFE00000 – FFE0001C step 4 | 8 |
//! | SCIF | SCSMR2, SCBRR2, SCSCR2, SCFTDR2, SCFSR2 | FFE80000, 04, 08, 0C, 10 | 16, 8, 16, 8, 16 |
//! | SCIF | SCFRDR2, SCFCR2, SCFDR2, SCSPTR2, SCLSR2 | FFE80014, 18, 1C, 20, 24 | 8, 16, 16, 16, 16 |
//! | H-UDI | SDIR, SDDR | FFF00000, 08 | 16, 32 |
//!
//! # Behaviour and quirks
//!
//! 1. **TMU (Official · \[2] TMU chapter; high).** Three 32-bit down
//!    counters. A channel counts while its TSTR bit is set, on the clock
//!    `TCRn.TPSC` selects (peripheral clock divided by 4, 16, 64, 256 or
//!    1024; the RTC output clock; an external clock). On underflow the UNF
//!    bit is set, TCNT reloads from TCOR, and with UNIE set the TUNIn
//!    interrupt is requested. TCOR and TCNT reset to `0xFFFFFFFF`. Channel 2
//!    also has input capture (TCPR2, ICPF, ICPE).
//! 2. **INTC (Official · \[2] INTC chapter; high).** IPRA holds the levels
//!    of TMU0, TMU1, TMU2 and RTC from the high nibble down; IPRB holds WDT,
//!    REF, SCI and a reserved nibble; IPRC holds GPIO, DMAC, SCIF and H-UDI.
//!    ICR: NMIL bit 15 (pin level, read only), MAI bit 14, NMIB bit 9, NMIE
//!    bit 8, IRLM bit 7.
//! 3. **DMAC (Official · \[2] DMAC chapter; high for the layout).** Four
//!    channels. CHCR: SSA 31:29, STC 28, DSA 27:25, DTC 24, DS 19, RL 18, AM
//!    17, AL 16, DM 15:14, SM 13:12, RS 11:8, TM 7, TS 6:4, IE 2, TE 1, DE 0.
//!    DMAOR: DDT 15, PR 9:8, AE 2, NMIF 1, DME 0. The console uses channel 2
//!    in on-demand data transfer mode for the graphics chip and the system
//!    bus DMA (\[3]; medium): that wiring belongs to the board crate.
//! 4. **MMUCR (Official · \[2] MMU chapter; high).** LRUI 31:26, URB 23:18,
//!    URC 15:10, SQMD 9, SV 8, TI 2, AT 0.
//! 5. **CCR (Official · \[2] cache chapter; high).** IIX 15, ICI 11, ICE 8,
//!    OIX 7, ORA 5, OCI 3, CB 2, WT 1, OCE 0. With ORA set, half of the
//!    operand cache becomes RAM at `0x7C000000–0x7FFFFFFF`.
//! 6. **Store queues (Official · \[2] cache chapter; high).** See
//!    [`store_queue_target`] and crate root quirk 7. With `MMUCR.SQMD` set a
//!    user-mode access to the queue area raises an address error.
//! 7. **SCIF (Official · \[2] SCIF chapter; medium).** A 16-byte transmit
//!    and a 16-byte receive FIFO. This is the console's serial port.
//! 8. **PVR (later SH7750 manual revisions; medium).** The version register
//!    is not in the first manual revisions. The value the console part
//!    returns is U-5203.
//!
//! # Known unknowns
//!
//! - U-5203 — the version register value and SH7091 differences.
//! - U-5211 — what area 7 does without the MMU, and accesses of a wrong size.
//! - The levels of the mode pins on the console, which decide the reset values
//!   of FRQCR, BCR1 and BCR2 (board crate).
//!
//! # References
//!
//! See the crate root header: \[2] SH7750 Series Hardware Manual, register
//! address appendix, and the MMU, cache, exception, INTC, BSC, DMAC, CPG,
//! RTC, TMU, SCI, SCIF, UBC and H-UDI chapters.
#![allow(clippy::cast_possible_truncation, clippy::cast_lossless)]
use top_state::pod_struct;

/// First address of the on-chip register window in P4.
pub const P4_REGISTERS: u32 = 0xFF00_0000;
/// First address of the area 7 mirror of the register window.
pub const AREA7_REGISTERS: u32 = 0x1F00_0000;
/// External addresses are the low 29 bits of a P0–P3 address.
pub const EXTERNAL_MASK: u32 = 0x1FFF_FFFF;

/// Cache and TLB controller, exception cause registers.
pub mod ccn {
    pub const PTEH: u32 = 0xFF00_0000;
    pub const PTEL: u32 = 0xFF00_0004;
    pub const TTB: u32 = 0xFF00_0008;
    pub const TEA: u32 = 0xFF00_000C;
    pub const MMUCR: u32 = 0xFF00_0010;
    pub const BASRA: u32 = 0xFF00_0014;
    pub const BASRB: u32 = 0xFF00_0018;
    pub const CCR: u32 = 0xFF00_001C;
    pub const TRA: u32 = 0xFF00_0020;
    pub const EXPEVT: u32 = 0xFF00_0024;
    pub const INTEVT: u32 = 0xFF00_0028;
    pub const PVR: u32 = 0xFF00_0030;
    pub const PTEA: u32 = 0xFF00_0034;
    pub const QACR0: u32 = 0xFF00_0038;
    pub const QACR1: u32 = 0xFF00_003C;

    /// MMUCR: address translation enable.
    pub const MMUCR_AT: u32 = 1 << 0;
    /// MMUCR: TLB invalidate (write one; reads zero).
    pub const MMUCR_TI: u32 = 1 << 2;
    /// MMUCR: single virtual memory mode.
    pub const MMUCR_SV: u32 = 1 << 8;
    /// MMUCR: store queue mode (1 = privileged access only).
    pub const MMUCR_SQMD: u32 = 1 << 9;
    /// MMUCR: UTLB replace counter, six bits.
    pub const MMUCR_URC_SHIFT: u32 = 10;
    /// MMUCR: UTLB replace boundary, six bits.
    pub const MMUCR_URB_SHIFT: u32 = 18;
    /// MMUCR: ITLB least recently used bits, six bits.
    pub const MMUCR_LRUI_SHIFT: u32 = 26;

    /// PTEH: virtual page number field.
    pub const PTEH_VPN: u32 = 0xFFFF_FC00;
    /// PTEH: address space identifier field.
    pub const PTEH_ASID: u32 = 0x0000_00FF;
    /// PTEL: physical page number field.
    pub const PTEL_PPN: u32 = 0x1FFF_FC00;
    /// PTEL: valid.
    pub const PTEL_V: u32 = 1 << 8;
    /// PTEL: page size, bits 7 and 4 (1 KiB, 4 KiB, 64 KiB, 1 MiB).
    pub const PTEL_SZ: u32 = (1 << 7) | (1 << 4);
    /// PTEL: protection key, two bits.
    pub const PTEL_PR: u32 = 0x3 << 5;
    /// PTEL: cacheable.
    pub const PTEL_C: u32 = 1 << 3;
    /// PTEL: dirty.
    pub const PTEL_D: u32 = 1 << 2;
    /// PTEL: shared between address spaces.
    pub const PTEL_SH: u32 = 1 << 1;
    /// PTEL: write-through.
    pub const PTEL_WT: u32 = 1 << 0;

    /// CCR: operand cache enable.
    pub const CCR_OCE: u32 = 1 << 0;
    /// CCR: write-through for P0, U0 and P3.
    pub const CCR_WT: u32 = 1 << 1;
    /// CCR: copy-back for P1.
    pub const CCR_CB: u32 = 1 << 2;
    /// CCR: operand cache invalidate.
    pub const CCR_OCI: u32 = 1 << 3;
    /// CCR: operand cache RAM mode.
    pub const CCR_ORA: u32 = 1 << 5;
    /// CCR: operand cache index mode.
    pub const CCR_OIX: u32 = 1 << 7;
    /// CCR: instruction cache enable.
    pub const CCR_ICE: u32 = 1 << 8;
    /// CCR: instruction cache invalidate.
    pub const CCR_ICI: u32 = 1 << 11;
    /// CCR: instruction cache index mode.
    pub const CCR_IIX: u32 = 1 << 15;

    /// QACR: the three AREA bits, external address bits 28:26.
    pub const QACR_AREA: u32 = 0x7 << 2;
}

/// User break controller.
pub mod ubc {
    pub const BARA: u32 = 0xFF20_0000;
    pub const BAMRA: u32 = 0xFF20_0004;
    pub const BBRA: u32 = 0xFF20_0008;
    pub const BARB: u32 = 0xFF20_000C;
    pub const BAMRB: u32 = 0xFF20_0010;
    pub const BBRB: u32 = 0xFF20_0014;
    pub const BDRB: u32 = 0xFF20_0018;
    pub const BDMRB: u32 = 0xFF20_001C;
    pub const BRCR: u32 = 0xFF20_0020;
}

/// Bus state controller and its general-purpose port registers.
pub mod bsc {
    pub const BCR1: u32 = 0xFF80_0000;
    pub const BCR2: u32 = 0xFF80_0004;
    pub const WCR1: u32 = 0xFF80_0008;
    pub const WCR2: u32 = 0xFF80_000C;
    pub const WCR3: u32 = 0xFF80_0010;
    pub const MCR: u32 = 0xFF80_0014;
    pub const PCR: u32 = 0xFF80_0018;
    pub const RTCSR: u32 = 0xFF80_001C;
    pub const RTCNT: u32 = 0xFF80_0020;
    pub const RTCOR: u32 = 0xFF80_0024;
    pub const RFCR: u32 = 0xFF80_0028;
    pub const PCTRA: u32 = 0xFF80_002C;
    pub const PDTRA: u32 = 0xFF80_0030;
    pub const PCTRB: u32 = 0xFF80_0040;
    pub const PDTRB: u32 = 0xFF80_0044;
    pub const GPIOIC: u32 = 0xFF80_0048;
    /// SDMR2 window base (write only).
    pub const SDMR2: u32 = 0xFF90_0000;
    /// SDMR3 window base (write only).
    pub const SDMR3: u32 = 0xFF94_0000;
}

/// Direct memory access controller.
pub mod dmac {
    /// SAR0; channel n is at `SAR0 + 0x10 * n`.
    pub const SAR0: u32 = 0xFFA0_0000;
    /// DAR0; channel n is at `DAR0 + 0x10 * n`.
    pub const DAR0: u32 = 0xFFA0_0004;
    /// DMATCR0; channel n is at `DMATCR0 + 0x10 * n`.
    pub const DMATCR0: u32 = 0xFFA0_0008;
    /// CHCR0; channel n is at `CHCR0 + 0x10 * n`.
    pub const CHCR0: u32 = 0xFFA0_000C;
    /// Distance between channels.
    pub const CHANNEL_STRIDE: u32 = 0x10;
    /// Number of channels.
    pub const CHANNELS: usize = 4;
    pub const DMAOR: u32 = 0xFFA0_0040;
    /// DMATCR holds a 24-bit count; zero means 2^24 transfers.
    pub const DMATCR_MASK: u32 = 0x00FF_FFFF;

    /// CHCR: channel enable.
    pub const CHCR_DE: u32 = 1 << 0;
    /// CHCR: transfer end flag.
    pub const CHCR_TE: u32 = 1 << 1;
    /// CHCR: interrupt enable.
    pub const CHCR_IE: u32 = 1 << 2;
    /// CHCR: transfer size, three bits (quadword, byte, word, longword,
    /// 32-byte block).
    pub const CHCR_TS: u32 = 0x7 << 4;
    /// CHCR: transmit mode (0 cycle steal, 1 burst).
    pub const CHCR_TM: u32 = 1 << 7;
    /// CHCR: resource select, four bits.
    pub const CHCR_RS: u32 = 0xF << 8;
    /// CHCR: source address mode, two bits (fixed, increment, decrement).
    pub const CHCR_SM: u32 = 0x3 << 12;
    /// CHCR: destination address mode, two bits.
    pub const CHCR_DM: u32 = 0x3 << 14;
    /// CHCR: acknowledge level.
    pub const CHCR_AL: u32 = 1 << 16;
    /// CHCR: acknowledge mode.
    pub const CHCR_AM: u32 = 1 << 17;
    /// CHCR: request check level.
    pub const CHCR_RL: u32 = 1 << 18;
    /// CHCR: request sense (edge or level).
    pub const CHCR_DS: u32 = 1 << 19;
    /// CHCR: destination wait control select.
    pub const CHCR_DTC: u32 = 1 << 24;
    /// CHCR: destination space attribute, three bits.
    pub const CHCR_DSA: u32 = 0x7 << 25;
    /// CHCR: source wait control select.
    pub const CHCR_STC: u32 = 1 << 28;
    /// CHCR: source space attribute, three bits.
    pub const CHCR_SSA: u32 = 0x7 << 29;

    /// DMAOR: master enable.
    pub const DMAOR_DME: u32 = 1 << 0;
    /// DMAOR: NMI flag.
    pub const DMAOR_NMIF: u32 = 1 << 1;
    /// DMAOR: address error flag.
    pub const DMAOR_AE: u32 = 1 << 2;
    /// DMAOR: priority mode, two bits.
    pub const DMAOR_PR: u32 = 0x3 << 8;
    /// DMAOR: on-demand data transfer mode.
    pub const DMAOR_DDT: u32 = 1 << 15;
}

/// Clock pulse generator and watchdog timer.
pub mod cpg {
    pub const FRQCR: u32 = 0xFFC0_0000;
    pub const STBCR: u32 = 0xFFC0_0004;
    pub const WTCNT: u32 = 0xFFC0_0008;
    pub const WTCSR: u32 = 0xFFC0_000C;
    pub const STBCR2: u32 = 0xFFC0_0010;
}

/// On-chip real-time clock (not the console's battery-backed clock, which
/// is in the sound chip).
pub mod rtc {
    pub const R64CNT: u32 = 0xFFC8_0000;
    pub const RSECCNT: u32 = 0xFFC8_0004;
    pub const RMINCNT: u32 = 0xFFC8_0008;
    pub const RHRCNT: u32 = 0xFFC8_000C;
    pub const RWKCNT: u32 = 0xFFC8_0010;
    pub const RDAYCNT: u32 = 0xFFC8_0014;
    pub const RMONCNT: u32 = 0xFFC8_0018;
    pub const RYRCNT: u32 = 0xFFC8_001C;
    pub const RSECAR: u32 = 0xFFC8_0020;
    pub const RMINAR: u32 = 0xFFC8_0024;
    pub const RHRAR: u32 = 0xFFC8_0028;
    pub const RWKAR: u32 = 0xFFC8_002C;
    pub const RDAYAR: u32 = 0xFFC8_0030;
    pub const RMONAR: u32 = 0xFFC8_0034;
    pub const RCR1: u32 = 0xFFC8_0038;
    pub const RCR2: u32 = 0xFFC8_003C;
}

/// Interrupt controller.
pub mod intc {
    pub const ICR: u32 = 0xFFD0_0000;
    pub const IPRA: u32 = 0xFFD0_0004;
    pub const IPRB: u32 = 0xFFD0_0008;
    pub const IPRC: u32 = 0xFFD0_000C;

    /// ICR: IRL pin mode (1 = four independent requests).
    pub const ICR_IRLM: u16 = 1 << 7;
    /// ICR: NMI edge select.
    pub const ICR_NMIE: u16 = 1 << 8;
    /// ICR: NMI accepted while SR.BL is set.
    pub const ICR_NMIB: u16 = 1 << 9;
    /// ICR: mask all interrupts while NMI is low.
    pub const ICR_MAI: u16 = 1 << 14;
    /// ICR: NMI pin level (read only).
    pub const ICR_NMIL: u16 = 1 << 15;

    /// A priority nibble of an IPR register; `slot` 3 is bits 15:12.
    #[must_use]
    pub const fn level(ipr: u16, slot: u32) -> u16 {
        (ipr >> (slot * 4)) & 0xF
    }

    /// IPRA slots, from bits 15:12 down.
    pub const IPRA_TMU0: u32 = 3;
    pub const IPRA_TMU1: u32 = 2;
    pub const IPRA_TMU2: u32 = 1;
    pub const IPRA_RTC: u32 = 0;
    /// IPRB slots.
    pub const IPRB_WDT: u32 = 3;
    pub const IPRB_REF: u32 = 2;
    pub const IPRB_SCI: u32 = 1;
    /// IPRC slots.
    pub const IPRC_GPIO: u32 = 3;
    pub const IPRC_DMAC: u32 = 2;
    pub const IPRC_SCIF: u32 = 1;
    pub const IPRC_HUDI: u32 = 0;
}

/// Timer unit.
pub mod tmu {
    pub const TOCR: u32 = 0xFFD8_0000;
    pub const TSTR: u32 = 0xFFD8_0004;
    /// TCOR0; channel n is at `TCOR0 + 0x0C * n`.
    pub const TCOR0: u32 = 0xFFD8_0008;
    /// TCNT0; channel n is at `TCNT0 + 0x0C * n`.
    pub const TCNT0: u32 = 0xFFD8_000C;
    /// TCR0; channel n is at `TCR0 + 0x0C * n`.
    pub const TCR0: u32 = 0xFFD8_0010;
    /// Distance between channels.
    pub const CHANNEL_STRIDE: u32 = 0x0C;
    /// Number of channels.
    pub const CHANNELS: usize = 3;
    pub const TCPR2: u32 = 0xFFD8_002C;
    /// Reset value of TCOR and TCNT.
    pub const COUNTER_RESET: u32 = 0xFFFF_FFFF;

    /// TCR: prescaler select, three bits.
    pub const TCR_TPSC: u16 = 0x7;
    /// TCR: clock edge, two bits (external clock only).
    pub const TCR_CKEG: u16 = 0x3 << 3;
    /// TCR: underflow interrupt enable.
    pub const TCR_UNIE: u16 = 1 << 5;
    /// TCR2: input capture control, two bits.
    pub const TCR_ICPE: u16 = 0x3 << 6;
    /// TCR: underflow flag.
    pub const TCR_UNF: u16 = 1 << 8;
    /// TCR2: input capture flag.
    pub const TCR_ICPF: u16 = 1 << 9;

    /// Divider of the peripheral clock for a TPSC value, or `None` for the
    /// RTC output clock (6), the external clock (7) and the reserved value.
    #[must_use]
    pub const fn prescaler(tpsc: u16) -> Option<u32> {
        match tpsc & 0x7 {
            0 => Some(4),
            1 => Some(16),
            2 => Some(64),
            3 => Some(256),
            4 => Some(1024),
            _ => None,
        }
    }
}

/// Serial communication interface (no FIFO).
pub mod sci {
    pub const SCSMR1: u32 = 0xFFE0_0000;
    pub const SCBRR1: u32 = 0xFFE0_0004;
    pub const SCSCR1: u32 = 0xFFE0_0008;
    pub const SCTDR1: u32 = 0xFFE0_000C;
    pub const SCSSR1: u32 = 0xFFE0_0010;
    pub const SCRDR1: u32 = 0xFFE0_0014;
    pub const SCSCMR1: u32 = 0xFFE0_0018;
    pub const SCSPTR1: u32 = 0xFFE0_001C;
}

/// Serial communication interface with FIFO: the console serial port.
pub mod scif {
    pub const SCSMR2: u32 = 0xFFE8_0000;
    pub const SCBRR2: u32 = 0xFFE8_0004;
    pub const SCSCR2: u32 = 0xFFE8_0008;
    pub const SCFTDR2: u32 = 0xFFE8_000C;
    pub const SCFSR2: u32 = 0xFFE8_0010;
    pub const SCFRDR2: u32 = 0xFFE8_0014;
    pub const SCFCR2: u32 = 0xFFE8_0018;
    pub const SCFDR2: u32 = 0xFFE8_001C;
    pub const SCSPTR2: u32 = 0xFFE8_0020;
    pub const SCLSR2: u32 = 0xFFE8_0024;
    /// Depth of each FIFO in bytes.
    pub const FIFO_DEPTH: usize = 16;
}

/// User debug interface.
pub mod hudi {
    pub const SDIR: u32 = 0xFFF0_0000;
    pub const SDDR: u32 = 0xFFF0_0008;
}

/// First address of the store-queue area.
pub const STORE_QUEUE_BASE: u32 = 0xE000_0000;
/// Last address of the store-queue area.
pub const STORE_QUEUE_LAST: u32 = 0xE3FF_FFFF;
/// Address bits that select the store-queue area.
pub const STORE_QUEUE_AREA_MASK: u32 = 0xFC00_0000;

/// True when `address` is in the store-queue area.
#[must_use]
pub const fn is_store_queue(address: u32) -> bool {
    address & STORE_QUEUE_AREA_MASK == STORE_QUEUE_BASE
}

/// Which queue (0 or 1) an address in the store-queue area selects.
#[must_use]
pub const fn store_queue_index(address: u32) -> usize {
    ((address >> 5) & 1) as usize
}

/// Which longword (0–7) of the queue a write to `address` fills.
#[must_use]
pub const fn store_queue_word(address: u32) -> usize {
    ((address >> 2) & 7) as usize
}

/// External address of the 32-byte block that PREF on `address` writes with
/// the MMU off: QACR area bits in 28:26, address bits 25:5, low five bits
/// zero. `qacr` is QACR0 or QACR1 as [`store_queue_index`] selects. With
/// the MMU on the upper bits come from the UTLB instead ([`crate::mmu`]).
#[must_use]
pub const fn store_queue_target(address: u32, qacr: u32) -> u32 {
    ((qacr & ccn::QACR_AREA) << 24) | (address & 0x03FF_FFE0)
}

/// The two store queues: eight longwords each.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoreQueues {
    pub sq: [[u32; 8]; 2],
}
pod_struct!(StoreQueues {
    1 => sq: [[u32; 8]; 2],
});

impl StoreQueues {
    /// Empty queues. The content after reset is undefined; zero is a
    /// deterministic choice.
    #[must_use]
    pub const fn new() -> Self {
        Self { sq: [[0; 8]; 2] }
    }

    /// A longword write into the queue area.
    pub const fn write(&mut self, address: u32, value: u32) {
        self.sq[store_queue_index(address)][store_queue_word(address)] = value;
    }

    /// The 32 bytes of the queue that `address` selects.
    #[must_use]
    pub fn block(&self, address: u32) -> [u8; 32] {
        let mut bytes = [0; 32];
        let words = &self.sq[store_queue_index(address)];
        for (bytes, word) in bytes.chunks_exact_mut(4).zip(words) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }
}

impl Default for StoreQueues {
    fn default() -> Self {
        Self::new()
    }
}
