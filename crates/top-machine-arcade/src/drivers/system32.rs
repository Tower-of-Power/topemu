// SPDX-License-Identifier: MPL-2.0
//! Single-screen Sega System 32 on the Arcade crystal grid.
//!
//! ## Register / port map
//! C00000–0E carries the two JAMMA ports, start, coin, service, test,
//! four DIP switches and Microwire pins. C00050–56 selects a driving
//! ADC channel. C00060–64 is the parallel four-player harness.
//!
//! ## Behaviour and quirks
//! 1. The driving panel connects buttons 1 and 2 to A1 and A2. ADC
//!    channels 0–2 are steering, accelerator and brake in that order.
//! 2. First use seeds 64 big-endian words. A saved array takes precedence.
//!    Use the 93C46 data-sheet maximum durations pending U-5720.
//! 3. At the end of each frame expose the current 320 or 416 columns.
//!    Vertical cabinet reflection leaves the scanned board memory alone.
//!
//! ## Known unknowns
//! U-5721 covers the nominal raster and U-5722 covers input sampling.
//! The auxiliary socket is verified but motion hardware is outside M1.
//!
//! ## References
//! - Single-source, docs/research/system32/README.md:62-67,166-233,
//!   plan.md:147-164,184-201 and inventory.tsv. MAME contributors,
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/sega/segas32.cpp:1491-1621,2073-2152,4556-4557,5972.
//! - 93C46 bounds, crates/top-cart/src/microwire.rs:71-74 and
//!   crates/top-eeprom-93c46/src/lib.rs:34-54.

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DipBank, DipSetting, DipSwitch,
    DriverInfo, GameDef, LoadedRegions, NvramDecl, NvramKind, PlayerInput as Player, RegionId,
    ScreenOrientation, ScreenSpec, VisibleRect, romset::system32 as sets,
};
use top_arcade_system32::{
    Board, Cabinet as Wiring, DOT_HZ, EepromTiming, Event, HEIGHT, Inputs, MASTER_HZ, Outputs,
    Regions, WIDTH,
};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

const fn ticks(ms: u64) -> u64 {
    (MASTER_HZ as u64 * ms).div_ceil(1000)
}

const TIMING: EepromTiming = EepromTiming {
    write: ticks(2),
    erase: ticks(2),
    write_all: ticks(15),
    erase_all: ticks(6),
};

macro_rules! switch {
    ($key:literal, $mask:literal) => {
        DipSwitch {
            key: $key,
            mask: $mask,
            default: $mask,
            settings: &[
                DipSetting {
                    key: "off",
                    bits: $mask,
                },
                DipSetting { key: "on", bits: 0 },
            ],
        }
    };
}

pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::System32,
    epoch: 1,
    clock: ClockRatio::new(MASTER_HZ as u64, 1),
    screen: ScreenSpec {
        width: 416,
        height: 262,
        visible: VisibleRect {
            x: 0,
            y: 0,
            width: 416,
            height: 224,
        },
        orientation: ScreenOrientation::Rot0,
        refresh: ClockRatio::new(60, 1),
        pixel_clock: ClockRatio::new(DOT_HZ as u64, 1),
    },
    dips: &[DipBank {
        switches: &[
            switch!("sw1", 1),
            switch!("sw2", 2),
            switch!("sw3", 4),
            switch!("sw4", 8),
        ],
    }],
    nvram: &[NvramDecl {
        key: "eeprom",
        kind: NvramKind::Eeprom93c46,
        length: 128,
        erased: 0xff,
    }],
};

macro_rules! cabinet {
    ($set:ident, $title:literal) => {
        pub const $set: GameDef = GameDef {
            title: $title,
            driver: &DRIVER,
            set: &sets::$set,
        };
    };
}
cabinet!(RADM, "Rad Mobile");
cabinet!(SPIDMAN, "Spider-Man: The Videogame (World)");
cabinet!(SPIDMANU, "Spider-Man: The Videogame (USA)");
pub const HOLO: GameDef = GameDef {
    title: "Holosseum",
    driver: &DriverInfo {
        screen: ScreenSpec {
            orientation: ScreenOrientation::FlipY,
            ..DRIVER.screen
        },
        ..DRIVER
    },
    set: &sets::HOLO,
};

/// Extra contacts separate from the common digital cabinet state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Panel {
    pub board_test: bool,
    pub steering: u8,
    pub accelerator: u8,
    pub brake: u8,
}

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pub(crate) game: &'static GameDef,
    wiring: Wiring,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: u8,
        kept: Option<&[u8]>,
    ) -> Result<Box<Self>, StateError> {
        let (wiring, set) = match game.set.set_name {
            "radm" => (Wiring::Driving, &sets::RADM),
            "spidman" => (Wiring::FourPlayer, &sets::SPIDMAN),
            "spidmanu" => (Wiring::FourCoin, &sets::SPIDMANU),
            "holo" => (Wiring::Standard, &sets::HOLO),
            _ => return Err(StateError::Identity),
        };
        if !set.regions.iter().all(|r| {
            regions
                .get(r.id)
                .is_some_and(|bytes| bytes.len() == r.length)
        }) || regions.byte_len() != set.regions.iter().map(|r| r.length as u64).sum::<u64>()
        {
            return Err(StateError::Identity);
        }
        let get = |id| regions.get(id).map(Box::from).ok_or(StateError::Identity);
        let mut board = Board::new(
            wiring,
            Regions {
                program: get(RegionId::MainCpu)?,
                audio: get(RegionId::AudioCpu)?,
                tiles: get(RegionId::Graphics)?,
                sprites: get(sets::SPRITES)?,
            },
            dips,
            TIMING,
        )
        .map_err(|_| StateError::Identity)?;
        if let Some(image) = kept.or_else(|| regions.get(RegionId::NvramDefault)) {
            board.seed_eeprom(image.try_into().map_err(|_| StateError::InvalidScalar)?);
        }
        Ok(Box::new(Self {
            params: Parameters::system32(game.driver, dips, regions, *board.config(), wiring),
            board,
            game,
            wiring,
            pixels: vec![0; WIDTH * HEIGHT].into(),
        }))
    }

    #[must_use]
    pub fn driving(&self) -> bool {
        self.wiring == Wiring::Driving
    }

    #[must_use]
    pub fn players(&self) -> usize {
        match self.wiring {
            Wiring::Driving => 1,
            Wiring::Standard => 2,
            Wiring::FourPlayer | Wiring::FourCoin => 4,
        }
    }

    #[must_use]
    pub fn outputs(&self) -> Outputs {
        self.board.outputs()
    }

    #[must_use]
    pub fn panel(&self) -> Panel {
        let pins = self.board.inputs();
        Panel {
            board_test: pins.switches & 8 != 0,
            steering: pins.analog[0],
            accelerator: pins.analog[1],
            brake: pins.analog[2],
        }
    }

    pub(crate) fn set_panel(&mut self, panel: Panel) {
        let mut pins = self.board.inputs();
        pins.switches = pins.switches & !8 | u8::from(panel.board_test) << 3;
        if self.driving() {
            pins.analog = [panel.steering, panel.accelerator, panel.brake, 0];
        }
        self.board.set_inputs(pins);
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let pins = self.board.inputs();
        let mut held = CabinetInput::IDLE;
        for (seat, p) in held.players.iter_mut().enumerate() {
            let pad = u16::from(pins.players[seat]);
            let actions = if self.driving() {
                (pad & 6) >> 1
            } else {
                pad & 7
            };
            p.bits = (pad >> 5 & 0b0101)
                | (pad >> 3 & 0b1010)
                | (actions << 4)
                | (u16::from(pins.starts >> seat & 1) << 10);
        }
        held.switches.bits = pins.coins
            | ((pins.switches & 1) * Switch::SERVICE1)
            | ((pins.switches >> 1 & 1) * Switch::TEST)
            | ((pins.switches >> 2 & 1) * Switch::SERVICE2);
        held
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        let switches = held.switches.bits;
        let old = self.board.inputs();
        let mut pins = Inputs {
            coins: switches & 15,
            switches: u8::from(switches & Switch::SERVICE1 != 0)
                | u8::from(switches & Switch::TEST != 0) << 1
                | u8::from(switches & Switch::SERVICE2 != 0) << 2
                | (old.switches & 8),
            analog: old.analog,
            ..Inputs::default()
        };
        for (seat, player) in held.players[..self.players()].iter().enumerate() {
            pins.starts |= u8::from(player.bits & Player::START != 0) << seat;
            let bits = player.bits.to_le_bytes()[0];
            pins.players[seat] = match self.wiring {
                Wiring::Driving => bits >> 3 & 6,
                Wiring::Standard | Wiring::FourPlayer | Wiring::FourCoin => {
                    let mask = if self.wiring == Wiring::Standard {
                        7
                    } else {
                        3
                    };
                    ((bits & 0b0101) << 5) | ((bits & 0b1010) << 3) | (bits >> 4 & mask)
                }
            };
        }
        self.board.set_inputs(pins);
    }

    /// Rebuild the cabinet view from the saved scanout, including reflection.
    pub fn restore_picture(&self, sink: &mut impl Sink) {
        let mut pixels = vec![0; WIDTH * HEIGHT];
        present(
            &self.board,
            self.game.driver.screen.orientation,
            &mut pixels,
            sink,
        );
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let target = exec.target();
        let before = self.board.tick();
        if target <= before {
            return;
        }
        while self.board.tick() < target {
            let now = self.board.tick();
            let boundary = self.game.driver.next_frame(now);
            let stop = boundary.map_or(target, |at| at.min(target));
            self.board.advance(stop - now, |tick, event| {
                if let Event::Stereo(sample) = event {
                    sink.audio(tick - 1, sample);
                }
            });
            if boundary == Some(stop) {
                present(
                    &self.board,
                    self.game.driver.screen.orientation,
                    &mut self.pixels,
                    sink,
                );
            }
        }
        exec.note_commit(0, target - 1);
        exec.count(|c| c.masters[0].steps += target - before);
    }
}

fn present(
    board: &Board,
    orientation: ScreenOrientation,
    pixels: &mut [u32],
    sink: &mut impl Sink,
) {
    for (y, row) in board.frame_rgb().chunks_exact(WIDTH * 3).enumerate() {
        let line = if orientation == ScreenOrientation::FlipY {
            HEIGHT - 1 - y
        } else {
            y
        };
        let dest = &mut pixels[line * WIDTH..][..WIDTH];
        for (pixel, rgb) in dest.iter_mut().zip(row.chunks_exact(3)) {
            *pixel = u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
        }
    }
    sink.frame_with_width(
        board.tick().saturating_sub(1),
        pixels,
        board.visible_width(),
    );
}
