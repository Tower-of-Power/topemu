// SPDX-License-Identifier: MPL-2.0
//! What an access to each unit reaches, and the error for one that is not
//! modelled (crate note 6).

use core::fmt;

use top_pippin::map::Unit;
use top_ppc::Size;

/// What an access to a unit reads or changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reach {
    /// Registers of the host bridge. Nothing but the processor changes them.
    Bridge,
    /// The interrupt controller and the DMA channels. Both are at the
    /// position of the access: the channels run before each part of a step.
    IoController,
    /// A unit that is decoded and not modelled, by the name of its error.
    Refused(&'static str),
}

/// The one table of what an access can observe or change. A device that
/// joins the machine gets its row here, and the row says what has to run
/// up to the access first.
#[must_use]
pub const fn reach(unit: Unit) -> Reach {
    match unit {
        Unit::PciConfigAddress | Unit::PciConfigData | Unit::MemoryController => Reach::Bridge,
        Unit::IoController => Reach::IoController,
        Unit::Video => Reach::Refused("Pippin video controller is not modelled"),
        Unit::ColourTable => Reach::Refused("Pippin colour table is not modelled"),
        Unit::PciIo => Reach::Refused("Pippin expansion bus I/O space is not modelled"),
        Unit::PciSpecial => Reach::Refused("Pippin expansion bus special cycle is not modelled"),
        Unit::Scsi => Reach::Refused("Pippin first SCSI controller is not modelled"),
        Unit::ScsiFast => Reach::Refused("Pippin second SCSI controller is not modelled"),
        Unit::Ethernet | Unit::EthernetRom => {
            Reach::Refused("Pippin Ethernet controller is not modelled")
        }
        Unit::Serial | Unit::SerialCompact => {
            Reach::Refused("Pippin serial controller is not modelled")
        }
        Unit::Audio => Reach::Refused("Pippin audio codec is not modelled"),
        Unit::Floppy => Reach::Refused("Pippin floppy controller is not modelled"),
        Unit::Via => Reach::Refused("Pippin VIA is not modelled"),
        Unit::ChipSelect(_) => Reach::Refused("Pippin I/O chip select is not modelled"),
    }
}

/// Who made an access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Master {
    Processor,
    /// A DMA channel by its number.
    Channel(u8),
}

/// Something the machine does not model and does not guess.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// An access to a unit, or to a register that is not known.
    Access {
        unit: Unit,
        /// Physical address.
        address: u32,
        size: Size,
        write: bool,
        master: Master,
    },
    /// An instruction word that the core does not implement.
    Instruction(u32),
}

impl Refusal {
    /// The unit and the reason, without the address.
    #[must_use]
    pub const fn evidence(&self) -> &'static str {
        match self {
            Self::Access { unit, .. } => match reach(*unit) {
                Reach::Refused(name) => name,
                Reach::Bridge => "Pippin host bridge does not answer DMA in this model",
                Reach::IoController => "Pippin I/O controller register is not modelled",
            },
            Self::Instruction(_) => "PowerPC 603 instruction is not modelled",
        }
    }
}

/// A [`Refusal`] and where the program was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Refused {
    pub refusal: Refusal,
    /// Address of the instruction, effective.
    pub pc: u32,
    /// Core clock at which the refused part starts.
    pub clock: u64,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.refusal.evidence())?;
        match self.refusal {
            Refusal::Access {
                address,
                size,
                write,
                master,
                ..
            } => {
                let way = if write { "write" } else { "read" };
                write!(f, ": {}-byte {way} at {address:#010x}", size.bytes())?;
                if let Master::Channel(channel) = master {
                    write!(f, " by DMA channel {channel}")?;
                }
            }
            Refusal::Instruction(word) => write!(f, ": {word:#010x}")?,
        }
        write!(f, ", program at {:#010x}", self.pc)
    }
}

impl core::error::Error for Refused {}
