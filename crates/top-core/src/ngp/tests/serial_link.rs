// SPDX-License-Identifier: MPL-2.0
//! Synthetic SIO0 peer. All times are 12.288 MHz scheduler ticks.
use super::*;

const BIT: u64 = TICKS_PER_SECOND / 19_200;
const FRAME: u64 = 10 * BIT;
const SAMPLE: u64 = 9 * BIT + BIT / 2;
const READY: LinkInputs = LinkInputs {
    cts_high: false,
    sense_high: false,
};

fn uart() -> System<Ngp> {
    let mut s = hello(Model::Ngpc);
    s.ngp_set_link(Some(READY)).unwrap();
    poke(&mut s, 0x20, 0x80);
    poke(&mut s, 0x53, 5);
    poke(&mut s, 0x52, 0x69);
    s
}

fn loopback(split: bool) -> (Vec<LinkEvent>, Vec<u8>) {
    // Program the BIOS UART rate, write two successive bytes (one in
    // flight and one held), then repeatedly LD A,($50) and branch back.
    let mut s = guest(
        Model::Ngp,
        &[
            0x08, 0x20, 0x80, 0x08, 0x53, 5, 0x08, 0x52, 0x69, 0x08, 0x50, 0xff, 0x08, 0x50, 0x00,
            0xc0, 0x50, 0x21, 0x68, 0xfb,
        ],
    );
    s.ngp_set_link(Some(READY)).unwrap();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut events = Vec::new();
    let mut advance = |s: &mut System<Ngp>, end| {
        let target = Time::ngp(end);
        assert_eq!(
            s.run_until(&mut trace, target, &mut s.slot()),
            RunOutcome::Reached(target)
        );
        events.extend(s.ngp_link_drain());
    };
    if split {
        for cut in [1, 2000, 8401, 12_345, 16_000, 20_001] {
            advance(&mut s, cut);
        }
    }
    let echo = 48_000;
    advance(&mut s, echo);
    let start = trace
        .obs
        .0
        .iter()
        .find(|e| e.addr == 0x50 && e.class == Class::Change)
        .unwrap()
        .at
        .edge;
    assert_eq!(
        events,
        [
            LinkEvent::Tx {
                at: Time::ngp(start + FRAME),
                byte: 0xff
            },
            LinkEvent::Tx {
                at: Time::ngp(start + 2 * FRAME),
                byte: 0
            },
        ]
    );
    for event in &events {
        let LinkEvent::Tx { byte, .. } = *event else {
            unreachable!()
        };
        s.ngp_link_receive(&[byte]).unwrap();
    }
    let mut received = Vec::new();
    for (i, expected) in [(0, 0xff), (1, 0)] {
        let at = echo + i * FRAME + SAMPLE;
        if split {
            run(&mut s, at - 1);
            run(&mut s, at);
            assert_eq!(s.ngp_peek(0x50), if i == 0 { 0 } else { 0xff });
        }
        run(&mut s, at + 1);
        received.push(s.ngp_peek(0x50));
        assert_eq!(s.ngp_peek(0x50), expected);
        run(&mut s, at + FRAME / 2);
        assert_eq!(s.ngp_peek(0x77) & 8, 0, "guest read clears RX0");
        assert_eq!(s.ngp_peek(0x51) & 0x1c, 0);
    }
    assert!(s.ngp_link_drain().is_empty());
    (events, received)
}

#[test]
fn ordered_loopback_is_independent_of_cuts() {
    let straight = loopback(false);
    assert_eq!(straight.1, [0xff, 0]);
    assert_eq!(loopback(true), straight);
}

#[test]
fn cts_stalls_only_the_next_frame_and_tx_irq_precedes_delivery() {
    let mut s = uart();
    let blocked = LinkInputs {
        cts_high: true,
        ..READY
    };
    s.ngp_set_link(Some(blocked)).unwrap();
    poke(&mut s, 0x50, 0x35);
    run(&mut s, FRAME * 2);
    assert_eq!(s.ngp_peek(0x77), 0);
    assert_eq!(s.ngp_peek(0x18) & 4, 4);
    assert!(s.ngp_link_drain().is_empty());
    let start = s.cut().edge;
    s.ngp_set_link(Some(READY)).unwrap();
    run(&mut s, start + BIT);
    s.ngp_set_link(Some(blocked)).unwrap();
    run(&mut s, start + FRAME - BIT);
    assert_eq!(s.ngp_peek(0x77), 0);
    run(&mut s, start + FRAME - BIT + 1);
    assert_eq!(s.ngp_peek(0x77), 0x80);
    poke(&mut s, 0x50, 0xe7);
    run(&mut s, start + FRAME);
    assert!(s.ngp_link_drain().is_empty());
    run(&mut s, start + 3 * FRAME);
    assert_eq!(
        s.ngp_link_drain(),
        [LinkEvent::Tx {
            at: Time::ngp(start + FRAME),
            byte: 0x35
        }]
    );
    let resume = s.cut().edge;
    s.ngp_set_link(Some(READY)).unwrap();
    run(&mut s, resume + FRAME + 1);
    assert_eq!(
        s.ngp_link_drain(),
        [LinkEvent::Tx {
            at: Time::ngp(resume + FRAME),
            byte: 0xe7
        }]
    );
}

#[test]
fn rts_pauses_the_peer_and_unread_data_survives_overrun() {
    let mut s = uart();
    poke(&mut s, 0xb2, 1);
    poke(&mut s, 0xb2, 3);
    s.ngp_link_receive(&[0x91, 0x72]).unwrap();
    run(&mut s, FRAME * 2);
    assert_eq!(s.ngp_link_pins(), Some((true, READY)));
    assert_eq!(s.ngp_peek(0x77), 0);
    let start = s.cut().edge;
    poke(&mut s, 0xb2, 0);
    s.ngp_link_receive(&[0x43]).unwrap();
    assert_eq!(
        s.ngp_link_drain(),
        [
            LinkEvent::Rts {
                at: Time::ngp(0),
                high: true
            },
            LinkEvent::Rts {
                at: Time::ngp(start),
                high: false
            },
        ]
    );
    run(&mut s, start + BIT);
    poke(&mut s, 0xb2, 1);
    run(&mut s, start + SAMPLE);
    assert_eq!(s.ngp_peek(0x77), 0);
    run(&mut s, start + SAMPLE + 1);
    assert_eq!(s.ngp_peek(0x50), 0x91);
    assert_eq!(s.ngp_peek(0x77), 8);
    run(&mut s, start + 3 * FRAME);
    assert_eq!(s.ngp_peek(0x51), 0);
    poke(&mut s, 0xb2, 0);
    run(&mut s, start + 6 * FRAME);
    assert_eq!(s.ngp_peek(0x50), 0x91);
    assert_eq!(s.ngp_peek(0x51), 0x10);
    assert_eq!(s.ngp_peek(0x54), 0);
    assert_eq!(s.ngp_peek(0x78), 0);
}

#[test]
fn sense_is_explicit_and_unplug_restores_standalone_state_support() {
    let mut s = hello(Model::Ngp);
    let identity = s.ngp_state_identity();
    let before = snapshot(&s);
    assert_eq!(s.ngp_link_pins(), None);
    assert_eq!(s.ngp_peek(0xb1), 7);
    assert!(s.ngp_link_receive(&[1]).is_err());
    s.ngp_set_link(Some(READY)).unwrap();
    assert_eq!(s.ngp_peek(0xb1), 3);
    assert_eq!(s.ngp_link_pins(), Some((false, READY)));
    s.ngp_set_link(Some(LinkInputs {
        sense_high: true,
        ..READY
    }))
    .unwrap();
    assert_eq!(s.ngp_peek(0xb1), 7);
    assert_eq!(s.ngp_peek(0x18) & 4, 0);
    assert!(s.ensure_state_supported().is_err());
    assert!(s.ngp_file_requirements(&mut s.state_scratch()).is_err());
    assert!(
        s.load_ngp_positional(&before, &mut s.state_scratch())
            .is_err()
    );
    s.ngp_set_link(None).unwrap();
    assert_eq!(s.ngp_peek(0xb1), 7);
    assert_eq!(s.ngp_peek(0x18) & 4, 4);
    assert_eq!(s.ngp_state_identity(), identity);
    assert_eq!(snapshot(&s), before);
}

#[test]
fn fault_replay_preserves_input_and_publishes_output_once() {
    // HALT with a reserved standby mode forces a rollback to the retained
    // prefix. Both transfers complete well before this guest reaches HALT.
    let mut s = guest(Model::Ngpc, &[0x08, 0x6e, 0x0c, 0x05]);
    s.ngp_set_link(Some(READY)).unwrap();
    poke(&mut s, 0x52, 0x6a); // 8N1, internal clock, 64 ticks per bit
    poke(&mut s, 0x50, 0x9d);
    s.ngp_link_receive(&[0x38]).unwrap();
    assert!(matches!(
        s.run_until(&mut Play, Time::ngp(32_000), &mut s.slot()),
        RunOutcome::UnknownHardware {
            evidence: "TMP95C061 reserved standby",
            ..
        }
    ));
    assert_eq!(s.ngp_peek(0x50), 0x38);
    assert_eq!(s.ngp_peek(0x77), 0x88);
    assert_eq!(
        s.ngp_link_drain(),
        [LinkEvent::Tx {
            at: Time::ngp(640),
            byte: 0x9d
        }]
    );
}
