// SPDX-License-Identifier: MPL-2.0
//! Capcom CPS Changer console assembly. The game unit contains the whole
//! board. Only a verified home profile can be attached.
//!
//! ## Register / port map
//! Two parallel pads at 0x800000 and 0x800018. No operator controls.
//!
//! ## Behaviour and quirks
//! 1. Select and the extra actions share the cabinet's former system port.
//! 2. DIP lines stay high. The cabinet meter output is disconnected.
//! 3. Time uses the Arcade crystal grid, with a separate CPSC identity.
//!
//! ## Known unknowns
//! U-5602 covers physical pad mapping. U-5603 covers the SFZ63B decoder.
//!
//! ## References
//! - docs/research/cps1/plan.md:52-95 and README.md:143-175, single-source.
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps1.cpp:14427-14461,15183-15188.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
use alloc::{boxed::Box, vec};
use sha2::{Digest, Sha256};
use top_arcade::{
    BoardId, ClockRatio, DriverInfo, DriverRegistry, GameDef, LoadedRegions, RegionId,
    ScreenOrientation, ScreenSpec, VisibleRect, romset::cps1::SFZCH,
};
pub use top_arcade_cps1::{AUDIO_HZ, FRAME_TICKS, HEIGHT, MASTER_HZ, Output, Pad, WIDTH};
use top_arcade_cps1::{Board, Config, Inputs, Profile, Regions, Scalars};
use top_state::{
    MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Visitor},
};
use top_time::Time;
mod run;
pub use run::{CpsChanger, CpsChangerExt};

pub const MACHINE_TAG: [u8; 4] = *b"CPSC";
pub const EPOCH: u32 = 2;
pub static REGISTRY: DriverRegistry = DriverRegistry {
    games: &[GameDef {
        title: "Street Fighter Zero",
        set: &SFZCH,
        driver: &DriverInfo {
            board_id: BoardId::Cps1,
            epoch: EPOCH,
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
            nvram: &[],
        },
    }],
    auxiliary: &[],
};

#[derive(Clone, Copy)]
struct Media {
    digest: [u8; 32],
    len: u64,
    fingerprint: [u8; 16],
}
impl Media {
    fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: EPOCH,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: &MACHINE_TAG,
                },
                IdentityField {
                    name: "profile",
                    bytes: b"sfzch",
                },
            ],
            manifest: &[Medium {
                hash: self.digest,
                len: self.len,
            }],
        })
    }
}
pub struct Machine {
    media: Media,
    board: Board,
    pixels: Box<[u32]>,
}
impl Machine {
    fn new(game: &GameDef, regions: &LoadedRegions) -> Result<Self, StateError> {
        if game.set.set_name != SFZCH.set_name || game.driver.board_id != BoardId::Cps1 {
            return Err(StateError::Identity);
        }
        let get = |id| regions.get(id).map(Box::from).ok_or(StateError::Identity);
        let board = Board::new(
            Profile::Sfzch,
            Regions {
                program: get(RegionId::MainCpu)?,
                graphics: get(RegionId::Graphics)?,
                audio: get(RegionId::AudioCpu)?,
                samples: get(RegionId::Samples)?,
            },
            [0xff; 3],
        )
        .map_err(|_| StateError::Identity)?;
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(EPOCH.to_be_bytes());
        hash.update(MASTER_HZ.to_be_bytes());
        hash.update(Self::resource_table().fingerprint().to_be_bytes());
        hash.update([board.profile() as u8]);
        hash.update(regions.digest);
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Ok(Self {
            board,
            media: Media {
                digest: regions.digest,
                len: regions.byte_len(),
                fingerprint,
            },
            pixels: vec![0; WIDTH * HEIGHT].into(),
        })
    }
    #[must_use]
    pub const fn pads(&self) -> [Pad; 2] {
        self.board.inputs().pads
    }
    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.board.frame_rgb()
    }
    fn set_inputs(&mut self, pads: [Pad; 2]) -> Result<(), StateError> {
        if pads
            .iter()
            .any(|pad| pad.directions > 15 || pad.actions > 63)
        {
            return Err(StateError::InvalidScalar);
        }
        self.board.set_inputs(Inputs {
            pads,
            ..Inputs::IDLE
        });
        Ok(())
    }
    fn advance<X: top_core::Exec>(
        &mut self,
        exec: &mut top_core::Execution<'_, X>,
        emit: impl FnMut(u64, Output<'_>),
    ) {
        let target = exec.target();
        let before = self.board.tick();
        if target > before {
            self.board.present(target, &mut self.pixels, emit);
            exec.note_commit(0, target - 1);
            exec.count(|c| c.masters[0].steps += target - before);
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = MACHINE_TAG;
    const VERSION: u16 = Board::VERSION;
    fn config(&self) -> &Config {
        self.board.config()
    }
    fn save_scalars(&self, out: &mut Scalars) {
        self.board.save_scalars(out);
    }
    fn load_scalars(&mut self, s: &Scalars) {
        self.board.load_scalars(s);
    }
    fn validate(s: &Scalars, cfg: &Config) -> Result<(), StateError> {
        Board::validate(s, cfg)
    }
    fn validate_cut(s: &Scalars, cfg: &Config, cut: Time) -> Result<(), StateError> {
        Board::validate_cut(s, cfg, cut)
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        self.board.blocks(f);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        self.board.blocks_mut(f);
    }
    fn describe_instances<W: Put>(w: &mut W) {
        w.put(&[1, 0, 0, 0]);
        w.put(&MACHINE_TAG);
        Self::VERSION.put(w);
        Scalars::describe(w);
    }
    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, f: F) {
        s.hashes(MACHINE_TAG, f);
    }
}
impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), file::Error> {
        s.visit_file(MACHINE_TAG, v)
    }
}
#[test]
fn changer_layout_is_locked() {
    file::assert_locked_layout(MACHINE_TAG, 1, file::layout::<top_arcade_cps1::Registers>());
}
