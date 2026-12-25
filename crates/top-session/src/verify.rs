// SPDX-License-Identifier: MPL-2.0
//! Input under [`IntegrityClaim::Verify`] (ADR-0005 §10.2 and §10.5, ADR-0042
//! §2.11 V6).
//!
//! A session under this claim takes its input from the movie and from nowhere
//! else. The right to feed it is a value, [`VerifyHold`]: only
//! [`VerifyGate::enter_verify`] makes one, and [`VerifyGate::leave_verify`]
//! takes it back. The public ways in (`CoreSession::push_event` and `reset`,
//! `PortSet::set_device` and the pad calls of a session) have no hold to show
//! and refuse with [`EventError::Refused`].
//!
//! A session that enters the claim by its `enter_integrity_claim` is under the
//! same gate, and nobody holds the right to feed it.
use top_host_api::{ControlError, DebugError, EventError, HostEvent, HostEventKind};

use crate::IntegrityClaim;

/// The right to feed a session under [`IntegrityClaim::Verify`].
///
/// It cannot be copied or made outside this crate, and a session gives one for
/// each claim. The feed also looks at the claim of the session, so a hold that
/// outlives its claim feeds that session no more. It does not name its session:
/// a host with several under Verify keeps each hold beside its own.
#[derive(Debug)]
#[must_use = "without the hold nobody can feed the session or end the claim"]
pub struct VerifyHold(());

impl VerifyHold {
    /// For a session that has just entered the claim.
    pub(crate) const fn mint() -> Self {
        Self(())
    }
}

/// A session whose gate can hold [`IntegrityClaim::Verify`] for a movie.
pub trait VerifyGate {
    /// Enter the claim at an untouched cold boot.
    ///
    /// # Errors
    /// [`DebugError::Refused`] under a claim already, and what the session's
    /// `enter_integrity_claim` refuses.
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError>;

    /// Hand the machine one input record of the movie. This also takes
    /// [`HostEventKind::PortDevice`], which `push_event` leaves to the host.
    ///
    /// # Errors
    /// [`EventError::Refused`] once the claim is over, and what the session
    /// refuses under every claim.
    fn feed_verified(&mut self, hold: &VerifyHold, event: HostEvent) -> Result<(), EventError>;

    /// End the claim.
    fn leave_verify(&mut self, hold: VerifyHold);

    /// Whether the session is under the claim now.
    fn holds_verify(&self) -> bool;
}

/// Refuse a live change of the machine's input under Verify.
pub(crate) fn check_live(claim: Option<IntegrityClaim>) -> Result<(), EventError> {
    if claim == Some(IntegrityClaim::Verify) {
        Err(EventError::Refused)
    } else {
        Ok(())
    }
}

/// [`check_live`] for the device in a port.
pub(crate) fn check_live_port(claim: Option<IntegrityClaim>) -> Result<(), ControlError> {
    check_live(claim).map_err(|_| ControlError::Refused)
}

/// [`check_live`] for an event. An option goes on to the session, which admits
/// final presentation only, except those in `ports`, which plug a device in.
pub(crate) fn check_live_event(
    claim: Option<IntegrityClaim>,
    kind: &HostEventKind,
    ports: &[&str],
) -> Result<(), EventError> {
    match kind {
        HostEventKind::Option { key, .. } if !ports.contains(&key.as_str()) => Ok(()),
        _ => check_live(claim),
    }
}

/// One claim gives one hold.
pub(crate) const fn check_vacant(claim: Option<IntegrityClaim>) -> Result<(), DebugError> {
    if claim.is_some() {
        Err(DebugError::Refused)
    } else {
        Ok(())
    }
}

/// The other side: a feed needs the claim that its hold was made for.
pub(crate) fn check_fed(claim: Option<IntegrityClaim>) -> Result<(), EventError> {
    if claim == Some(IntegrityClaim::Verify) {
        Ok(())
    } else {
        Err(EventError::Refused)
    }
}

/// How a feed reports a refused [`HostEventKind::PortDevice`].
pub(crate) fn port_error(error: ControlError) -> EventError {
    match error {
        ControlError::Refused => EventError::Refused,
        ControlError::Invalid | ControlError::Unsupported => EventError::Unsupported,
    }
}

/// What every session with this gate has to show.
#[cfg(test)]
pub(crate) mod proof {
    use alloc::vec::Vec;

    use top_host_api::{CoreSession, ResetKind, StateContext, StateError, StateSource};

    use super::*;
    use crate::state::Buffer;

    const fn event(kind: HostEventKind) -> HostEvent {
        HostEvent { at: None, kind }
    }

    fn save(session: &mut impl CoreSession) -> Vec<u8> {
        let mut bytes = Buffer(Vec::new());
        session.save_state(StateContext::File, &mut bytes).unwrap();
        bytes.0
    }

    /// `session` has just entered Verify and `input` is live input for it.
    /// `plugs`: its ports take another device while it runs.
    pub(crate) fn only_the_movie_reaches(
        session: &mut (impl VerifyGate + CoreSession),
        hold: VerifyHold,
        input: &HostEventKind,
        plugs: bool,
    ) {
        assert_eq!(session.enter_verify().unwrap_err(), DebugError::Refused);
        let before = save(session);
        assert_eq!(
            session.push_event(event(input.clone())),
            Err(EventError::Refused)
        );
        for kind in [ResetKind::Soft, ResetKind::PowerOn] {
            assert_eq!(
                session.push_event(event(HostEventKind::Reset(kind))),
                Err(EventError::Refused)
            );
            assert!(session.reset(kind).is_err());
        }
        let ports = session.ports();
        let present = ports.device(1);
        let other = ports.devices(1).iter().map(|device| device.id);
        let other: Vec<u32> = other.filter(|&id| Some(id) != present).collect();
        assert!(!plugs || !other.is_empty());
        for &device in &other {
            assert!(session.ports().set_device(1, device).is_err());
        }
        assert_eq!(
            session.load_state(StateContext::File, StateSource::Bytes(&before)),
            Err(StateError::Refused)
        );
        assert_eq!(save(session), before);

        session.feed_verified(&hold, event(input.clone())).unwrap();
        if plugs {
            let plug = HostEventKind::PortDevice {
                port: 1,
                device: other[0],
            };
            session.feed_verified(&hold, event(plug)).unwrap();
        }
        assert_ne!(save(session), before);

        session.leave_verify(hold);
        assert_eq!(session.push_event(event(input.clone())), Ok(()));
        assert!(session.enter_verify().is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_alone_refuses_live_input_and_admits_the_feed() {
        let option = |key: &str| HostEventKind::Option {
            key: key.into(),
            value: "x".into(),
        };
        let pad = HostEventKind::Pad {
            port: 0,
            buttons: 1,
        };
        let verify = Some(IntegrityClaim::Verify);
        assert_eq!(
            check_live_event(verify, &pad, &["port"]),
            Err(EventError::Refused)
        );
        assert_eq!(
            check_live_event(verify, &option("port"), &["port"]),
            Err(EventError::Refused)
        );
        assert_eq!(check_live_event(verify, &option("tint"), &["port"]), Ok(()));
        assert_eq!(check_live_port(verify), Err(ControlError::Refused));
        assert_eq!(check_fed(verify), Ok(()));
        for claim in [
            None,
            Some(IntegrityClaim::Hardcore),
            Some(IntegrityClaim::Ranked),
        ] {
            assert_eq!(check_live_event(claim, &pad, &["port"]), Ok(()));
            assert_eq!(check_live_port(claim), Ok(()));
            assert_eq!(check_fed(claim), Err(EventError::Refused));
        }
    }
}
