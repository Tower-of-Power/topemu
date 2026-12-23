// SPDX-License-Identifier: MPL-2.0
//! Address decode of the SCC68070 on-chip peripherals.
//!
//! # Register map
//!
//! All at `0x8000_xxxx`. Registers are byte-wide; the DMA registers may also
//! be accessed as words or longs and the two MMU registers as one word.
//! Official \[1] §14.
//!
//! | Low 16 bits | Register |
//! |---|---|
//! | `1001` | `LIR` latched interrupt priority |
//! | `2001`, `2003`, `2005`, `2007`, `2009` | I²C data, address, status, control, clock control |
//! | `2011`, `2013`, `2015`, `2017`, `2019`, `201B` | UART mode, status, clock select, command, transmit holding, receive holding |
//! | `2020`, `2021` | timer status, timer control |
//! | `2022`–`2029` | reload, T0, T1, T2, each high byte then low byte |
//! | `2045`, `2047` | `PICR1`, `PICR2` peripheral interrupt priority |
//! | `4000`–`403F` | DMA channel 1 |
//! | `4040`–`407F` | DMA channel 2 |
//! | `8000`, `8001` | MMU status, MMU control |
//! | `8040`–`807F` | eight MMU segment descriptors of 8 bytes |
//!
//! # Behaviour and quirks
//!
//! 1. **Select.** The on-chip space answers only when address bits 31–30 are
//!    `10` and the processor is in supervisor mode. In user mode the same
//!    address goes to the external bus. Official \[1] §5.12, Table 9.
//! 2. **No bus cycle.** An on-chip access does not appear on the external
//!    bus. Its clock cost is part of the instruction time.
//! 3. **Mirrors.** Whether address bits 29–16 are decoded is not stated.
//!    This decoder looks at the low 16 bits only and requires bits 29–16 to
//!    be zero; other addresses in the on-chip space decode to nothing
//!    ([U-4608]).
//! 4. **Holes.** Reserved locations inside the DMA blocks read as all ones.
//!    Other holes are not documented ([U-4608]).
//!
//! # Known unknowns
//!
//! - [U-4608]: mirrors and holes of the on-chip space.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.12, Table 9, §14.
//!
//! [U-4608]: ../../../docs/unknowns/U-4608-cdi-scc68070-on-chip-mirrors.md

/// Address bits that select the on-chip space, and their value.
pub const SELECT_MASK: u32 = 0xc000_0000;
pub const SELECT_VALUE: u32 = 0x8000_0000;
/// First address of the documented on-chip registers.
pub const BASE: u32 = 0x8000_0000;

/// True when an access is answered by the chip itself (quirk 1).
#[must_use]
pub const fn is_on_chip(address: u32, supervisor: bool) -> bool {
    supervisor && address & SELECT_MASK == SELECT_VALUE
}

/// I²C registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum I2cRegister {
    Data,
    Address,
    Status,
    Control,
    ClockControl,
}

/// UART registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UartRegister {
    Mode,
    Status,
    ClockSelect,
    Command,
    TransmitHolding,
    ReceiveHolding,
}

/// Timer registers. The 16-bit ones are addressed by byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimerRegister {
    Status,
    Control,
    Reload { low: bool },
    Counter { timer: u8, low: bool },
}

/// One on-chip register location.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Lir,
    I2c(I2cRegister),
    Uart(UartRegister),
    Timer(TimerRegister),
    Picr1,
    Picr2,
    /// Byte `offset` (0–63) of DMA channel `channel` (0 or 1).
    Dma {
        channel: u8,
        offset: u8,
    },
    MmuStatus,
    MmuControl,
    /// Byte `offset` (0–7) of segment descriptor `index` (0–7).
    MmuDescriptor {
        index: u8,
        offset: u8,
    },
}

impl Register {
    /// Decodes a byte address inside the on-chip space (quirk 3).
    #[must_use]
    pub const fn decode(address: u32) -> Option<Self> {
        if address & 0x3fff_0000 != 0 {
            return None;
        }
        let low = (address & 0xffff) as u16;
        Some(match low {
            0x1001 => Self::Lir,
            0x2001 => Self::I2c(I2cRegister::Data),
            0x2003 => Self::I2c(I2cRegister::Address),
            0x2005 => Self::I2c(I2cRegister::Status),
            0x2007 => Self::I2c(I2cRegister::Control),
            0x2009 => Self::I2c(I2cRegister::ClockControl),
            0x2011 => Self::Uart(UartRegister::Mode),
            0x2013 => Self::Uart(UartRegister::Status),
            0x2015 => Self::Uart(UartRegister::ClockSelect),
            0x2017 => Self::Uart(UartRegister::Command),
            0x2019 => Self::Uart(UartRegister::TransmitHolding),
            0x201b => Self::Uart(UartRegister::ReceiveHolding),
            0x2020 => Self::Timer(TimerRegister::Status),
            0x2021 => Self::Timer(TimerRegister::Control),
            0x2022 | 0x2023 => Self::Timer(TimerRegister::Reload { low: low & 1 != 0 }),
            0x2024..=0x2029 => Self::Timer(TimerRegister::Counter {
                timer: (((low - 0x2024) >> 1) & 3) as u8,
                low: low & 1 != 0,
            }),
            0x2045 => Self::Picr1,
            0x2047 => Self::Picr2,
            0x4000..=0x407f => Self::Dma {
                channel: ((low >> 6) & 1) as u8,
                offset: (low & 0x3f) as u8,
            },
            0x8000 => Self::MmuStatus,
            0x8001 => Self::MmuControl,
            0x8040..=0x807f => Self::MmuDescriptor {
                index: ((low >> 3) & 7) as u8,
                offset: (low & 7) as u8,
            },
            _ => return None,
        })
    }
}
