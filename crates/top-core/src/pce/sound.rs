// SPDX-License-Identifier: MPL-2.0
//! PSG dispatch and the power-on anchored 48 kHz mixer timeline (ADR-0033 §5).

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
}

impl Sound {
    pub const fn save(&self) -> MixState {
        match self {
            Self::Silent(state) => *state,
        }
    }

    pub const fn peek(&self, latch: u8) -> PortRead {
        match self {
            Self::Silent(_) => PortRead::driven(latch),
        }
    }

    pub fn write(&mut self, _register: u8, _data: u8, _at: u64) -> PortWrite {
        match self {
            Self::Silent(_) => PortWrite::IGNORED,
        }
    }

    pub fn reset(&mut self, _at: u64) {
        match self {
            Self::Silent(_) => {}
        }
    }

    pub fn next_edge(&self) -> u64 {
        (self.save().next_index + 1) * Grid::PCM
    }

    pub fn close_output(&mut self, at: u64, sink: &mut dyn FrameSink) -> bool {
        let due = self.next_edge() == at;
        let Self::Silent(state) = self;
        if due {
            sink.pcm(PcmBatch {
                first: state.next_index,
                rate: 48_000,
                frames: &[[0, 0]],
            });
            state.next_index += 1;
        }
        state.last_edge = at;
        due
    }

    pub fn service_sources(&mut self, _at: u64) {
        match self {
            Self::Silent(_) => {}
        }
    }

    pub fn advance_cut(&mut self, cut: u64) {
        let Self::Silent(state) = self;
        state.last_edge = cut;
    }
}
