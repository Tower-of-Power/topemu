// SPDX-License-Identifier: MPL-2.0
//! PSG dispatch and the power-on anchored 48 kHz mixer timeline (ADR-0033 §5).

use top_audio::pce::{PceMixState, PceMixer};
use top_bus::av::{FrameSink, PcmBatch};
use top_state::Pod;
use top_time::PceTimebase as Grid;

use super::decode::{PortRead, PortWrite};

pub(super) const PATH: [u8; 4] = *b"MIX0";
pub(super) const CHUNK: [u8; 4] = *b"PCMX";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct MixState {
    #[id(1)]
    pub next_index: u64,
    #[id(2)]
    pub last_edge: u64,
    #[id(3)]
    pub area: [i64; 2],
    #[id(4)]
    pub held: [i64; 2],
    #[id(5)]
    pub previous_input: [i64; 2],
    #[id(6)]
    pub previous_output: [i64; 2],
}

impl MixState {
    pub fn valid(self, cut: u64) -> bool {
        self.last_edge == cut
            && self.next_index == cut.saturating_sub(1) / Grid::PCM
            && self.area == [0; 2]
            && self.held == [0; 2]
            && self.previous_input == [0; 2]
            && self.previous_output == [0; 2]
    }
}

pub(super) enum Sound {
    Silent(MixState),
    Cd(PceMixer),
}

impl Sound {
    pub fn save(&self) -> MixState {
        match self {
            Self::Silent(state) => *state,
            Self::Cd(_) => MixState::default(),
        }
    }

    pub const fn peek(&self, latch: u8) -> PortRead {
        match self {
            Self::Silent(_) | Self::Cd(_) => PortRead::driven(latch),
        }
    }

    pub fn write(&mut self, _register: u8, _data: u8, _at: u64) -> PortWrite {
        match self {
            Self::Silent(_) | Self::Cd(_) => PortWrite::IGNORED,
        }
    }

    pub fn reset(&mut self, at: u64) {
        if let Self::Cd(mixer) = self {
            mixer.reset(at, |_, _| {}).expect("mixer at current edge");
        }
    }

    pub fn next_edge(&self) -> u64 {
        match self {
            Self::Silent(s) => (s.next_index + 1) * Grid::PCM,
            Self::Cd(mixer) => mixer.next_deadline(),
        }
    }

    pub fn close_output(&mut self, at: u64, sink: &mut dyn FrameSink) -> bool {
        let due = self.next_edge() == at;
        match self {
            Self::Silent(state) => {
                if due {
                    sink.pcm(PcmBatch {
                        first: state.next_index,
                        rate: 48_000,
                        frames: &[[0, 0]],
                    });
                    state.next_index += 1;
                }
                state.last_edge = at;
            }
            Self::Cd(mixer) if due => {
                mixer
                    .advance(at, |first, frame| {
                        sink.pcm(PcmBatch {
                            first,
                            rate: 48_000,
                            frames: &[frame],
                        });
                    })
                    .expect("ordered PCE mixer edges");
            }
            Self::Cd(_) => {}
        }
        due
    }

    pub fn service_sources(&mut self, _at: u64) {
        match self {
            Self::Silent(_) | Self::Cd(_) => {}
        }
    }

    pub fn advance_cut(&mut self, cut: u64) {
        if let Self::Silent(state) = self {
            state.last_edge = cut;
        }
    }

    pub fn set_cdda(&mut self, at: u64, sample: [i16; 2]) {
        if let Self::Cd(mixer) = self {
            mixer
                .set_cdda(at, sample, |_, _| {})
                .expect("output closed before CD-DA update");
        }
    }

    pub fn set_adpcm(&mut self, at: u64, predictor: u16) {
        if let Self::Cd(mixer) = self {
            mixer
                .set_adpcm(at, Some(predictor), |_, _| {})
                .expect("output closed before ADPCM update");
        }
    }

    pub fn write_fader(&mut self, at: u64, value: u8) {
        if let Self::Cd(mixer) = self {
            mixer
                .write_fader(at, value, |_, _| {})
                .expect("output closed before fader write");
        }
    }

    pub fn cd_mix(&self) -> PceMixState {
        match self {
            Self::Silent(_) => PceMixState::default(),
            Self::Cd(mixer) => mixer.state(),
        }
    }
}
