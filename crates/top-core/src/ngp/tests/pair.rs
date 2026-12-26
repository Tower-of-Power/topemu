// SPDX-License-Identifier: MPL-2.0
//! The TLCS-900/H at each end programs its own UART. No host-injected data.
use super::*;
use crate::ngp::pair::{
    NgpPair,
    NgpSeat::{A, B},
};

const BIT: u64 = TICKS_PER_SECOND / 19_200;
const SAMPLE: u64 = 9 * BIT + BIT / 2;
const SETUP: &[u8] = &[0x08, 0x20, 0x80, 0x08, 0x53, 5, 0x08, 0x52, 0x69];

fn program(bytes: &[u8]) -> Vec<u8> {
    let mut code = SETUP.to_vec();
    for &byte in bytes {
        code.extend([0x08, 0x50, byte]);
    }
    code.extend([0x68, 0xfe]);
    code
}

fn pair(a: &[u8], b: &[u8]) -> System<NgpPair> {
    NgpPair::from_seats(
        [guest(Model::Ngp, a), guest(Model::Ngpc, b)],
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn advance(s: &mut System<NgpPair>, end: u64) {
    let target = Time::ngp(end);
    assert_eq!(
        s.run_until(&mut Play, target, &mut s.slot()),
        RunOutcome::Reached(target)
    );
}

fn digest(s: &mut System<NgpPair>) -> u64 {
    let (mut scratch, mut cache) = s.hash_tools();
    s.state_hash(&mut scratch, &mut cache).unwrap()
}

/// Date a guest strobe independently of the paired scheduler.
fn last_write(code: &[u8], address: u32) -> u64 {
    let mut s = guest(Model::Ngpc, code);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let target = Time::ngp(100_000);
    assert_eq!(
        s.run_until(&mut trace, target, &mut s.slot()),
        RunOutcome::Reached(target)
    );
    trace
        .obs
        .0
        .iter()
        .rev()
        .find(|e| e.addr == address && e.class == Class::Change)
        .unwrap()
        .at
        .edge
}

#[test]
fn simultaneous_starts_sample_once_and_restore_mid_frame() {
    let a = program(&[0x35]);
    let b = program(&[0xca]);
    let start = last_write(&a, 0x50);
    let mut s = pair(&a, &b);
    for seat in [A, B] {
        assert_eq!(s.ngp_pair_peek(seat, 0xb1) & 4, 0);
        assert_eq!(s.ngp_pair_peek(seat, 0x18) & 4, 0);
    }
    advance(&mut s, start + 3 * BIT);
    let saved = s.save_ngp_pair().unwrap();
    let mut fresh = pair(&a, &b);
    fresh.load_ngp_pair(&saved).unwrap();
    assert_eq!(digest(&mut s), digest(&mut fresh));
    advance(&mut fresh, start + SAMPLE);
    for seat in [A, B] {
        assert_eq!(fresh.ngp_pair_peek(seat, 0x50), 0);
        assert_eq!(fresh.ngp_pair_peek(seat, 0x77), 0x80);
    }
    advance(&mut fresh, start + SAMPLE + 1);
    assert_eq!(fresh.ngp_pair_peek(A, 0x50), 0xca);
    assert_eq!(fresh.ngp_pair_peek(B, 0x50), 0x35);
    for seat in [A, B] {
        assert_eq!(fresh.ngp_pair_peek(seat, 0x77), 0x88);
    }
    let end = start + 12 * BIT;
    advance(&mut fresh, end);
    advance(&mut s, end);
    let mut straight = pair(&a, &b);
    advance(&mut straight, end);
    assert_eq!(digest(&mut fresh), digest(&mut s));
    assert_eq!(digest(&mut fresh), digest(&mut straight));
}

#[test]
fn crossed_rts_releases_held_byte_and_unread_data_overruns() {
    let a = program(&[0x76]);
    let mut b = vec![0x08, 0xb2, 1];
    b.extend(SETUP);
    for _ in 0..48 {
        b.extend([0xf1, 0, 0x40, 0, 0]);
    }
    b.extend([0x08, 0xb2, 0, 0x68, 0xfe]);
    let release = last_write(&b, 0xb2);
    assert!(release > last_write(&a, 0x50) + 10 * BIT);
    let mut s = pair(&a, &b);
    advance(&mut s, release);
    assert_eq!(s.ngp_pair_peek(A, 0x18) & 4, 4);
    assert_eq!(s.ngp_pair_peek(A, 0x77), 0);
    assert_eq!(s.ngp_pair_peek(B, 0x50), 0);
    advance(&mut s, release + 1);
    assert_eq!(s.ngp_pair_peek(A, 0x18) & 4, 0);
    let saved = s.save_ngp_pair().unwrap();
    advance(&mut s, release + 1 + SAMPLE + 1);
    assert_eq!(s.ngp_pair_peek(B, 0x50), 0x76);
    let expected = digest(&mut s);
    s.load_ngp_pair(&saved).unwrap();
    advance(&mut s, release + 1 + SAMPLE);
    assert_eq!(s.ngp_pair_peek(B, 0x50), 0);
    advance(&mut s, release + 1 + SAMPLE + 1);
    assert_eq!(digest(&mut s), expected);

    let mut s = pair(&program(&[0xab, 0xcd]), &program(&[]));
    advance(&mut s, 60_000);
    assert_eq!(s.ngp_pair_peek(B, 0x50), 0xab);
    assert_eq!(s.ngp_pair_peek(B, 0x51) & 0x10, 0x10);
    assert_eq!(s.ngp_pair_peek(A, 0x51) & 0x10, 0);
}

#[test]
fn joint_file_refuses_wrong_media_and_damage_atomically() {
    let a = program(&[0x37]);
    let b = program(&[0x91]);
    let mut s = pair(&a, &b);
    advance(&mut s, 42_000);
    let before = digest(&mut s);
    let swapped = pair(&b, &a).save_ngp_pair().unwrap();
    assert!(s.load_ngp_pair(&swapped).is_err());
    let mut damaged = s.save_ngp_pair().unwrap();
    damaged.pop();
    assert!(s.load_ngp_pair(&damaged).is_err());
    assert_eq!(s.cut(), Time::ngp(42_000));
    assert_eq!(digest(&mut s), before);
}

#[test]
fn cable_does_not_queue_bytes_for_a_disabled_receiver() {
    let a = program(&[0x63]);
    let mut b = vec![0x00; 192];
    b.extend(program(&[]));
    let mut s = pair(&a, &b);
    advance(&mut s, 120_000);
    assert_eq!(s.ngp_pair_peek(B, 0x52), 0x69);
    assert_eq!(s.ngp_pair_peek(B, 0x50), 0);
    assert_eq!(s.ngp_pair_peek(B, 0x77) & 8, 0);
}

#[test]
fn stopped_generator_holds_tx_and_misses_rx_until_restart() {
    // A queues its byte with TRUN.7 clear. B sends at the same tick.
    let mut a = program(&[0x41]);
    a[2] = 0;
    a.truncate(a.len() - 2);
    for _ in 0..48 {
        a.extend([0xf1, 0, 0x40, 0, 0]);
    }
    a.extend([0x08, 0x20, 0x80, 0x68, 0xfe]);
    let b = program(&[0x42]);
    let release = last_write(&a, 0x20);
    assert!(release > last_write(&b, 0x50) + 10 * BIT);
    let mut s = pair(&a, &b);
    advance(&mut s, release);
    assert_eq!(s.ngp_pair_peek(B, 0x77), 0x80);
    assert_eq!(s.ngp_pair_peek(B, 0x50), 0);
    let saved = s.save_ngp_pair().unwrap();
    let mut fresh = pair(&a, &b);
    fresh.load_ngp_pair(&saved).unwrap();
    advance(&mut fresh, release + SAMPLE);
    assert_eq!(fresh.ngp_pair_peek(B, 0x50), 0);
    advance(&mut fresh, release + SAMPLE + 1);
    assert_eq!(fresh.ngp_pair_peek(B, 0x50), 0x41);
    assert_eq!(fresh.ngp_pair_peek(A, 0x50), 0);
    assert_eq!(fresh.ngp_pair_peek(A, 0x77), 0x80);
}

#[test]
fn t2_needs_both_run_and_a_clock_tap_to_start_a_transfer() {
    // T2 matches on every 256-tick tap. A enables the missing clock
    // input after B has already sent a start, which A must miss.
    for (run, mode, reg, enable) in [(0x80, 1, 0x20, 0x84), (0x84, 0, 0x28, 1)] {
        let setup = |run, mode, byte| {
            vec![
                0x08, 0x26, 1, 0x08, 0x28, mode, 0x08, 0x20, run, 0x08, 0x52, 0x68, 0x08, 0x50,
                byte,
            ]
        };
        let mut a = setup(run, mode, 0x59);
        let mut b = setup(0x84, 1, 0x64);
        b.extend([0x68, 0xfe]);
        for _ in 0..24 {
            a.extend([0xf1, 0, 0x40, 0, 0]);
        }
        a.extend([0x08, reg, enable, 0x68, 0xfe]);
        let release = last_write(&a, u32::from(reg));
        let mut s = pair(&a, &b);
        // Before even the earliest of 152 receiver matches after release.
        advance(&mut s, release + 151 * 256);
        assert_eq!(s.ngp_pair_peek(B, 0x50), 0);
        advance(&mut s, release + 160 * 256);
        assert_eq!(s.ngp_pair_peek(B, 0x50), 0x59);
        assert_eq!(s.ngp_pair_peek(A, 0x50), 0);
    }
}
