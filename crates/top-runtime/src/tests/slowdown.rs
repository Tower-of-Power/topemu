// SPDX-License-Identifier: MPL-2.0
//! Gate the next field on a channel so commands and clicks reach a known cut.
use super::*;

const SLOW: Duration = Duration::from_millis(250);
const FIELDS: u64 = 48;

fn request() -> ProfileWatch {
    ProfileWatch {
        session: 8,
        current: ExecutionReport::EXACT,
        next: ExecutionProfile::Play,
        audio_device: None,
    }
}

fn run(watch: Option<ProfileWatch>, cost: Duration) -> Rig {
    let rig = Rig::new();
    if let Some(watch) = watch {
        rig.runtime.watch_profile(Some(watch)).unwrap();
    }
    rig.command(Command::Resume);
    for field in 0..FIELDS {
        rig.run(field, cost);
    }
    assert_eq!(rig.entered.recv().unwrap(), FIELDS);
    rig
}

fn stop(rig: &Rig) {
    rig.runtime.send(1, Command::Pause).unwrap();
    rig.script.send(SLOW).unwrap();
    rig.reply(1);
}

fn report(rig: &Rig) -> ExecutionReport {
    rig.runtime
        .inspect(|_, session| session.execution)
        .unwrap()
        .recv()
        .unwrap()
        .unwrap()
}

#[test]
fn desktop_observation_and_host_timings_leave_guest_digests_and_input_identical() {
    fn trace(watch: Option<ProfileWatch>, cost: Duration, offer: bool) -> Vec<u64> {
        let rig = run(watch, cost);
        assert_eq!(rig.runtime.status().profile_offer.is_some(), offer);
        stop(&rig);
        assert_eq!(report(&rig), ExecutionReport::EXACT);
        assert!(rig.pad_events.try_iter().next().is_none());
        let digests = rig.digests.lock().unwrap().clone();
        assert_eq!(digests.len(), usize::try_from(FIELDS + 1).unwrap());
        digests
    }
    let interactive = trace(Some(request()), SLOW, true);
    assert_eq!(
        trace(Some(request()), Duration::from_millis(1), false),
        interactive
    );
    // Headless and MCP hosts never opt in, even with a lighter choice.
    assert_eq!(trace(None, SLOW, false), interactive);
    let mut skipped = request();
    skipped.next = ExecutionProfile::Fast;
    assert_eq!(trace(Some(skipped), SLOW, false), interactive);
}

#[test]
fn hardcore_entering_before_a_queued_click_keeps_the_exact_seat_and_claim() {
    let rig = run(Some(request()), SLOW);
    let offer = rig.runtime.status().profile_offer.unwrap();
    rig.runtime
        .send(2, Command::SetIntegrityMode(true))
        .unwrap();
    let reply = rig.runtime.answer_profile(offer, true).unwrap();
    let defer = rig.runtime.answer_profile(offer, false).unwrap();
    rig.script.send(SLOW).unwrap();
    rig.reply(2);
    assert_eq!(reply.recv().unwrap(), Ok(None));
    assert_eq!(defer.recv().unwrap(), Ok(None));
    assert!(rig.runtime.status().integrity);
    assert!(rig.runtime.status().profile_offer.is_none());
    assert_eq!(rig.entered.recv().unwrap(), FIELDS + 1);
    stop(&rig);
    assert_eq!(report(&rig), ExecutionReport::EXACT);
    assert!(rig.runtime.status().integrity);
}

#[test]
fn proved_switch_happens_once_at_a_cut_then_fast_requires_a_cold_boot() {
    let rig = run(Some(request()), SLOW);
    let offer = rig.runtime.status().profile_offer.unwrap();
    assert!(offer.live);
    let apply = rig.runtime.answer_profile(offer, true).unwrap();
    let duplicate = rig.runtime.answer_profile(offer, true).unwrap();
    let mut play = request();
    play.current.selected = ExecutionProfile::Play;
    play.next = ExecutionProfile::Fast;
    rig.runtime.watch_profile(Some(play.clone())).unwrap();
    rig.script.send(SLOW).unwrap();
    assert_eq!(apply.recv().unwrap(), Ok(Some(play.current.clone())));
    assert_eq!(duplicate.recv().unwrap(), Ok(None));
    for field in FIELDS + 1..=FIELDS * 2 {
        rig.run(field, SLOW);
        assert!(rig.runtime.status().profile_offer.is_none() || field == FIELDS * 2);
    }
    assert_eq!(rig.entered.recv().unwrap(), FIELDS * 2 + 1);
    let fast = rig.runtime.status().profile_offer.unwrap();
    assert_eq!(fast.next, ExecutionProfile::Fast);
    assert_eq!(fast.differences, &["pattern-difference"]);
    assert!(!fast.live);
    let invalid = rig.runtime.answer_profile(fast, true).unwrap();
    let cold = rig.runtime.answer_profile(fast, false).unwrap();
    stop(&rig);
    assert_eq!(invalid.recv().unwrap(), Ok(None));
    let target = cold.recv().unwrap().unwrap().unwrap();
    assert_eq!(target.identity.tag(), "pattern-fast");
    assert_eq!(report(&rig), play.current);
    assert_eq!(rig.runtime.status().cut.edge, (FIELDS * 2 + 2) * FIELD);
}

#[test]
fn losing_focus_or_changing_cadence_revokes_even_a_click_already_in_flight() {
    for lose_focus in [true, false] {
        let rig = run(Some(request()), SLOW);
        let offer = rig.runtime.status().profile_offer.unwrap();
        if lose_focus {
            rig.runtime.watch_profile(None).unwrap();
            rig.runtime.watch_profile(Some(request())).unwrap();
        } else {
            rig.runtime
                .set_vsync(Some(Ratio {
                    numerator: 60,
                    denominator: NonZeroU64::MIN,
                }))
                .unwrap();
        }
        let answer = rig.runtime.answer_profile(offer, true).unwrap();
        stop(&rig);
        assert_eq!(answer.recv().unwrap(), Ok(None));
        assert_eq!(report(&rig), ExecutionReport::EXACT);
    }
}
