// SPDX-License-Identifier: MPL-2.0
//! Jaguar input recording: a File checkpoint of the start and the accepted
//! inputs in order, device changes included.

use alloc::vec::Vec;
use top_host_api::{CoreSession, HostEvent, StateContext, StateError, StateSource, Time};

use super::JagSession;
use crate::{MovieEvent, state::Buffer};

/// A recording. To replay it, restore the start, then run to each entry's
/// cut and push its event.
pub struct JagMovie {
    checkpoint: Vec<u8>,
    pub events: Vec<MovieEvent>,
}

impl JagMovie {
    pub(super) fn record(&mut self, cut: Time, event: HostEvent) {
        self.events.push(MovieEvent { cut, event });
    }

    /// Restore the starting cut, attached devices and pending inputs.
    ///
    /// # Errors
    /// The File reader refuses incompatible content, machine or schema.
    pub fn restore_start(&self, session: &mut JagSession) -> Result<(), StateError> {
        session.load_state(StateContext::File, StateSource::Bytes(&self.checkpoint))
    }
}

impl JagSession {
    /// Start recording accepted inputs from this cut. Loading a state ends
    /// the recording.
    ///
    /// # Errors
    /// The session must support a File checkpoint at the starting cut.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        let mut checkpoint = Buffer(Vec::new());
        self.save_state(StateContext::File, &mut checkpoint)?;
        self.movie = Some(JagMovie {
            checkpoint: checkpoint.0,
            events: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_movie(&mut self) -> Option<JagMovie> {
        self.movie.take()
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use core::num::NonZeroU64;
    use top_core::jag::{Controller, Firmware};
    use top_host_api::{
        AudioSink, ExecutionPhase, HostEventKind, PcmBatch, PortSet, RunControl, RunOutcome,
    };

    use super::*;

    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    fn session() -> JagSession {
        // Stack pointer, reset vector and a BRA.S to itself.
        let mut console = [0; 0x102];
        console[..8].copy_from_slice(&[0x00, 0x20, 0x00, 0x00, 0x00, 0xe0, 0x01, 0x00]);
        console[0x100..].copy_from_slice(&[0x60, 0xfe]);
        let labels: [String; 8] = Default::default();
        JagSession::boot(
            Firmware::synthetic(&console),
            None,
            0,
            NonZeroU64::MIN,
            "test",
            &labels,
        )
        .unwrap()
    }

    fn frame(session: &mut JagSession) {
        let control = RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        };
        assert_eq!(
            session.advance(control, &mut Discard),
            RunOutcome::FrameDone
        );
    }

    fn state(session: &mut JagSession) -> Vec<u8> {
        let mut out = Buffer(Vec::new());
        session
            .save_state(StateContext::SameBinary, &mut out)
            .unwrap();
        out.0
    }

    fn push(session: &mut JagSession, kind: HostEventKind) {
        session.push_event(HostEvent { at: None, kind }).unwrap();
    }

    #[test]
    fn a_movie_with_live_device_changes_replays_identically() {
        let mut live = session();
        frame(&mut live);
        live.begin_movie().unwrap();
        live.set_device(0, u32::from(Controller::TeamTap as u8))
            .unwrap();
        push(
            &mut live,
            HostEventKind::TapPad {
                ea: false,
                port: 0,
                socket: 2,
                buttons: 0x200,
            },
        );
        push(
            &mut live,
            HostEventKind::JagTapSocket {
                port: 0,
                socket: 3,
                connected: false,
            },
        );
        frame(&mut live);
        push(
            &mut live,
            HostEventKind::JagAttach {
                port: 1,
                device: Controller::MouseSt as u8,
            },
        );
        push(
            &mut live,
            HostEventKind::Mouse {
                port: 1,
                dx: 500,
                dy: -3,
                buttons: 1,
            },
        );
        frame(&mut live);
        let movie = live.finish_movie().unwrap();
        assert_eq!(movie.events.len(), 5);

        let mut replay = session();
        movie.restore_start(&mut replay).unwrap();
        for entry in &movie.events {
            while replay.cut() != entry.cut {
                frame(&mut replay);
            }
            replay.push_event(entry.event.clone()).unwrap();
        }
        while replay.cut() != live.cut() {
            frame(&mut replay);
        }
        assert_eq!(replay.device(1), live.device(1));
        assert_eq!(state(&mut replay), state(&mut live));
    }
}
