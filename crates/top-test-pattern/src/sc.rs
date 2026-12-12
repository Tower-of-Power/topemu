// SPDX-License-Identifier: MPL-2.0
//! Synthetic SC keyboard probe shared by the desktop and libretro tests.

use alloc::{boxed::Box, vec};

#[must_use]
pub fn probe() -> Box<[u8]> {
    let mut rom = vec![0; 0x100];
    let init = [0x31, 0xff, 0xc7, 0x3e, 0x92, 0xd3, 0xdf]; // SP, then mode 0.
    rom[..init.len()].copy_from_slice(&init);
    let mut pc = init.len();
    for (row, pair) in [(0, 0), (1, 2), (6, 4), (7, 6)] {
        let scan = [
            0x3e,
            row,
            0xd3,
            0xde, // Select row.
            0xdb,
            0xdc,
            0x32,
            pair,
            0xc0, // A into WRAM.
            0xdb,
            0xdd,
            0x32,
            pair + 1,
            0xc0, // B into WRAM.
        ];
        rom[pc..pc + scan.len()].copy_from_slice(&scan);
        pc += scan.len();
    }
    rom[pc..pc + 3].copy_from_slice(&[0xc3, 7, 0]);
    rom[0x66..0x71].copy_from_slice(&[0xf5, 0x3a, 8, 0xc0, 0x3c, 0x32, 8, 0xc0, 0xf1, 0xed, 0x45]);
    rom.into_boxed_slice()
}

#[allow(clippy::struct_excessive_bools)] // Independent levels from the test keyboard and pad.
pub struct Step {
    pub a: bool,
    pub s: bool,
    pub shift: bool,
    pub reset: bool,
    pub p2_left: bool,
    pub edges: &'static [(u8, bool)],
    pub bytes: [u8; 9],
}

/// Contact ID 0x70 denotes the probe's separate RESET line.
pub const RESET: u8 = 0x70;
pub const STEPS: [Step; 5] = [
    Step {
        a: true,
        s: false,
        shift: true,
        reset: false,
        p2_left: false,
        edges: &[(0x02, true), (0x6b, true)],
        bytes: [0xfb, 0x9f, 0xff, 0x9f, 0xff, 0x97, 0xff, 0x9f, 0],
    },
    Step {
        a: false,
        s: false,
        shift: true,
        reset: false,
        p2_left: false,
        edges: &[(0x02, false)],
        bytes: [0xff, 0x9f, 0xff, 0x9f, 0xff, 0x97, 0xff, 0x9f, 0],
    },
    Step {
        a: false,
        s: true,
        shift: true,
        reset: true,
        p2_left: true,
        edges: &[(0x12, true), (RESET, true)],
        bytes: [0xff, 0x9f, 0xfb, 0x9f, 0xff, 0x97, 0xff, 0x9e, 1],
    },
    Step {
        a: false,
        s: true,
        shift: false,
        reset: true,
        p2_left: true,
        edges: &[(0x6b, false)],
        bytes: [0xff, 0x9f, 0xfb, 0x9f, 0xff, 0x9f, 0xff, 0x9e, 1],
    },
    Step {
        a: false,
        s: false,
        shift: false,
        reset: false,
        p2_left: false,
        edges: &[(0x12, false), (RESET, false)],
        bytes: [0xff, 0x9f, 0xff, 0x9f, 0xff, 0x9f, 0xff, 0x9f, 1],
    },
];

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run one retained or replay field without delivering output.
///
/// # Panics
/// Panics if the fixture stops before the field completes.
pub fn frame(session: &mut dyn top_host_api::CoreSession, phase: top_host_api::ExecutionPhase) {
    use top_host_api::{FrameOutputs, RunControl, RunOutcome, VideoOut};
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    let control = RunControl {
        video: false,
        audio: false,
        audio_never_needed: false,
        phase,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
}

/// Capture the native machine and pending input queue used for rollback.
///
/// # Panics
/// Panics if the fixture cannot be saved.
pub fn snapshot(session: &mut dyn top_host_api::CoreSession) -> alloc::vec::Vec<u8> {
    use top_host_api::{StateContext, StateError, StateSink};
    #[derive(Default)]
    struct State(alloc::vec::Vec<u8>);
    impl StateSink for State {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }
    let mut state = State::default();
    session
        .save_state(StateContext::Netplay, &mut state)
        .unwrap();
    state.0
}
