// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;
use top_core::{
    Play, RunOutcome, System, Time,
    sms::{GgLinkOptions, GgPair, GgPairBoard, GgPairExt, GgPairStateExt, GgSeat, SmsInput},
};
use top_host_api::{SessionCaps, StateContext};

fn boot(instance: u64) -> System<GgPair> {
    // Both seats mount the same program and keep their own pad and UART state.
    let seat = || GgPairBoard {
        payload: Box::new([0x3e, 0x38, 0xd3, 5, 0x3e, 0x53, 0xd3, 3, 0x76]),
        wiring: None,
        save: None,
        bios: None,
        enhanced_psg: false,
    };
    System::gg_pair_boot(
        [seat(), seat()],
        GgLinkOptions::DEFAULT,
        NonZeroU64::new(instance).unwrap(),
    )
    .unwrap()
}

// The pair-session adapter follows in cut 3b. Exercise the core's host
// recovery contract here with the same Netplay dispatch as a native session.
fn recover(context: StateContext, source: &System<GgPair>, target: &mut System<GgPair>) {
    let StateContext::Netplay = context else {
        panic!("expected Netplay recovery")
    };
    let mut image = vec![0; source.gg_pair_positional_len()];
    source
        .gg_pair_encode(&mut image, &mut source.state_scratch())
        .unwrap();
    target
        .gg_pair_decode(&image, &mut target.state_scratch())
        .unwrap();
}

#[test]
fn netplay_recovers_two_equal_media_slots_as_one_pair() {
    let mut source = boot(1);
    let mut receiver = boot(2);
    let identity = source.gg_pair_session_identity();
    assert_eq!(
        identity.manifest.seats[0].payload,
        identity.manifest.seats[1].payload
    );
    assert_ne!(
        source.gg_pair_content_hash(),
        identity.manifest.seats[0].payload.sha256
    );
    identity.check(receiver.gg_pair_session_identity()).unwrap();
    let caps = SessionCaps {
        preserves_state_on_load_failure: System::<GgPair>::PRESERVES_STATE_ON_LOAD_FAILURE,
        ..SessionCaps::default()
    };
    assert!(caps.preserves_state_on_load_failure);

    let mut slot = source.slot();
    source
        .gg_submit_input(GgSeat::B, Time::md(1000), SmsInput::Start(true))
        .unwrap();
    assert!(matches!(
        source.run_until(&mut Play, Time::md(541), &mut slot),
        RunOutcome::Reached(_)
    ));
    recover(StateContext::Netplay, &source, &mut receiver);
    assert_eq!(source.cut(), receiver.cut());
    assert_eq!(receiver.sms_input_slots_remaining(GgSeat::A), 64);
    assert_eq!(receiver.sms_input_slots_remaining(GgSeat::B), 63);

    let mut from_file = boot(3);
    let mut tools = source.gg_pair_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = source.gg_pair_save_file(&mut file, &mut tools).unwrap();
    from_file
        .gg_pair_load_file(&file[..len], &mut tools)
        .unwrap();

    let end = Time::md(120_000);
    let hash = |machine: &mut System<GgPair>| {
        let mut slot = machine.slot();
        assert!(matches!(
            machine.run_until(&mut Play, end, &mut slot),
            RunOutcome::Reached(_)
        ));
        let (mut scratch, mut cache) = machine.hash_tools();
        machine.state_hash(&mut scratch, &mut cache).unwrap()
    };
    let expected = hash(&mut source);
    assert_eq!(expected, hash(&mut receiver));
    assert_eq!(expected, hash(&mut from_file));
}
