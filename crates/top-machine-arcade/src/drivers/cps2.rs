// SPDX-License-Identifier: MPL-2.0
//! CP System II digital cabinets and the synthetic six-button diagnostic.
//!
//! ## Register / port map
//! 804000 reads the two sticks and primary buttons. 804010 carries the
//! kick harness or players 3 and 4. 804020 carries starts, coins, test,
//! service and EEPROM DO.
//!
//! ## Behaviour and quirks
//! 1. Button six of P2 occupies coin 3 on the kick harness only.
//! 2. A frame ends just before the first dot of the next raster. The
//!    board supplies absolute PCM timestamps starting at tick zero.
//! 3. Only the 128-byte array survives power loss. Pin state and busy
//!    deadlines belong to the running board.
//! 4. The original cabinets boot through the cipher of the board, with the
//!    20-byte configuration of their own revision. Never mount a different
//!    set because that member is absent.
//!    Only 19XX rotates the native scanout in this group (single-source).
//! 5. The two digital Phoenix cabinets have separate program identities.
//! 6. Every production cabinet uses the generic ×16 EEPROM with
//!    single-source busy intervals of 1.75 ms for a write, 1 ms for an erase
//!    and 8 ms for either bulk operation. These are comparison defaults
//!    pending U-5642.
//!
//! ## Known unknowns
//! U-5642 covers production EEPROM timings. The diagnostic has its own
//! short delays. U-5661 covers volume stepping.
//!
//! ## References
//! - docs/research/cps2/README.md:61-101,161-188,206-218 and plan.md:94-195.
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps2.cpp:1134-1202,1422-1476,1572-1654,1676-1706,
//!   12571-12573,12594,12606,12614,12619,12668,12686,12694,12703,12716,
//!   12731,12741,12760,12790,12801,12822,12850,12856 (revision and panel).
//! - Same revision, src/mame/capcom/cps2.cpp:1378-1403,1835,1867-1872,
//!   12865,12904 and src/devices/machine/eeprom.cpp:42-45,115-158.

use crate::{Parameters, Sink, state::DriverConfig};
use alloc::{boxed::Box, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DriverInfo, GameDef,
    LoadedRegions, NvramDecl, NvramKind, PlayerInput, RegionId, ScreenOrientation, ScreenSpec,
    VisibleRect, romset::cps2 as sets,
};
use top_arcade_cps2::{
    Board, EepromTiming, Event, FRAME_TICKS, HEIGHT, Inputs, KEY_LEN, MASTER_HZ, Pad, Panel,
    Profile, Regions, WIDTH,
};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

const EEPROM: NvramDecl = NvramDecl {
    key: "eeprom",
    kind: NvramKind::Eeprom93c46,
    length: 128,
    erased: 0xff,
};
const DIAGNOSTIC_TIMING: EepromTiming = EepromTiming {
    write: 101,
    erase: 77,
    write_all: 255,
    erase_all: 99,
};
const TICKS_PER_US: u64 = MASTER_HZ as u64 / 1_000_000;
const CABINET_TIMING: EepromTiming = EepromTiming {
    write: 1750 * TICKS_PER_US,
    erase: 1000 * TICKS_PER_US,
    write_all: 8000 * TICKS_PER_US,
    erase_all: 8000 * TICKS_PER_US,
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

static PHOENIX: DriverInfo = DriverInfo { ..DRIVER };
pub const SSF2UD: GameDef = GameDef {
    title: "Super Street Fighter II: The New Challengers (USA 930911 Phoenix Edition)",
    driver: &PHOENIX,
    set: &sets::SSF2UD,
};
pub const PROGEARUD: GameDef = GameDef {
    title: "Progear (USA 010117 Phoenix Edition)",
    driver: &PHOENIX,
    set: &sets::PROGEARUD,
};

static UPRIGHT: DriverInfo = DriverInfo { ..DRIVER };
static ROTATED: DriverInfo = DriverInfo {
    screen: ScreenSpec {
        orientation: ScreenOrientation::Rot270,
        ..DRIVER.screen
    },
    ..UPRIGHT
};

// Keep the panel alongside the exact socket inventory and orientation.
macro_rules! inventories {
    ($($set:ident, $panel:ident, $driver:ident, $title:literal;)+) => {
        $(pub const $set: GameDef = GameDef {
            title: $title,
            driver: &$driver,
            set: &sets::$set,
        };)+
        const PANELS: &[(&GameDef, Panel)] = &[$((&$set, Panel::$panel)),+];
    };
}

inventories! {
    SSF2, SixButton, UPRIGHT, "Super Street Fighter II: The New Challengers (World 931005)";
    SSF2U, SixButton, UPRIGHT, "Super Street Fighter II: The New Challengers (USA 930911)";
    SSF2T, SixButton, UPRIGHT, "Super Street Fighter II Turbo (World 940223)";
    SFA, SixButton, UPRIGHT, "Street Fighter Alpha: Warriors' Dreams (Europe 950727)";
    SFA2, SixButton, UPRIGHT, "Street Fighter Alpha 2 (Europe 960229)";
    SFA3, SixButton, UPRIGHT, "Street Fighter Alpha 3 (Europe 980904)";
    VSAV, SixButton, UPRIGHT, "Vampire Savior: The Lord of Vampire (Europe 970519)";
    MVSC, SixButton, UPRIGHT, "Marvel vs. Capcom: Clash of Super Heroes (Europe 980123)";
    XMVSF, SixButton, UPRIGHT, "X-Men vs. Street Fighter (Europe 961004)";
    MSH, SixButton, UPRIGHT, "Marvel Super Heroes (Europe 951024)";
    DSTLK, SixButton, UPRIGHT, "Darkstalkers: The Night Warriors (Europe 940705)";
    AVSP, ThreePlayer, UPRIGHT, "Alien vs. Predator (Europe 940520)";
    DDSOM, FourPlayer, UPRIGHT, "Dungeons & Dragons: Shadow over Mystara (Europe 960619)";
    DDTOD, FourPlayer, UPRIGHT, "Dungeons & Dragons: Tower of Doom (Europe 940412)";
    PROGEAR, ThreeButton, UPRIGHT, "Progear (USA 010117)";
    NINETEEN_XX, TwoButton, ROTATED, "19XX: The War Against Destiny (Europe 960104)";
    NINETEEN_44, TwoButton, UPRIGHT, "1944: The Loop Master (Europe 000620)";
    GIGAWING, TwoButton, UPRIGHT, "Giga Wing (USA 990222)";
    SPF2T, TwoButton, UPRIGHT, "Super Puzzle Fighter II Turbo (Europe 960529)";
}

/// Identify only a declared driver and socket pair, independent of media.
#[must_use]
pub fn wiring(game: &GameDef) -> Option<(Profile, Panel)> {
    let matches = |known: &GameDef| {
        core::ptr::eq(game.driver, known.driver) && core::ptr::eq(game.set, known.set)
    };
    if matches(&GAME) {
        return Some((Profile::Synthetic, Panel::SixButton));
    }
    if matches(&SSF2UD) {
        return Some((Profile::Phoenix, Panel::SixButton));
    }
    if matches(&PROGEARUD) {
        return Some((Profile::Phoenix, Panel::ThreeButton));
    }
    PANELS
        .iter()
        .find(|(known, _)| matches(known))
        .map(|&(_, panel)| (Profile::Protected, panel))
}

/// Automatic discovery of real cabinets requires their own program sockets.
#[must_use]
pub fn requires_program_match(game: &GameDef) -> bool {
    game.driver.board_id == BoardId::Cps2 && !core::ptr::eq(game.set, GAME.set)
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
        kept: Option<&[u8]>,
    ) -> Result<Box<Self>, StateError> {
        let (profile, panel) = wiring(game).ok_or(StateError::Identity)?;
        let timing = match profile {
            Profile::Synthetic if sets::is_diagnostic(regions) => DIAGNOSTIC_TIMING,
            Profile::Protected | Profile::Phoenix => {
                let layout = crate::REGISTRY
                    .resolve(game.set)
                    .map_err(|_| StateError::Identity)?;
                if !regions.assembled_from(&layout) {
                    return Err(StateError::Identity);
                }
                CABINET_TIMING
            }
            _ => return Err(StateError::Identity),
        };
        let erased = [EEPROM.erased; EEPROM.length];
        let retained = kept
            .unwrap_or(&erased)
            .try_into()
            .map_err(|_| StateError::InvalidScalar)?;
        let get = |id| regions.get(id).map(Box::from).ok_or(StateError::Identity);
        // The staging area of the configuration ends in padding.
        let key = match profile {
            Profile::Protected => regions
                .get(RegionId::Key)
                .and_then(|area| area.get(..KEY_LEN))
                .map(Box::from)
                .ok_or(StateError::Identity)?,
            _ => Box::default(),
        };
        let board = Board::new(
            profile,
            panel,
            Regions {
                program: get(RegionId::MainCpu)?,
                key,
                graphics: get(RegionId::Graphics)?,
                audio: get(RegionId::AudioCpu)?,
                samples: get(RegionId::Samples)?,
                device: get(sets::DEVICE)?,
            },
            timing,
            retained,
        )
        .map_err(|_| StateError::Identity)?;
        Ok(Box::new(Self {
            game,
            params: Parameters::new(
                game.driver,
                &[],
                regions,
                DriverConfig::Cps2(*board.config()),
            ),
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
        held.switches.bits =
            (u8::from(pins.service) * Switch::SERVICE1) | (u8::from(pins.test) * Switch::TEST);
        for (i, pad) in pins.pads.iter().enumerate() {
            held.switches.bits |= u8::from(pad.coin) << i;
        }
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
