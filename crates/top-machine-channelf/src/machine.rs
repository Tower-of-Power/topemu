// SPDX-License-Identifier: MPL-2.0
//! The console board, its panel and the cartridge, on the machine's clock.

use top_cart::channelf::Image;
use top_channelf::{Model, Timing, board::Board, cartridge::Inserted, ports::Panel, slot::Empty};
use top_state::MemId;

use crate::{
    Firmware,
    output::{BoardSink, Sound, Wired},
    state::{Parameters, SLOT_PATH, VIDEO_PATH},
};

const CELLS: MemId = MemId {
    path: VIDEO_PATH,
    key: 1,
};
const CARTRIDGE_RAM: MemId = MemId {
    path: SLOT_PATH,
    key: 1,
};

/// Why a console cannot be built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// The System II profile requires SL90025 in the first socket.
    SystemIiRequiresSl90025,
}

/// A Channel F at a CPU clock.
pub struct Machine {
    pub(crate) board: Board,
    pub(crate) slot: Inserted,
    pub(crate) panel: Panel,
    pub(crate) sound: Sound,
    firmware: Firmware,
    cartridge: Option<Image>,
    params: Parameters,
}

impl Machine {
    /// Powers the machine on, at the start of the reset sequence.
    ///
    /// # Errors
    /// Refuses the original first chip on System II.
    pub fn power_on(
        model: Model,
        firmware: Firmware,
        cartridge: Option<Image>,
    ) -> Result<Self, LaunchError> {
        if model == Model::SecondNtsc
            && firmware
                .first()
                .is_some_and(|image| image != Firmware::preferred(model))
        {
            return Err(LaunchError::SystemIiRequiresSl90025);
        }
        let slot = cartridge.clone().map_or(Inserted::Empty(Empty), |image| {
            Inserted::new(image, CARTRIDGE_RAM)
        });
        Ok(Self {
            board: Board::new(model.timing(), firmware.chips.clone(), CELLS),
            params: Parameters::new(model, &firmware, cartridge.as_ref(), &slot),
            slot,
            panel: Panel::default(),
            sound: Sound::COLD,
            firmware,
            cartridge,
        })
    }

    /// The launch profile, including the television standard.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.params.model()
    }

    #[must_use]
    pub const fn timing(&self) -> Timing {
        self.model().timing()
    }

    /// The console board.
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// The cartridge slot.
    #[must_use]
    pub const fn slot(&self) -> &Inserted {
        &self.slot
    }

    /// The switches held now.
    #[must_use]
    pub const fn panel(&self) -> Panel {
        self.panel
    }

    /// The firmware the machine was built with.
    #[must_use]
    pub const fn firmware(&self) -> &Firmware {
        &self.firmware
    }

    /// The cartridge the machine was built with.
    #[must_use]
    pub const fn cartridge(&self) -> Option<&Image> {
        self.cartridge.as_ref()
    }

    /// Read the program bus without issuing a ROMC cycle. Unoccupied
    /// addresses and the tail of a partially populated PSU read high.
    #[must_use]
    pub fn program_byte(&self, address: u16) -> u8 {
        let index = usize::from(address);
        if index < 0x800 {
            return self.firmware.chips[index / 0x400][index % 0x400];
        }
        if let Some(board) = self.slot.smi() {
            return board.read(address).unwrap_or(0xff);
        }
        self.cartridge()
            .and_then(|image| image.rom.get(index - 0x800))
            .copied()
            .unwrap_or(0xff)
    }

    /// The tick the machine stands at.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.board.state().phi * self.timing().ticks_per_phi as u64
    }

    pub(crate) const fn params(&self) -> &Parameters {
        &self.params
    }

    /// Runs every event before the tick `target`, which is a CPU clock.
    /// Returns the number of machine cycles that ended.
    pub(crate) fn run_until(&mut self, target: u64, sink: &mut impl BoardSink) -> u64 {
        let timing = self.timing();
        let mut output = Wired {
            timing,
            sound: &mut self.sound,
            sink,
        };
        self.board.run_until(
            target / u64::from(timing.ticks_per_phi),
            &mut self.slot,
            self.panel,
            &mut output,
        )
    }
}
