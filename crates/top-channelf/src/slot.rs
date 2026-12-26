// SPDX-License-Identifier: MPL-2.0
//! The cartridge slot (crate header quirk 7, plan decision D3).
//!
//! The connector carries the data bus, the five ROMC lines, the two clocks
//! and INT REQ, and no address bus. A cartridge is therefore a set of F8
//! memory devices with their own address registers and I/O ports, and the
//! slot contract is one call per machine cycle in two halves: what the
//! cartridge drives, then the settled bus.

use alloc::{boxed::Box, vec::Vec};

use top_f8::{Psu3851, PsuMask, PsuPins, ROM_LEN, Romc};

/// The first 1 KiB page a cartridge can answer: address `0800`.
pub const FIRST_PAGE: u8 = 2;
/// The last 1 KiB page of the 16-bit address space.
pub const LAST_PAGE: u8 = 63;
/// The most 3851 chips a cartridge can hold.
pub const MAX_CHIPS: usize = (LAST_PAGE - FIRST_PAGE + 1) as usize;
/// Port group given to cartridge chips whose mask is not known. Ports `FC`
/// to `FF` are used by no documented device.
const UNKNOWN_PORT_GROUP: u8 = 0x3f;
/// Fill for the unused tail of the last chip of a raw image.
const ROM_FILL: u8 = 0xff;
/// Pins of a cartridge chip: `port` from the board and no external
/// interrupt. The interrupt chain runs in address order here; the order on a
/// real cartridge is a board detail an image does not carry.
const fn chip_pins(port: [u8; 2], priority_in: bool) -> PsuPins {
    PsuPins {
        port,
        ext_int: false,
        priority_in,
    }
}

/// What is plugged into the slot.
pub trait Cartridge {
    /// The byte the cartridge puts on the data bus in a cycle with this ROMC
    /// state, or `None` when none of its devices drives.
    fn drive(&self, romc: Romc) -> Option<u8>;
    /// Ends the cycle on every device of the cartridge: `data` is the
    /// settled data bus byte and `phi` the cycle's length in CPU clocks.
    fn commit(&mut self, romc: Romc, phi: u8, data: u8);
    /// The cartridge pulls the INT REQ line.
    fn int_req(&self) -> bool {
        false
    }
}

/// An empty slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Empty;

impl Cartridge for Empty {
    fn drive(&self, _romc: Romc) -> Option<u8> {
        None
    }

    fn commit(&mut self, _romc: Romc, _phi: u8, _data: u8) {}
}

struct Chip {
    psu: Psu3851,
    rom: Box<[u8; ROM_LEN]>,
}

/// The standard cartridge board: a row of 3851 chips, 1 KiB each, on
/// consecutive pages from `0800`.
pub struct PsuSet {
    chips: Vec<Chip>,
}

impl PsuSet {
    /// Builds the board from a raw image whose first byte is at `0800`: one
    /// chip per 1 KiB, the last one padded. Bytes beyond address `FFFF` are
    /// ignored. The chips' real port groups and vectors are mask options
    /// that an image does not carry; they get an unused port group.
    #[must_use]
    pub fn from_image(image: &[u8]) -> Self {
        Self::with_ports(image, UNKNOWN_PORT_GROUP)
    }

    /// The same board with a known port group on its first chip.
    #[must_use]
    pub fn with_ports(image: &[u8], port_group: u8) -> Self {
        let chips = image
            .chunks(ROM_LEN)
            .zip(FIRST_PAGE..=LAST_PAGE)
            .map(|(chunk, page)| {
                let mut rom = Box::new([ROM_FILL; ROM_LEN]);
                rom[..chunk.len()].copy_from_slice(chunk);
                Chip {
                    psu: Psu3851::new(PsuMask {
                        page,
                        port_group: if page == FIRST_PAGE {
                            port_group
                        } else {
                            UNKNOWN_PORT_GROUP
                        },
                        vector: 0,
                    }),
                    rom,
                }
            })
            .collect();
        Self { chips }
    }

    /// The number of chips on the board.
    #[must_use]
    pub fn len(&self) -> usize {
        self.chips.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chips.is_empty()
    }

    /// One chip's device state, for savestates and the debugger.
    #[must_use]
    pub fn chip(&self, index: usize) -> Option<&Psu3851> {
        self.chips.get(index).map(|chip| &chip.psu)
    }

    /// Each device with the ROM behind it, in priority order.
    pub fn devices(&self) -> impl Iterator<Item = (&Psu3851, &[u8; ROM_LEN])> {
        self.chips.iter().map(|chip| (&chip.psu, &*chip.rom))
    }

    /// Savestate and debugger access.
    pub fn chip_mut(&mut self, index: usize) -> Option<&mut Psu3851> {
        self.chips.get_mut(index).map(|chip| &mut chip.psu)
    }
}

impl PsuSet {
    /// [`Cartridge::drive`] with the levels the board puts on the first
    /// chip's two ports.
    pub(crate) fn drive_with(&self, romc: Romc, mut port: [u8; 2]) -> Option<u8> {
        // Chips on distinct pages never answer together; if copies of an
        // address register ever disagree, the bytes combine as on the
        // console board (U-4084).
        let mut priority = true;
        self.chips
            .iter()
            .filter_map(|chip| {
                let pins = chip_pins(core::mem::take(&mut port), priority);
                priority = chip.psu.priority_out(priority);
                chip.psu.drive(romc, &chip.rom, pins)
            })
            .reduce(|held, byte| held & byte)
    }
}

impl Cartridge for PsuSet {
    fn drive(&self, romc: Romc) -> Option<u8> {
        self.drive_with(romc, [0; 2])
    }

    fn commit(&mut self, romc: Romc, phi: u8, data: u8) {
        let mut priority = true;
        for chip in &mut self.chips {
            let pins = chip_pins([0; 2], priority);
            priority = chip.psu.priority_out(priority);
            chip.psu.commit(romc, phi, data, pins);
        }
    }

    fn int_req(&self) -> bool {
        // The chain passes INT REQ on from any chip that requests service.
        self.chips.iter().any(|chip| chip.psu.int_req(true))
    }
}
