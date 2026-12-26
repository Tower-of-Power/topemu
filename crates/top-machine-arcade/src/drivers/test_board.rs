// SPDX-License-Identifier: MPL-2.0
//! Synthetic `TestBoard`, used only in `TopEmu`'s Arcade diagnostics.
//!
//! # Overview
//! One 48 kHz tick emits one stereo sample. Every 800 ticks the board
//! samples the controls and paints two markers on 320 × 224 bars.
//!
//! # Ports
//! P1/P2 read directions, six buttons and start. Cabinet bits 0–3 are
//! coin slots, 4–5 service, 6 test and 7 tilt. DIP bit 0 selects a test
//! grid and bit 1 doubles credits. Battery bytes 0–3 count insertions.
//!
//! # Behaviour and quirks
//! 1. Rising coin and service edges add credits before start consumes
//!    them. Tilt clears credits. Counts wrap at 256, credits saturate.
//! 2. A held button changes its player's marker, service inverts the
//!    picture and test shows a grid. The upper meter shows credits.
//! 3. Reset preserves battery, held inputs and absolute sample phase.
//!
//! # Known unknowns
//! None. This is a project-defined device, with no external hardware claims.
//!
//! # References
//! 1. `docs/adr/0075-arcade-family.md` §4 (normative).

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DipBank, DipSetting, DipSwitch,
    DriverInfo, GameDef, NvramDecl, NvramKind, PlayerInput as Player, RomSetDef, ScreenOrientation,
    ScreenSpec, VisibleRect,
};
use top_core::{Exec, Execution};
use top_state::Pod;

pub const WIDTH: u16 = 320;
pub const HEIGHT: u16 = 224;
pub const FRAME_TICKS: u64 = 800;
pub const RATE: u64 = 48_000;
pub const NVRAM_LEN: usize = 256;
pub const EPOCH: u32 = 1;
pub const DIPS: DipBank = DipBank {
    switches: &[
        DipSwitch {
            key: "test_mode",
            mask: 1,
            default: 0,
            settings: &[
                DipSetting {
                    key: "off",
                    bits: 0,
                },
                DipSetting { key: "on", bits: 1 },
            ],
        },
        DipSwitch {
            key: "coinage",
            mask: 2,
            default: 0,
            settings: &[
                DipSetting {
                    key: "one",
                    bits: 0,
                },
                DipSetting {
                    key: "two",
                    bits: 2,
                },
            ],
        },
    ],
};
pub const GAME: GameDef = GameDef {
    title: "Arcade Test Board",
    set: &RomSetDef::empty("test_board"),
    driver: &DriverInfo {
        board_id: BoardId::TestBoard,
        epoch: EPOCH,
        clock: ClockRatio::new(RATE, 1),
        screen: ScreenSpec {
            width: WIDTH,
            height: HEIGHT,
            visible: VisibleRect {
                x: 0,
                y: 0,
                width: WIDTH,
                height: HEIGHT,
            },
            orientation: ScreenOrientation::Rot0,
            refresh: ClockRatio::new(RATE, FRAME_TICKS),
            pixel_clock: ClockRatio::new(4_300_800, 1),
        },
        dips: &[DIPS],
        nvram: &[NvramDecl {
            key: "battery",
            kind: NvramKind::BatterySram,
            length: NVRAM_LEN,
            erased: 0,
        }],
    },
};

#[derive(Clone, Copy, Pod)]
pub(crate) struct State {
    #[id(1)]
    pub input: CabinetInput,
    #[id(2)]
    previous: CabinetInput,
    #[id(3)]
    x: [u16; 2],
    #[id(4)]
    y: [u16; 2],
    #[id(5)]
    credits: u8,
    #[id(6)]
    pub nvram: [u8; NVRAM_LEN],
}

const SIZE: u16 = 8;

impl State {
    pub(crate) const fn new(nvram: [u8; NVRAM_LEN]) -> Self {
        Self {
            input: CabinetInput::IDLE,
            previous: CabinetInput::IDLE,
            x: [76, 236],
            y: [108; 2],
            credits: 0,
            nvram,
        }
    }
    pub(crate) fn valid(&self) -> bool {
        self.input.valid()
            && self.previous.valid()
            && self.x.iter().all(|&x| x <= WIDTH - SIZE)
            && self.y.iter().all(|&y| y <= HEIGHT - SIZE)
    }
    fn sample(&mut self, dips: u8) {
        let edges = self.input.switches.bits & !self.previous.switches.bits;
        for slot in 0..4 {
            if edges & (1 << slot) != 0 {
                self.nvram[slot] = self.nvram[slot].wrapping_add(1);
                self.credits = self.credits.saturating_add(1 + (dips >> 1));
            }
        }
        if edges & (Switch::SERVICE1 | Switch::SERVICE2) != 0 {
            self.credits = self.credits.saturating_add(1);
        }
        for i in 0..2 {
            let keys = self.input.players[i].bits;
            if keys & !self.previous.players[i].bits & Player::START != 0 {
                self.credits = self.credits.saturating_sub(1);
            }
            let axis = |pos: u16, neg, pos_key, limit| {
                let delta = i16::from(keys & pos_key != 0) - i16::from(keys & neg != 0);
                pos.saturating_add_signed(delta * 2).min(limit)
            };
            self.x[i] = axis(self.x[i], Player::LEFT, Player::RIGHT, WIDTH - SIZE);
            self.y[i] = axis(self.y[i], Player::UP, Player::DOWN, HEIGHT - SIZE);
        }
        if self.input.switches.bits & Switch::TILT != 0 {
            self.credits = 0;
        }
        self.previous = self.input;
    }

    fn draw(&self, frame: u64, dips: u8, pixels: &mut [u32]) {
        const BARS: [u32; 8] = [
            0xff_ff_ff, 0xff_ff_00, 0x00_ff_ff, 0x00_ff_00, 0xff_00_ff, 0xff_00_00, 0x00_00_ff, 0,
        ];
        let switches = self.input.switches.bits;
        let grid = dips & 1 != 0 || switches & Switch::TEST != 0;
        let invert = if switches & (Switch::SERVICE1 | Switch::SERVICE2) != 0 {
            0xff_ff_ff
        } else {
            0
        };
        let width = usize::from(WIDTH);
        for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                let rgb = if grid {
                    if x % 16 == 0 || y % 16 == 0 {
                        0xff_ff_ff
                    } else {
                        0
                    }
                } else {
                    BARS[x * 8 / width]
                };
                *pixel = 0xff00_0000 | (rgb ^ invert);
            }
            if y < 5 {
                row[..(usize::from(self.credits) * 5).min(width)].fill(0xff42_2010);
            }
            for i in 0..2 {
                let top = usize::from(self.y[i]);
                if (top..top + usize::from(SIZE)).contains(&y) {
                    let left = usize::from(self.x[i]);
                    let keys = self.input.players[i].bits;
                    let colour = if keys & Player::START != 0 {
                        0xffe0_7020
                    } else if keys & Player::BUTTONS != 0 {
                        0xff50_78f0
                    } else if (frame / 12 + i as u64) % 2 == 0 {
                        0xff20_2020
                    } else {
                        0xffe0_e0e0
                    };
                    row[left..left + usize::from(SIZE)].fill(colour);
                }
            }
        }
    }
}

pub struct TestBoard {
    pub(crate) params: Parameters,
    pub(crate) now: u64,
    pub(crate) state: State,
    pixels: Box<[u32]>,
}

impl TestBoard {
    pub(crate) fn new(params: &Parameters, nvram: [u8; NVRAM_LEN]) -> Self {
        Self {
            params: *params,
            now: 0,
            state: State::new(nvram),
            pixels: vec![0; usize::from(WIDTH) * usize::from(HEIGHT)].into_boxed_slice(),
        }
    }
    pub(crate) fn reset(&mut self) {
        let input = self.state.input;
        self.state = State::new(self.state.nvram);
        self.state.input = input;
        self.state.previous = input;
    }
    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        while self.now < exec.target() {
            let tick = self.now;
            let sample = if tick % 96 < 48 { 4096 } else { -4096 };
            sink.audio(tick, [sample; 2]);
            self.now += 1;
            if self.now % FRAME_TICKS == 0 {
                self.state.sample(self.params.dips);
                self.state
                    .draw(self.now / FRAME_TICKS, self.params.dips, &mut self.pixels);
                sink.frame(tick, &self.pixels);
            }
            exec.note_commit(0, tick);
            exec.count(|c| c.masters[0].steps += 1);
        }
    }
}
