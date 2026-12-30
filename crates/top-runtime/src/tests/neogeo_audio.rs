// SPDX-License-Identifier: MPL-2.0
use super::VirtualClock;
use crate::{Command, Event, NeoGeoDesktop, Runtime, RuntimeOptions};
use std::sync::{Arc, mpsc};
use top_host_api::{AccessKind, AccessPhase, AccessSpace, Probe, Rule, RuleAction, RuleSelector};
use top_session::{NEO_M68K, NEO_M68K_SPACE};

#[path = "../../../top-session/tests/support/neogeo_audio.rs"]
mod fixture;

fn capture(selector: Option<RuleSelector>) -> Vec<[i16; 2]> {
    let (tx, rx) = mpsc::channel();
    let options = RuntimeOptions {
        pcm_tap: Some(Arc::new(move |rate, frames| {
            assert_eq!((rate.numerator, rate.denominator.get()), (48_000, 1));
            tx.send(frames.to_vec()).unwrap();
        })),
        ..RuntimeOptions::default()
    };
    let armed = selector.is_some();
    let (runtime, _frames) = Runtime::spawn_neogeo(VirtualClock::default(), options, move || {
        let mut session = fixture::boot();
        if let Some(selector) = selector {
            session
                .set_rule(Rule {
                    source: NEO_M68K,
                    selector,
                })
                .unwrap();
        }
        NeoGeoDesktop::new(session, None)
    })
    .unwrap();

    for field in 0..fixture::FIELDS {
        let mut hits = 0;
        // Like MCP's log-only watches, resume every mid-field stop.
        loop {
            runtime.send(field, Command::RunField).unwrap();
            let mut finished = true;
            loop {
                match runtime.events().recv().unwrap() {
                    Event::Stopped(reason) => {
                        assert!(armed && !reason.stops.is_empty());
                        assert!(reason.device_errors.is_empty());
                        finished = reason.field_finalized;
                        hits += usize::from(!finished);
                        assert!(hits < 100);
                    }
                    Event::Command { result, .. } => {
                        result.unwrap();
                        break;
                    }
                    _ => {}
                }
            }
            if finished {
                break;
            }
        }
        assert!(!armed || hits >= 10);
    }
    runtime.shutdown().unwrap();
    rx.try_iter().flatten().collect()
}

#[test]
fn neogeo_watch_pcm_matches_uninterrupted_fields() {
    fixture::assert_watch_parity(|watch| {
        capture(watch.then_some(RuleSelector::Access {
            space: AccessSpace::Architectural(NEO_M68K_SPACE),
            addresses: 0x10_0000..=0x10_0001,
            kind: AccessKind::Write,
            lanes: 3,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        }))
    });
}

#[test]
fn neogeo_breakpoint_pcm_matches_uninterrupted_fields() {
    // Stop just before the write, instead of after the bus access.
    fixture::assert_watch_parity(|armed| {
        capture(armed.then_some(RuleSelector::Instruction { pc: 0xc0_0108 }))
    });
}
