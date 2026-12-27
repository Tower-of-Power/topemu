// SPDX-License-Identifier: MPL-2.0
//! The port-attachment track of an input recording. A File checkpoint binds
//! the start to its machine and mounted media using the ordinary state reader.
use alloc::vec::Vec;
use top_core::{Composition, System};
use top_host_api::{ControlError, CoreSession, StateContext, StateError, StateSource, Time};

use crate::{NativeSession, SessionSystem, state::Buffer};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortChange {
    pub at: Time,
    pub port: u32,
    pub device: u32,
}

pub struct PortMovie {
    checkpoint: Vec<u8>,
    pub events: Vec<PortChange>,
}

impl PortMovie {
    pub(crate) const fn new(checkpoint: Vec<u8>) -> Self {
        Self {
            checkpoint,
            events: Vec::new(),
        }
    }

    /// Restore the starting cut, including attachments and pending inputs.
    /// # Errors
    /// The File reader refuses incompatible content, machine or schema.
    pub fn restore_start(&self, session: &mut impl CoreSession) -> Result<(), StateError> {
        if session.local_play_only() {
            return Err(StateError::Refused);
        }
        session.load_state(StateContext::File, StateSource::Bytes(&self.checkpoint))
    }
}

impl<C: Composition> NativeSession<C>
where
    System<C>: SessionSystem,
{
    /// Start recording accepted port changes from this cut.
    /// # Errors
    /// The session must support a File checkpoint at the starting cut.
    pub fn begin_port_movie(&mut self) -> Result<(), StateError>
    where
        Self: CoreSession,
    {
        if self.local_play_only() {
            return Err(StateError::Refused);
        }
        let mut checkpoint = Buffer(Vec::new());
        self.save_state(StateContext::File, &mut checkpoint)?;
        self.port_movie = Some(PortMovie {
            checkpoint: checkpoint.0,
            events: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_port_movie(&mut self) -> Option<PortMovie> {
        self.port_movie.take()
    }

    pub(crate) fn record_port_change(&mut self, port: u32, device: u32) {
        let change = PortChange {
            at: self.cut(),
            port,
            device,
        };
        if let Some(movie) = &mut self.port_movie {
            movie.events.push(change);
        }
        System::<C>::record_port_change(&mut self.staging, change);
    }

    /// After restoring the start, advance to each cut and replay the entries
    /// in order alongside the recording's other host inputs.
    /// # Errors
    /// Refuses a different cut, an unsupported port/device, or a full queue.
    pub fn replay_port_change(&mut self, change: PortChange) -> Result<(), ControlError>
    where
        Self: CoreSession,
    {
        if self.local_play_only() {
            return Err(ControlError::Refused);
        }
        if self.cut() != change.at {
            return Err(ControlError::Invalid);
        }
        self.ports().set_device(change.port, change.device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, MdSettings, SmsBoard, SmsSettings};
    use alloc::boxed::Box;
    use core::num::NonZeroU64;
    use top_core::{Inspect, Play, RunOutcome, Silent, TableKind};
    use top_host_api::{EventError, HostEvent, HostEventKind, PortSet};

    fn select(session: &mut impl CoreSession, key: &str, value: &str) -> Result<(), EventError> {
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        })
    }

    #[test]
    fn port_movie_replays_same_cut_order_in_play_and_exact() {
        let boot = || {
            MdSettings::default()
                .load(&[0; 512], Format::Raw, Box::default(), &[], NonZeroU64::MIN)
                .unwrap()
        };
        let mut play = boot();
        let mut exact = boot();
        play.begin_port_movie().unwrap();
        let swap = Time::md(101);
        assert_eq!(
            play.system
                .run_until(&mut Play, swap, &mut play.system.slot()),
            RunOutcome::Reached(swap)
        );
        for value in ["6", "team-player", "ps2-low", "none", "sega-mouse"] {
            select(&mut play, "md_pad_1", value).unwrap();
        }
        assert_eq!(
            select(&mut play, "md_pad_1", "menacer"),
            Err(EventError::Unsupported)
        );
        select(&mut play, "md_pad_2", "ea-tap").unwrap();
        select(&mut play, "md_pad_2", "ten-key").unwrap();
        let movie = play.finish_port_movie().unwrap();
        assert_eq!(movie.events.len(), 7);
        assert!(movie.events.iter().all(|change| change.at == swap));
        movie.restore_start(&mut exact).unwrap();
        assert_eq!(
            exact.replay_port_change(movie.events[0]),
            Err(ControlError::Invalid)
        );
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        assert_eq!(
            exact
                .system
                .run_until(&mut inspect, swap, &mut exact.system.slot()),
            RunOutcome::Reached(swap)
        );
        for change in movie.events {
            exact.replay_port_change(change).unwrap();
        }
        assert_eq!(play.device(0), Some(crate::MD_SEGA_MOUSE));
        for target in [102, 3001].map(Time::md) {
            assert_eq!(
                play.system
                    .run_until(&mut Play, target, &mut play.system.slot()),
                RunOutcome::Reached(target)
            );
            assert_eq!(
                exact
                    .system
                    .run_until(&mut inspect, target, &mut exact.system.slot()),
                RunOutcome::Reached(target)
            );
            assert_eq!(play.state_hash().unwrap(), exact.state_hash().unwrap());
        }
    }

    #[test]
    fn port_movie_reselect_after_restore_reattaches_at_current_cut() {
        let mut session = MdSettings::default()
            .load(&[0; 512], Format::Raw, Box::default(), &[], NonZeroU64::MIN)
            .unwrap();
        session.begin_port_movie().unwrap();
        select(&mut session, "md_pad_1", "sega-mouse").unwrap();
        let recording = session.finish_port_movie().unwrap();
        recording.restore_start(&mut session).unwrap();
        assert_ne!(session.device(0), Some(crate::MD_SEGA_MOUSE));

        session.begin_port_movie().unwrap();
        select(&mut session, "md_pad_1", "sega-mouse").unwrap();
        assert_eq!(session.device(0), Some(crate::MD_SEGA_MOUSE));
        assert_eq!(
            session.finish_port_movie().unwrap().events,
            recording.events
        );
    }

    #[test]
    fn sms_port_movie_restores_the_pending_attachment_and_replays() {
        let mut sms = SmsSettings::new(SmsBoard::Sms2ExportNtsc)
            .with_device(1, "paddle")
            .load([0x76].into(), None, None, NonZeroU64::MIN)
            .unwrap();
        sms.begin_port_movie().unwrap();
        select(&mut sms, "sms_port_2", "sports-pad").unwrap();
        let expected = sms.state_hash().unwrap();
        let movie = sms.finish_port_movie().unwrap();
        assert_eq!(movie.events.len(), 1);
        movie.restore_start(&mut sms).unwrap();
        assert_eq!(sms.device(1), Some(crate::SMS_PADDLE));
        assert_eq!(sms.options().value("sms_port_2"), Some("paddle"));
        sms.replay_port_change(movie.events[0]).unwrap();
        assert_eq!(sms.device(1), Some(crate::SMS_SPORTS_PAD));
        assert_eq!(sms.state_hash().unwrap(), expected);
    }
}
