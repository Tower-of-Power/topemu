// SPDX-License-Identifier: MPL-2.0
//! CP System cabinets, standard sound board.
//!
//! ## Register / port map
//! The board samples P1/P2 at 0x800000 and system and DIP A–C at
//! 0x800018..1f. The revision-specific kick register belongs to CPS-B.
//!
//! ## Behaviour and quirks
//! 1. JAMMA directions arrive in reverse order to the board pins.
//! 2. Three independent active-low switch banks default to open.
//! 3. Only the two coin slots, service and test pins reach this board.
//!
//! ## Known unknowns
//! U-5604 covers per-title DIP meanings and factory positions.
//!
//! ## References
//! - docs/research/cps1/README.md:143-175 and plan.md:82-118, single-source.
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps1_v.cpp:1780-1786,1821-1838,1874-1889.

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DriverInfo, GameDef,
    LoadedRegions, PlayerInput, RegionId, ScreenOrientation, ScreenSpec, VisibleRect,
    romset::cps1 as sets,
};
use top_arcade_cps1::{
    Board, FRAME_TICKS, HEIGHT, Inputs, MASTER_HZ, Output, Pad, Profile, Regions, WIDTH,
};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Cps1,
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
    dips: &[super::SWITCH_BANK; 3],
    nvram: &[],
};

macro_rules! cabinet {
    ($set:ident,$title:literal) => {
        pub const $set: GameDef = GameDef {
            title: $title,
            driver: &DRIVER,
            set: &sets::$set,
        };
    };
}
cabinet!(FFIGHT, "Final Fight");
cabinet!(SF2, "Street Fighter II: The World Warrior");
cabinet!(
    SF2EE,
    "Street Fighter II: The World Warrior (World, revision E)"
);
cabinet!(
    SF2UE,
    "Street Fighter II: The World Warrior (USA, revision E)"
);
cabinet!(SF2CE, "Street Fighter II': Champion Edition");

cabinet!(SF2HF, "Street Fighter II': Hyper Fighting");
cabinet!(SF2RB, "Street Fighter II': Champion Edition (Rainbow)");
cabinet!(SF2M4, "Street Fighter II': Champion Edition (M4)");
cabinet!(SF2M5, "Street Fighter II': Champion Edition (M5)");
cabinet!(SF2M6, "Street Fighter II': Champion Edition (M6)");
cabinet!(SF2M7, "Street Fighter II': Champion Edition (M7)");
cabinet!(SF2YYC, "Street Fighter II': Champion Edition (YYC)");
cabinet!(
    SF2KORYU,
    "Street Fighter II': Champion Edition (Xiang Long)"
);

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pub(crate) game: &'static GameDef,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: [u8; 3],
    ) -> Result<Box<Self>, StateError> {
        let profile = match game.set.set_name {
            "ffight" => Profile::Ffight,
            "sf2" => Profile::Sf2,
            "sf2ee" => Profile::Sf2ee,
            "sf2ue" => Profile::Sf2ue,
            "sf2ce" | "sf2hf" => Profile::Sf2ce,
            "sf2rb" => Profile::Rainbow,
            "sf2m4" => Profile::Sf2M4,
            "sf2m5" | "sf2m6" | "sf2m7" | "sf2yyc" | "sf2koryu" => Profile::Sf2M,
            _ => return Err(StateError::Identity),
        };
        let get = |id| regions.get(id).map(Box::from).ok_or(StateError::Identity);
        let board = Board::new(
            profile,
            Regions {
                program: get(RegionId::MainCpu)?,
                graphics: get(RegionId::Graphics)?,
                audio: get(RegionId::AudioCpu)?,
                samples: get(RegionId::Samples)?,
            },
            dips,
        )
        .map_err(|_| StateError::Identity)?;
        Ok(Box::new(Self {
            params: Parameters::new(
                &DRIVER,
                &dips,
                regions,
                crate::state::DriverConfig::Cps1(*board.config(), profile as u8),
            ),
            board,
            game,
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
        held.switches.bits = u8::from(pins.coins[0])
            | u8::from(pins.coins[1]) << 1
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
                    select: false,
                }
            }),
            coins: [Switch::COIN1, Switch::COIN2].map(|mask| switches & mask != 0),
            service: switches & Switch::SERVICE1 != 0,
            test: switches & Switch::TEST != 0,
        });
    }
    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let target = exec.target();
        let before = self.board.tick();
        if target > before {
            self.board
                .present(target, &mut self.pixels, |tick, event| match event {
                    Output::Frame(pixels) => sink.frame(tick, pixels),
                    Output::Sample(sample) => sink.audio(tick, [sample; 2]),
                });
            exec.note_commit(0, target - 1);
            exec.count(|c| c.masters[0].steps += target - before);
        }
    }
}
