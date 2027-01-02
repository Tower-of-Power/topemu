// SPDX-License-Identifier: MPL-2.0
//! CP System III on the Arcade grid, preinstalled or with its disc drive.
//!
//! ## Register / port map
//! 05000000/04 JAMMA and CN1, 05000008 coin outputs, 05001000 settings,
//! 03000001 odd cartridge FRAM bytes. The board owns all other decodes.
//!
//! ## Behaviour and quirks
//! 1. The crystal runs independently of the 175 MHz grid. Publish a raster
//!    at vertical blank, including every field crossed in a single run.
//! 2. A populated socket holds one physical flash lane. The original bytes
//!    stay immutable. Only completed operations change the saved XOR patch.
//! 3. The project diagnostic owns its own timing and plain cartridge. A
//!    commercial set mounts the security cartridge and key of its recipe.
//!    A set that installs from a disc starts with blank SIMMs and needs the
//!    disc at every start, also after the installation. What the boot ROM
//!    writes to the SIMMs is the same saved patch as in quirk 2.
//! 4. The diagnostic has no physical DIP banks. Holding Test at reset
//!    changes the register-programmed active width on the next scan.
//!
//! ## Known unknowns
//! U-5681/5682 cover bus timing and cartridge behaviour. U-5690 covers
//! wide geometry. U-5684 covers the controller and the drive.
//!
//! ## References
//! - docs/research/cps3/README.md:69–118,180–225,294–321 (single-source).
//! - docs/research/cps3/plan.md:72–150,169–219 (assembly and acceptance).
//! - crates/top-arcade-cps3/src/lib.rs:7–47 (board contract).

mod diagnostic;
mod retail;

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec, vec::Vec};
use top_arcade::{
    BoardId, CabinetInput, ClockRatio, DriverInfo, GameDef, LoadedRegions, NvramDecl, NvramKind,
    ScreenOrientation, ScreenSpec, VisibleRect, romset::cps3 as sets,
};
use top_arcade_cps3::{Board, CHIP_BYTES, CRYSTAL_HZ, Event, GRID_HZ, HEIGHT, Inputs, WIDE_WIDTH};
use top_core::{CdMedia, Exec, Execution};
use top_state::{StateError, Stateful, xxh64};

pub const MAX_WIDTH: u16 = 496;
const FIELD: u64 = 2730 * 264;
pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Cps3,
    epoch: 2,
    clock: ClockRatio::new(GRID_HZ as u64, 1),
    screen: ScreenSpec {
        width: 546,
        height: 264,
        visible: VisibleRect {
            x: 111,
            y: 21,
            width: 384,
            height: 224,
        },
        orientation: ScreenOrientation::Rot0,
        refresh: ClockRatio::new(CRYSTAL_HZ as u64, FIELD),
        pixel_clock: ClockRatio::new(CRYSTAL_HZ as u64, 5),
    },
    dips: &[],
    nvram: &[
        NvramDecl {
            key: "cps3-eeprom",
            kind: NvramKind::Eeprom93c46,
            length: 128,
            erased: 0,
        },
        NvramDecl {
            key: "cps3-fram",
            kind: NvramKind::Fram,
            length: 512,
            erased: 0,
        },
        NvramDecl {
            key: "cps3-simms",
            kind: NvramKind::Flash,
            length: CHIP_BYTES,
            erased: 0xff,
        },
    ],
};

pub const TEST: GameDef = GameDef {
    title: "CPS-3 cabinet diagnostic",
    driver: &DRIVER,
    set: &diagnostic::SET,
};

/// A cartridge without FRAM: the settings and the flash are its memory.
const RETAIL: DriverInfo = DriverInfo {
    nvram: &[DRIVER.nvram[0], DRIVER.nvram[2]],
    ..DRIVER
};

/// Every commercial cartridge, in the order of its recipes.
pub const GAMES: &[GameDef] = &listed::<{ sets::CARTRIDGES.len() }>();

const fn listed<const N: usize>() -> [GameDef; N] {
    let mut games = [TEST; N];
    let mut i = 0;
    while i < N {
        let cart = &sets::CARTRIDGES[i];
        games[i] = GameDef {
            title: cart.title,
            driver: if cart.fram { &DRIVER } else { &RETAIL },
            set: &cart.set,
        };
        i += 1;
    }
    games
}

/// The set installs its program from a disc.
#[must_use]
pub fn needs_disc(game: &GameDef) -> bool {
    game.driver.board_id == BoardId::Cps3 && !game.set.disks.is_empty()
}

/// Raw cabinet and cartridge images plus the base-bound family patch body.
#[derive(Clone, Copy, Default)]
pub struct Saves<'a> {
    pub eeprom: Option<&'a [u8]>,
    pub fram: Option<&'a [u8]>,
    pub simms: Option<&'a [u8]>,
}

pub struct Cabinet {
    pub(crate) game: &'static GameDef,
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        saves: Saves<'_>,
        disc: Option<CdMedia>,
    ) -> Result<Box<Self>, StateError> {
        if game.driver.board_id != BoardId::Cps3 {
            return Err(StateError::Identity);
        }
        if needs_disc(game) != disc.is_some() {
            return Err(StateError::IncompatibleOption("CPS-3 disc"));
        }
        let mut board = if game.set.set_name == TEST.set.set_name {
            diagnostic::mount(regions)?
        } else {
            retail::mount(game, regions)?
        };
        let params = Parameters::cps3(game.driver, regions, *board.config(), disc.as_ref());
        if let Some(media) = disc {
            board = board.with_disc(media);
        }
        if saves.eeprom.is_some() || saves.fram.is_some() || saves.simms.is_some() {
            let mut image = board.save_image();
            if let Some(data) = saves.eeprom {
                image.eeprom = data.try_into().map_err(|_| StateError::InvalidScalar)?;
            }
            if let Some(data) = saves.fram {
                image.fram = Some(data.try_into().map_err(|_| StateError::InvalidScalar)?);
            }
            if let Some(body) = saves.simms {
                let (base, patch) = body.split_first_chunk::<8>().ok_or(StateError::Truncated)?;
                if u64::from_be_bytes(*base) != image.base {
                    return Err(StateError::Identity);
                }
                if patch.last() == Some(&0) || patch.len() > image.patch.len() {
                    return Err(StateError::InvalidScalar);
                }
                image.patch[..patch.len()].copy_from_slice(patch);
                image.checksum = xxh64(image.base, &image.patch);
            }
            board
                .load_image(&image)
                .map_err(|_| StateError::InvalidScalar)?;
        }
        Ok(Box::new(Self {
            game,
            params,
            board,
            pixels: vec![0; WIDE_WIDTH * HEIGHT].into(),
        }))
    }

    /// The family body omits the positional codec's trailing zero padding.
    #[must_use]
    pub fn simms(&self) -> Vec<u8> {
        let image = self.board.save_image();
        let used = image
            .patch
            .iter()
            .rposition(|b| *b != 0)
            .map_or(0, |i| i + 1);
        let mut body = Vec::with_capacity(8 + used);
        body.extend_from_slice(&image.base.to_be_bytes());
        body.extend_from_slice(&image.patch[..used]);
        body
    }

    /// The SIMMs as the set supplies them, and as they are now.
    #[must_use]
    pub fn simm_cells(&self) -> (&[u8], &[u8]) {
        self.board.simm_cells()
    }

    #[must_use]
    pub const fn flash_revision(&self) -> u64 {
        self.board.flash_revision()
    }

    #[must_use]
    pub fn fram(&self) -> Option<&[u8]> {
        self.board.fram()
    }

    #[must_use]
    pub fn width(&self) -> u16 {
        if self.board.width() == WIDE_WIDTH {
            MAX_WIDTH
        } else {
            384
        }
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let pins = self.board.inputs();
        let mut held = CabinetInput::IDLE;
        for (player, bits) in held.players.iter_mut().zip(pins.players) {
            player.bits = bits;
        }
        held.switches.bits = pins.switches;
        held
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        self.board.set_inputs(Inputs {
            players: [held.players[0].bits, held.players[1].bits],
            switches: held.switches.bits,
        });
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let target = exec.target();
        let before = self.board.tick();
        while self.board.tick() < target {
            let span = target - self.board.tick();
            let blank = self.board.advance_to_blank(span, |at, event| {
                if let Event::Audio(sample) = event {
                    sink.audio(at, sample);
                }
            });
            if blank {
                let width = self.width();
                let pixels = &mut self.pixels[..usize::from(width) * HEIGHT];
                for (out, rgb) in pixels
                    .iter_mut()
                    .zip(self.board.frame_rgb().chunks_exact(3))
                {
                    *out = u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
                }
                sink.frame_with_width(self.board.tick() - 1, pixels, width);
            }
        }
        if target > before {
            exec.note_commit(0, target - 1);
            exec.count(|c| c.masters[0].steps += target - before);
        }
    }
}
