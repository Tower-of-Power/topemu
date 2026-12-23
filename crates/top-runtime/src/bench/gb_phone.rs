// SPDX-License-Identifier: MPL-2.0
//! Two Mobile Adapters GB on one telephone line, as a bench cable (U-3870).
//!
//! Each seat is a console with its adapter, so it is a Game Boy pair with an
//! adapter in its serial topology. The line stands for the two phones and the
//! network between them. The rules of a call are in the `call` module of
//! `top-mobile-adapter`.
use sha2::{Digest, Sha256};
use top_host_api::{EventError, HostEvent, Ratio, StateContext, StateError, Time, VideoOut};
use top_session::gb_pair::{Exchange, GbPairSession, LINE_LATENCY_TICKS, PAIR_DELIVERY_TICKS};
use top_time::DomainId;
use top_workbench::{
    Cable, CableEnd, ConnectorName, Fitting, Levels, LinkEnd, Seat, SeatClock, SeatFault,
    SeatIdentity, SeatImage, SeatIndex, SeatSink, TurnBound, TurnOutcome,
};

use std::{collections::VecDeque, num::NonZeroU64};

/// The connector of the adapter for its phone.
pub const PHONE_JACK: ConnectorName = ConnectorName(*b"phone\0\0\0");

const LATENCY: NonZeroU64 = NonZeroU64::new(LINE_LATENCY_TICKS).unwrap();
const SLICE: NonZeroU64 = NonZeroU64::new(PAIR_DELIVERY_TICKS).unwrap();

/// The telephone line. Its two ends are the two phones.
#[derive(Default)]
struct PhoneLine(Exchange);

/// A telephone line between two seats that [`GbPhoneSeat::new`] made.
#[must_use]
pub fn gb_phone_line(seats: [SeatIndex; 2]) -> Fitting {
    let connector = PHONE_JACK;
    Fitting {
        cable: Box::<PhoneLine>::default(),
        ends: seats.map(|seat| CableEnd::Seat { seat, connector }).into(),
    }
}

impl Cable for PhoneLine {
    fn kind(&self) -> [u8; 8] {
        *b"gb-phone"
    }

    fn revision(&self) -> u32 {
        1
    }

    fn latency(&self) -> NonZeroU64 {
        LATENCY
    }

    fn slice(&self) -> NonZeroU64 {
        SLICE
    }

    fn accepts(&self, clocks: &[SeatClock]) -> bool {
        clocks.len() == 2 && clocks.iter().all(|clock| clock.domain() == DomainId::Gb)
    }

    fn deadline(&self) -> Option<u64> {
        self.0.deadline()
    }

    fn settle(&mut self, at: u64, driven: &[(u8, u64)], out: &mut Levels) {
        self.0.settle(at, driven, out);
    }

    fn save(&self) -> Vec<u8> {
        self.0.save()
    }

    fn restore(&mut self, state: &[u8]) -> Result<(), StateError> {
        self.0 = Exchange::load(state).ok_or(StateError::Invalid)?;
        Ok(())
    }
}

#[derive(Default)]
struct Jack {
    arrivals: VecDeque<(Time, u64)>,
    drives: Vec<(Time, u64)>,
}

impl LinkEnd for Jack {
    fn deliver(&mut self, at: Time, value: u64) {
        self.arrivals.push_back((at, value));
    }

    fn take_drives(&mut self, out: &mut Vec<(Time, u64)>) {
        out.append(&mut self.drives);
    }
}

/// A Game Boy pair whose Mobile Adapter GB has a telephone line.
///
/// It has no manifest, so a bench movie cannot record it yet.
pub struct GbPhoneSeat {
    session: GbPairSession,
    jack: Jack,
}

impl GbPhoneSeat {
    /// # Errors
    /// Refuses a pair without an adapter whose phone has service.
    pub fn new(mut session: GbPairSession) -> Result<Self, EventError> {
        session.connect_line()?;
        Ok(Self {
            session,
            jack: Jack::default(),
        })
    }

    #[must_use]
    pub const fn session(&self) -> &GbPairSession {
        &self.session
    }

    /// Hand the machine what arrives at its present cut.
    fn answer(&mut self) -> Result<(), SeatFault> {
        let cut = self.session.cut();
        while let Some(&(at, word)) = self.jack.arrivals.front()
            && at.edge <= cut.edge
        {
            self.jack.arrivals.pop_front();
            if at != cut || self.session.receive_word(word).is_err() {
                return Err(SeatFault::Contract);
            }
        }
        Ok(())
    }

    fn run_to(&mut self, target: Time, out: &mut dyn SeatSink) -> Result<(), SeatFault> {
        let mut words = Vec::new();
        while self.session.cut().edge < target.edge {
            self.answer()?;
            let before = self.session.cut();
            let arrival = self
                .jack
                .arrivals
                .front()
                .map_or(target.edge, |next| next.0.edge);
            let next = Time {
                edge: arrival.min(target.edge),
                ..target
            };
            let sinks = out.outputs();
            let delivered = self
                .session
                .advance_on_line(next, sinks.audio, sinks.effects)
                .map_err(|error| SeatFault::Reported(format!("{error:?}")))?;
            if self.session.cut() == before {
                return Err(SeatFault::NoProgress);
            }
            self.session.take_words(&mut words);
            let sent = words
                .drain(..)
                .map(|(edge, word)| (Time { edge, ..target }, word));
            self.jack.drives.extend(sent);
            if delivered {
                out.video(VideoOut::Software(self.session.picture()));
            }
        }
        Ok(())
    }
}

impl Seat for GbPhoneSeat {
    fn rate(&self) -> Ratio {
        Ratio {
            numerator: self.session.ticks_per_second().get(),
            denominator: NonZeroU64::MIN,
        }
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn identity(&self) -> SeatIdentity {
        let identity = self.session.session_identity();
        let mut media = Sha256::new();
        for (_, digest) in &identity.seats {
            media.update(digest);
        }
        // The fingerprint covers the media, the options and the law together.
        SeatIdentity {
            system: "gb-phone".to_owned(),
            media: media.finalize().into(),
            options: Sha256::digest(identity.fingerprint).into(),
            law: identity.fingerprint,
        }
    }

    /// The bench hands over one event at a time, so a refusal leaves none.
    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        use top_host_api::CoreSession as _;
        for event in events {
            self.session.push_event(event.clone())?;
        }
        Ok(())
    }

    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        let TurnBound::Until(target) = bound else {
            return TurnOutcome::Failed(SeatFault::Contract);
        };
        if target.domain != self.session.cut().domain {
            return TurnOutcome::Failed(SeatFault::BadCut);
        }
        match self.run_to(target, out) {
            Ok(()) => TurnOutcome::Reached,
            Err(fault) => TurnOutcome::Failed(fault),
        }
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        self.session.save_with_line().map(SeatImage)
    }

    /// The save memory stays attached, because the speculative schedule comes
    /// here in the middle of a run.
    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        self.jack = Jack::default();
        self.session
            .load_with_line(StateContext::SameInstance, &image.0)
    }

    fn link_end(&mut self, connector: ConnectorName) -> Option<&mut dyn LinkEnd> {
        (connector == PHONE_JACK).then_some(&mut self.jack as &mut dyn LinkEnd)
    }
}
