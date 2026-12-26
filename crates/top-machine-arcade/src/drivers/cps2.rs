// SPDX-License-Identifier: MPL-2.0
//! CP System II synthetic six-button cabinet.
//!
//! ## Register / port map
//! 804000 reads the two sticks and primary buttons. 804010 carries the
//! kick harness. 804020 carries starts, coins, test, service and EEPROM DO.
//!
//! ## Behaviour and quirks
//! 1. Button six of P2 occupies coin 3, so only two coins are connected.
//! 2. A frame ends just before the first dot of the next raster. The
//!    board supplies absolute PCM timestamps starting at tick zero.
//! 3. Only the 128-byte array survives power loss. Pin state and busy
//!    deadlines belong to the running board.
//!
//! ## Known unknowns
//! U-5642 covers production EEPROM timings. These short tick counts are
//! properties of the diagnostic part only. U-5661 covers volume stepping.
//!
//! ## References
//! - docs/research/cps2/README.md:61-101,161-188,206-218 and plan.md:94-195.
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps2.cpp:1134-1202,1422-1476,1572-1654,1694-1706.

use crate::{Parameters, Sink, state::DriverConfig};
use alloc::{boxed::Box, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DriverInfo, GameDef,
    LoadedRegions, NvramDecl, NvramKind, PlayerInput, RegionId, ScreenOrientation, ScreenSpec,
    VisibleRect, romset::cps2 as sets,
};
use top_arcade_cps2::{
    Board, EepromTiming, Event, FRAME_TICKS, HEIGHT, Inputs, MASTER_HZ, Pad, Panel, Profile,
    Regions, WIDTH,
};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

const EEPROM: NvramDecl = NvramDecl {
    key: "eeprom",
    kind: NvramKind::Eeprom93c46,
    length: 128,
    erased: 0xff,
};
const TIMING: EepromTiming = EepromTiming {
    write: 101,
    erase: 77,
    write_all: 255,
    erase_all: 99,
};
pub static DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Cps2,
    epoch: 1,
    clock: ClockRatio::new(MASTER_HZ as u64, 1),
    screen: ScreenSpec {
        width: 512,
        height: 262,
        visible: VisibleRect {
            x: 64,
            y: 16,
            width: 384,
            height: 224,
        },
        orientation: ScreenOrientation::Rot0,
        refresh: ClockRatio::new(MASTER_HZ as u64, FRAME_TICKS),
        pixel_clock: ClockRatio::new(8_000_000, 1),
    },
    dips: &[],
    nvram: &[EEPROM],
};
pub const GAME: GameDef = GameDef {
    title: "CPS-2 Cabinet Diagnostic",
    driver: &DRIVER,
    set: &sets::DIAGNOSTIC,
};

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        kept: Option<&[u8]>,
    ) -> Result<Box<Self>, StateError> {
        if !core::ptr::eq(game.driver, GAME.driver)
            || !core::ptr::eq(game.set, GAME.set)
            || !sets::is_diagnostic(regions)
        {
            return Err(StateError::Identity);
        }
        let erased = [EEPROM.erased; EEPROM.length];
        let retained = kept
            .unwrap_or(&erased)
            .try_into()
            .map_err(|_| StateError::InvalidScalar)?;
        let get = |id| regions.get(id).map(Box::from).ok_or(StateError::Identity);
        let board = Board::new(
            Profile::Synthetic,
            Panel::SixButton,
            Regions {
                program: get(RegionId::MainCpu)?,
                graphics: get(RegionId::Graphics)?,
                audio: get(RegionId::AudioCpu)?,
                samples: get(RegionId::Samples)?,
                device: get(sets::DEVICE)?,
            },
            TIMING,
            retained,
        )
        .map_err(|_| StateError::Identity)?;
        Ok(Box::new(Self {
            params: Parameters::new(&DRIVER, &[], regions, DriverConfig::Cps2(*board.config())),
            board,
            pixels: vec![0; WIDTH * HEIGHT].into(),
        }))
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let pins = self.board.inputs();
        let mut held = CabinetInput::IDLE;
        for (player, pad) in held.players.iter_mut().zip(pins.pads) {
            player.bits = u16::from(pad.directions.reverse_bits() >> 4)
                | (u16::from(pad.actions) << 4)
                | (u16::from(pad.start) << 10);
        }
        held.switches.bits = u8::from(pins.pads[0].coin)
            | (u8::from(pins.pads[1].coin) * Switch::COIN2)
            | (u8::from(pins.service) * Switch::SERVICE1)
            | (u8::from(pins.test) * Switch::TEST);
        held
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        let switches = held.switches.bits;
        self.board.set_inputs(Inputs {
            pads: core::array::from_fn(|i| {
                let bits = held.players[i].bits;
                Pad {
                    directions: bits.to_le_bytes()[0].reverse_bits() >> 4,
                    actions: ((bits & PlayerInput::BUTTONS) >> 4).to_le_bytes()[0],
                    start: bits & PlayerInput::START != 0,
                    coin: switches & (Switch::COIN1 << i) != 0,
                }
            }),
            service: switches & Switch::SERVICE1 != 0,
            test: switches & Switch::TEST != 0,
            volume: [false; 2],
        });
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let target = exec.target();
        let before = self.board.tick();
        while self.board.tick() < target {
            let at = self.board.tick();
            let remaining = FRAME_TICKS - at % FRAME_TICKS;
            let ticks = remaining.min(target - at);
            self.board.advance(ticks, |tick, event| {
                if let Event::Audio(pair) = event {
                    sink.audio(tick, pair);
                }
            });
            if ticks == remaining {
                for (out, pixel) in self
                    .pixels
                    .iter_mut()
                    .zip(self.board.frame_rgb().chunks_exact(3))
                {
                    *out = u32::from_be_bytes([255, pixel[0], pixel[1], pixel[2]]);
                }
                sink.frame(self.board.tick() - 1, &self.pixels);
            }
        }
        if target > before {
            exec.note_commit(0, target - 1);
            exec.count(|c| c.masters[0].steps += target - before);
        }
    }
}
