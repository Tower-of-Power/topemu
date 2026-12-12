// SPDX-License-Identifier: MPL-2.0
//! Identity-bound front-panel input recordings. The caller advances emulation
//! to each exclusive cut before replaying its events, in recorded order.
use alloc::vec::Vec;
use top_host_api::{EventError, MediaControl, Time};

use crate::NativeSession;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdSwap {
    Tray(bool),
    /// `image_count` means no disc, matching `MediaControl`.
    Disc(u32),
    Port {
        port: u32,
        device: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdSwapEvent {
    pub at: Time,
    pub swap: CdSwap,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CdSwapMovie {
    pub machine_identity: [u8; 16],
    pub start: Time,
    /// The no-disc sentinel is the bound set's image count.
    pub inserted: u32,
    pub tray_open: bool,
    pub events: Vec<CdSwapEvent>,
}

/// Why a recorded swap cannot be applied to this session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdSwapReplayError {
    MachineIdentityMismatch,
    InitialMediaMismatch,
    InvalidEvent,
    CutMismatch,
    Event(EventError),
}

impl core::fmt::Display for CdSwapReplayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::MachineIdentityMismatch => "Swap movie belongs to another machine/disc set.",
            Self::InitialMediaMismatch => "Swap movie starting disc or tray state does not match.",
            Self::InvalidEvent => "Swap movie event index is invalid.",
            Self::CutMismatch => "Swap movie event is at a different cut.",
            Self::Event(_) => "Swap movie event was refused.",
        })
    }
}

impl NativeSession<top_core::MdCd> {
    /// Record admitted tray/select inputs with the actual exclusive cut.
    /// A whole-state hash requires allocating full-machine hash scratch/cache;
    /// the caller must restore the initial state before replay (see below).
    pub fn begin_swap_movie(&mut self) {
        self.staging.swap_movie = Some(CdSwapMovie {
            machine_identity: self.system.configuration_fingerprint(),
            start: self.system.cut(),
            inserted: self.image_index(),
            tray_open: self.ejected(),
            events: Vec::new(),
        });
    }

    #[must_use]
    pub fn finish_swap_movie(&mut self) -> Option<CdSwapMovie> {
        self.staging.swap_movie.take()
    }

    /// Replay one event at its recorded cut, after restoring the movie's
    /// initial state and advancing with the same other input stream.
    /// # Errors
    /// Refuses another machine identity, starting disc/tray, index or cut.
    pub fn replay_swap_event(
        &mut self,
        movie: &CdSwapMovie,
        index: usize,
    ) -> Result<(), CdSwapReplayError> {
        if movie.machine_identity != self.system.configuration_fingerprint() {
            return Err(CdSwapReplayError::MachineIdentityMismatch);
        }
        if index == 0 && (self.image_index() != movie.inserted || self.ejected() != movie.tray_open)
        {
            return Err(CdSwapReplayError::InitialMediaMismatch);
        }
        let event = movie
            .events
            .get(index)
            .ok_or(CdSwapReplayError::InvalidEvent)?;
        if self.system.cut() != event.at {
            return Err(CdSwapReplayError::CutMismatch);
        }
        self.apply_media_event(event.swap)
            .map_err(CdSwapReplayError::Event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{boxed::Box, string::ToString, vec};
    use core::num::NonZeroU64;
    use top_core::{
        CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, CdTrack, Mode2Config, System,
        WordRamProfile,
    };
    use top_host_api::{CoreSession, HostEvent, HostEventKind, MediaControl};

    fn session(change: u8) -> NativeSession<top_core::MdCd> {
        let discs = [1, 2 + change]
            .into_iter()
            .map(|n| {
                CdToc::new(
                    vec![CdTrack {
                        start: 0,
                        index_one: 150,
                        data: true,
                    }]
                    .into_boxed_slice(),
                    153,
                )
                .unwrap()
                .with_fingerprint([n; 32])
            })
            .collect();
        let bios = CdBios::new(
            vec![0; top_core::CD_BIOS_LEN].into_boxed_slice(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        NativeSession::new_cd(
            System::power_on_mode2_with_discs(
                Mode2Config {
                    board: top_core::Board::EARLY_NTSC,
                    options: top_core::MdOptions::default(),
                    bios,
                    phase: 0,
                    drive_phase: 0,
                    strict: false,
                    word: WordRamProfile::default(),
                },
                Box::default(),
                NonZeroU64::MIN,
                discs,
                Some(0),
            )
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn replay_refuses_another_starting_disc_or_tray() {
        let mut source = session(0);
        source.begin_swap_movie();
        source.set_ejected(true).unwrap();
        let movie = source.finish_swap_movie().unwrap();
        let mut replay = session(0);
        replay.set_ejected(true).unwrap();
        assert_eq!(
            replay.replay_swap_event(&movie, 0),
            Err(CdSwapReplayError::InitialMediaMismatch)
        );
        replay.set_image_index(1).unwrap();
        replay.set_ejected(false).unwrap();
        assert_eq!(
            replay.replay_swap_event(&movie, 0),
            Err(CdSwapReplayError::InitialMediaMismatch)
        );
        assert!(
            CdSwapReplayError::InitialMediaMismatch
                .to_string()
                .contains("starting disc or tray")
        );
    }

    #[test]
    fn state_load_and_reset_clear_recording() {
        use top_host_api::{ResetKind, StateContext, StateSource};
        struct Sink(Vec<u8>);
        impl top_host_api::StateSink for Sink {
            fn write(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
                self.0.extend_from_slice(bytes);
                Ok(())
            }
        }
        let mut s = session(0);
        let mut saved = Sink(Vec::new());
        s.save_state(StateContext::SameBinary, &mut saved).unwrap();
        s.begin_swap_movie();
        s.set_ejected(true).unwrap();
        s.load_state(StateContext::SameBinary, StateSource::Bytes(&saved.0))
            .unwrap();
        assert!(s.finish_swap_movie().is_none());
        s.begin_swap_movie();
        s.reset(ResetKind::Soft).unwrap();
        assert!(s.finish_swap_movie().is_none());
        // Direct host reset events have the same discontinuity policy.
        s.begin_swap_movie();
        s.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        })
        .unwrap();
        assert!(s.finish_swap_movie().is_none());
    }

    #[test]
    fn temporarily_empty_tray_is_still_a_disc_set_session() {
        let mut prepared = session(0);
        prepared.set_ejected(true).unwrap();
        prepared.set_image_index(2).unwrap();
        assert!(matches!(
            NativeSession::new_no_disc(prepared.system),
            Err(top_core::CdLoadError::InvalidProfile)
        ));
    }

    #[test]
    fn admitted_swaps_record_in_order_replay_and_refuse_foreign_identity() {
        let mut source = session(0);
        source.begin_swap_movie();
        assert!(source.set_image_index(1).is_err()); // Refusals never enter a movie.
        source.set_ejected(true).unwrap();
        source.ports().set_device(0, 513).unwrap();
        source.set_image_index(1).unwrap();
        source.set_ejected(false).unwrap();
        let cut = Time::md(73);
        assert_eq!(
            source
                .system
                .run_until(&mut top_core::Play, cut, &mut source.system.slot()),
            top_core::RunOutcome::Reached(cut)
        );
        source.set_ejected(true).unwrap();
        source.set_image_index(2).unwrap(); // no-disc sentinel
        let movie = source.finish_swap_movie().unwrap();
        assert_eq!(movie.events.len(), 6);
        let mut replay = session(0);
        for (i, event) in movie.events.iter().enumerate() {
            assert_eq!(
                replay
                    .system
                    .run_until(&mut top_core::Play, event.at, &mut replay.system.slot()),
                top_core::RunOutcome::Reached(event.at)
            );
            replay.replay_swap_event(&movie, i).unwrap();
        }
        assert_eq!(
            (replay.ejected(), replay.image_index()),
            (source.ejected(), source.image_index())
        );
        let mut a = source.system.slot();
        let mut b = replay.system.slot();
        source.system.save(&mut a).unwrap();
        replay.system.save(&mut b).unwrap();
        let (mut scratch, mut cache) = source.system.hash_tools();
        let (mut other, mut cached) = replay.system.hash_tools();
        assert_eq!(
            source.system.state_hash(&mut scratch, &mut cache).unwrap(),
            replay.system.state_hash(&mut other, &mut cached).unwrap()
        );
        assert!(session(1).replay_swap_event(&movie, 0).is_err());
        assert!(replay.replay_swap_event(&movie, 6).is_err());
        assert!(
            replay
                .push_event(HostEvent {
                    at: Some(Time::md(1)),
                    kind: HostEventKind::DiscEjected(false)
                })
                .is_err()
        );
    }
}
