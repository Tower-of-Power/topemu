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

/// The clocks of the only model that runs (U-4080).
pub(crate) const TIMING: Timing = Timing::FIRST_NTSC;
/// Kernel ticks in one CPU clock.
pub(crate) const TICKS_PER_PHI: u64 = TIMING.ticks_per_phi as u64;

/// Why a console cannot be built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// The model's video timing is not sourced (U-4080).
    Model(Model),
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
    /// Refuses a model that cannot run yet.
    pub fn power_on(
        model: Model,
        firmware: Firmware,
        cartridge: Option<Image>,
    ) -> Result<Self, LaunchError> {
        if model.timing() != Some(TIMING) {
            return Err(LaunchError::Model(model));
        }
        let slot = cartridge.clone().map_or(Inserted::Empty(Empty), |image| {
            Inserted::new(image, CARTRIDGE_RAM)
        });
        Ok(Self {
            board: Board::new(TIMING, firmware.chips.clone(), CELLS),
            params: Parameters::new(model, &firmware, cartridge.as_ref(), &slot),
            slot,
            panel: Panel::default(),
            sound: Sound::COLD,
            firmware,
            cartridge,
        })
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

    /// The tick the machine stands at.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.board.state().phi * TICKS_PER_PHI
    }

    pub(crate) const fn params(&self) -> &Parameters {
        &self.params
    }

    /// Runs every event before the tick `target`, which is a CPU clock.
    /// Returns the number of machine cycles that ended.
    pub(crate) fn run_until(&mut self, target: u64, sink: &mut impl BoardSink) -> u64 {
        let mut output = Wired {
            sound: &mut self.sound,
            sink,
        };
        self.board.run_until(
            target / TICKS_PER_PHI,
            &mut self.slot,
            self.panel,
            &mut output,
        )
    }
}
