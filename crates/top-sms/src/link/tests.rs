// SPDX-License-Identifier: MPL-2.0
use super::*;

fn tick(cable: &mut Cable, at: u64, strobe: impl FnOnce(&mut Cable, [u8; 2])) {
    let falls = cable.deliver(at);
    let levels = cable.levels();
    strobe(cable, levels);
    cable.finish_tick(at, levels, falls);
}

fn before(cable: &mut Cable, at: u64) {
    while cable.deadline() < at {
        let due = cable.deadline();
        tick(cable, due, |_, _| {});
        assert!(cable.deadline() > due);
    }
}

fn phase(origin: u64, half_bits: u64, baud: u64) -> u64 {
    origin + (half_bits * TICK_RATE).div_ceil(2 * baud)
}

#[test]
fn walks_all_wires_in_both_directions_and_resolves_opposed_outputs() {
    // The §5.3 wire map is single-source. Contention and delay are v1 policy.
    let wires = [2, 3, 0, 1, 5, 4, 6];
    for from in 0..2 {
        let to = 1 - from;
        for (pin, peer) in wires.into_iter().enumerate() {
            let local_bit = 1 << pin;
            let peer_bit = 1 << peer;
            let mut cable = Cable::new(GgLinkOptions::DEFAULT);
            tick(&mut cable, 4, |c, levels| {
                c.endpoints[from].write(1, !local_bit);
                c.endpoints[from].write(2, !local_bit);
                assert_eq!(c.endpoints[from].peek(1, levels[from]), PINS ^ local_bit);
                assert_eq!(c.endpoints[to].peek(1, levels[to]), PINS);
            });
            assert_eq!(cable.deadline(), 4 + GG_LINK_DELAY_MD_TICKS);
            tick(&mut cable, 5, |c, levels| {
                assert_eq!(levels[to], PINS ^ peer_bit);
                assert_eq!(c.endpoints[to].peek(1, levels[to]), PINS ^ peer_bit);
                c.endpoints[to].write(2, !peer_bit); // Oppose the low with local high.
                assert_eq!(c.endpoints[to].peek(1, levels[to]), PINS);
            });
            assert_eq!(cable.deadline(), u64::MAX);
            tick(&mut cable, 6, |c, _| c.endpoints[from].write(2, 0xff));
            tick(&mut cable, 7, |c, levels| {
                assert_eq!(c.endpoints[from].peek(1, levels[from]), PINS);
            });
        }
    }
}

#[test]
fn full_duplex_uses_nominal_deadlines_and_carries_phase_across_frames() {
    // 8N1 framing is single-source. Rational deadlines are v1 policy.
    let start = 25;
    for (selector, baud) in [4800, 2400, 1200, 300].into_iter().enumerate() {
        let control = (u8::try_from(selector).unwrap() << 6) | RX | TX | SERIAL_NMI;
        let mut cable = Cable::new(GgLinkOptions::DEFAULT);
        tick(&mut cable, start, |c, _| {
            for (endpoint, byte) in c.endpoints.iter_mut().zip([0x55, 0x96]) {
                endpoint.write(5, control);
                endpoint.write(3, byte);
                assert_eq!(endpoint.peek(5, PINS), control | 1);
            }
        });
        assert_eq!(cable.endpoints[0].peek(5, PINS), control);
        tick(&mut cable, start + 1, |c, levels| {
            assert_eq!(levels.map(|pins| pins & RX), [0; 2]);
            c.endpoints[0].write(3, 0x3c);
            c.endpoints[1].write(3, 0xf1);
        });
        tick(&mut cable, start + 2, |c, _| {
            for endpoint in &mut c.endpoints {
                endpoint.write(3, 0xde); // Full holding slot, but readback still changes.
                assert_eq!(endpoint.peek(3, PINS), 0xde);
                assert_eq!(endpoint.peek(5, PINS), control | 1);
            }
        });
        for bit in 1..=20 {
            let edge = phase(start, 2 * bit, baud);
            before(&mut cable, edge);
            assert!(
                cable
                    .endpoints
                    .iter()
                    .all(|e| e.tx.unwrap().deadline() == edge)
            );
            tick(&mut cable, edge, |_, _| {});
            if bit == 10 {
                assert_eq!(cable.endpoints.map(|e| e.peek(4, PINS)), [0x96, 0x55]);
                assert_eq!(cable.endpoints.map(|e| e.peek(5, PINS)), [control | 2; 2]);
            }
        }
        // The second received frame overwrites the unread first frame.
        assert_eq!(cable.endpoints.map(|e| e.peek(4, PINS)), [0xf1, 0x3c]);
        assert_eq!(cable.endpoints.map(|e| e.nmi.edge_id), [1; 2]);
        assert_eq!(cable.endpoints.map(|e| e.peek(5, PINS)), [control | 2; 2]);
        assert!(cable.endpoints.iter().all(|e| e.tx.is_none()));
    }
}

#[test]
fn frame_rates_latch_and_rx_false_start_and_disable_wait_for_a_new_fall() {
    let mut cable = Cable::new(GgLinkOptions::DEFAULT);
    let start = 0;
    tick(&mut cable, start, |c, _| {
        c.endpoints[0].write(5, TX);
        c.endpoints[0].write(3, 0x67);
        c.endpoints[1].write(5, RX);
    });
    tick(&mut cable, 1, |c, _| {
        // Delivery uses the existing RX selector. A and B will use the
        // new selector for the next frame, including a queued byte.
        c.endpoints[0].write(5, 0x40 | TX);
        c.endpoints[0].write(3, 0x82);
        c.endpoints[1].write(5, 0x40 | RX);
    });
    let second = phase(start, 20, 4800);
    before(&mut cable, second);
    assert_eq!(cable.endpoints[1].peek(4, PINS), 0x67);
    tick(&mut cable, second, |_, _| {});
    assert_eq!(
        cable.endpoints[0].tx.unwrap().deadline(),
        phase(second, 2, 2400)
    );
    before(&mut cable, phase(second + 1, 19, 2400) + 1);
    assert_eq!(cable.endpoints[1].peek(4, PINS), 0x82);

    let mut cable = Cable::new(GgLinkOptions::DEFAULT);
    tick(&mut cable, 0, |c, _| {
        c.endpoints[0].write(2, !TX);
        c.endpoints[0].write(1, !TX);
        c.endpoints[1].write(5, RX);
    });
    tick(&mut cable, 1, |c, _| c.endpoints[0].write(1, PINS));
    before(&mut cable, phase(1, 1, 4800) + 1);
    assert!(cable.endpoints[1].rx.is_none());
    assert_eq!(cable.endpoints[1].peek(5, PINS), RX);

    let now = phase(1, 1, 4800) + 1;
    tick(&mut cable, now, |c, _| c.endpoints[0].write(1, !TX));
    tick(&mut cable, now + 1, |c, _| c.endpoints[1].write(5, 0));
    tick(&mut cable, now + 2, |c, _| c.endpoints[1].write(5, RX));
    assert!(cable.endpoints[1].rx.is_none());
}

#[test]
fn tx_disable_aborts_both_buffers_and_restores_parallel_latch() {
    let mut cable = Cable::new(GgLinkOptions::DEFAULT);
    tick(&mut cable, 0, |c, _| {
        let a = &mut c.endpoints[0];
        a.write(3, 0x53);
        a.write(1, 0);
        a.write(2, !TX);
        a.write(5, TX);
        assert_eq!(a.peek(1, PINS) & TX, TX);
    });
    assert!(cable.endpoints[0].tx.is_none()); // Disabled write was readback only.
    tick(&mut cable, 1, |c, _| c.endpoints[0].write(3, 0x25));
    tick(&mut cable, 2, |c, _| c.endpoints[0].write(3, 0x39));
    assert!(cable.endpoints[0].holding.is_some());
    tick(&mut cable, 3, |c, _| c.endpoints[0].write(5, 0));
    assert_eq!(cable.endpoints[0].peek(3, PINS), 0x39);
    assert_eq!(cable.endpoints[0].peek(5, PINS), 0);
    tick(&mut cable, 4, |c, levels| {
        assert_eq!(levels[1] & RX, 0);
        assert_eq!(c.endpoints[0].peek(1, levels[0]) & TX, 0);
        c.endpoints[0].write(5, TX);
    });
    assert!(cable.endpoints[0].tx.is_none());
    tick(&mut cable, 5, |_, levels| assert_eq!(levels[1] & RX, RX));
}

// Error clear on a consuming read is `consensus` (system §5.3 rule 5), not a
// hardware measurement. Retain is a comparison policy.
#[test]
fn bad_stop_and_consuming_read_at_completion_neighbors() {
    let completion = phase(1, 19, 4800);
    for policy in [
        GgRxErrorClear::Clear,
        GgRxErrorClear::Strict,
        GgRxErrorClear::Retain,
    ] {
        for read_at in completion - 1..=completion + 1 {
            let mut cable = Cable::new(GgLinkOptions::DEFAULT);
            tick(&mut cable, 0, |c, _| {
                // In parallel mode hold peer RX low through the entire frame.
                c.endpoints[0].write(1, !TX);
                c.endpoints[0].write(2, !TX);
                c.endpoints[1].write(5, RX | SERIAL_NMI);
            });
            before(&mut cable, read_at);
            tick(&mut cable, read_at, |c, levels| {
                let b = &mut c.endpoints[1];
                let completed = read_at > completion;
                assert_eq!(b.peek(4, levels[1]), if completed { 0 } else { 0xff });
                assert_eq!(b.peek(5, levels[1]) & 6, if completed { 6 } else { 0 });
                b.consume_rx(policy);
                assert!(!b.hack_used(HackId::GgRxErrorClear));
            });
            before(&mut cable, completion + 2);
            let b = &cable.endpoints[1];
            assert_eq!(b.peek(4, PINS), 0);
            let consumed = read_at > completion;
            let error = !consumed || policy == GgRxErrorClear::Retain;
            assert_eq!(
                b.peek(5, PINS) & 7,
                u8::from(!consumed) * 2 + u8::from(error) * 4
            );
            assert_eq!(b.nmi.edge_id, 1);
            assert_eq!(b.nmi.level, u8::from(!consumed));
            assert!(!b.hack_used(HackId::GgRxErrorClear));
        }
    }
}

#[test]
fn pc6_and_receive_completion_mask_each_other_across_all_three_orders() {
    let completion = phase(1, 19, 4800);
    for fall in completion - 1..=completion + 1 {
        let mut cable = Cable::new(GgLinkOptions::DEFAULT);
        tick(&mut cable, 0, |c, _| {
            c.endpoints[0].write(5, TX);
            c.endpoints[0].write(3, 0xa2);
            c.endpoints[1].write(5, RX | SERIAL_NMI);
            let b = &mut c.endpoints[1];
            b.write(2, PINS);
            b.instruction_retired(0);
        });
        tick(&mut cable, 1, |c, _| c.endpoints[1].instruction_retired(1));
        before(&mut cable, fall - 1);
        tick(&mut cable, fall - 1, |c, _| {
            c.endpoints[0].write(1, !PC6);
            c.endpoints[0].write(2, !PC6);
        });
        before(&mut cable, completion.max(fall) + 1);
        let b = &cable.endpoints[1];
        assert!(b.parallel_request && b.serial_request);
        assert_eq!(b.nmi.edge_id, 1);
        assert_eq!(b.nmi.since, fall.min(completion));
    }
}

#[test]
fn an_exact_handoff_keeps_nmi_low_and_disable_wins_a_pc6_fall() {
    let completion = phase(1, 19, 4800);
    for disable in completion - 1..=completion + 1 {
        let mut cable = Cable::new(GgLinkOptions::DEFAULT);
        tick(&mut cable, 0, |c, _| {
            c.endpoints[0].write(5, TX);
            c.endpoints[0].write(3, 0x53);
            c.endpoints[0].write(2, !PC6);
            let b = &mut c.endpoints[1];
            b.write(2, PINS);
            b.write(5, RX | SERIAL_NMI);
            b.instruction_retired(0);
        });
        tick(&mut cable, 1, |c, _| c.endpoints[1].instruction_retired(1));
        tick(&mut cable, 2, |c, _| c.endpoints[0].write(1, !PC6));
        before(&mut cable, disable);
        assert_eq!(cable.endpoints[1].nmi.since, 3);
        tick(&mut cable, disable, |c, _| c.endpoints[1].write(2, 0xff));
        before(&mut cable, completion + 2);
        let b = &cable.endpoints[1];
        assert!(b.serial_request && !b.parallel_request);
        assert_eq!(b.nmi.level, 1);
        assert_eq!(b.nmi.edge_id, if disable < completion { 2 } else { 1 });
    }

    let mut cable = Cable::new(GgLinkOptions::DEFAULT);
    tick(&mut cable, 0, |c, _| {
        let b = &mut c.endpoints[1];
        b.write(2, PINS);
        b.instruction_retired(0);
    });
    tick(&mut cable, 1, |c, _| {
        c.endpoints[1].instruction_retired(1);
        c.endpoints[0].write(1, !PC6);
        c.endpoints[0].write(2, !PC6);
    });
    tick(&mut cable, 2, |c, _| c.endpoints[1].write(2, 0xff));
    assert_eq!(cable.endpoints[1].nmi.edge_id, 0);
}

#[test]
fn rearm_requires_a_fall_after_the_following_instruction_retires() {
    let retirement = 10;
    for fall in retirement - 1..=retirement + 1 {
        let mut cable = Cable::new(GgLinkOptions::DEFAULT);
        tick(&mut cable, 0, |c, _| {
            let b = &mut c.endpoints[1];
            b.write(2, PINS);
            b.instruction_retired(0);
        });
        tick(&mut cable, 1, |c, _| c.endpoints[1].instruction_retired(1));
        tick(&mut cable, 2, |c, _| {
            c.endpoints[0].write(1, !PC6);
            c.endpoints[0].write(2, !PC6);
        });
        tick(&mut cable, 3, |_, _| {});
        assert_eq!(cable.endpoints[1].nmi.edge_id, 1);
        tick(&mut cable, 4, |c, _| {
            c.endpoints[0].write(1, PINS);
            c.endpoints[1].write(2, 0xff);
        });
        tick(&mut cable, 5, |c, _| {
            let b = &mut c.endpoints[1];
            b.write(2, PINS);
            b.instruction_retired(5);
        });
        // The CPU may commit earlier than its announced boundary.
        tick(&mut cable, 6, |c, _| {
            c.endpoints[1].instruction_retired(retirement);
        });
        let mut at = fall - 1;
        while at <= fall.max(retirement) {
            tick(&mut cable, at, |c, _| {
                if at == fall - 1 {
                    c.endpoints[0].write(1, !PC6);
                }
            });
            at += 1;
        }
        let b = &cable.endpoints[1];
        assert_eq!(b.nmi.edge_id, if fall > retirement { 2 } else { 1 });
        assert_eq!(b.nmi.level, u8::from(fall > retirement));
    }
}

#[test]
fn receive_uses_the_committed_nmi_enable_and_disabling_it_keeps_a_held_request() {
    let completion = phase(1, 19, 4800);
    for change in completion - 1..=completion + 1 {
        for enable in [false, true] {
            let mut cable = Cable::new(GgLinkOptions::DEFAULT);
            let control = |enabled| RX | if enabled { SERIAL_NMI } else { 0 };
            tick(&mut cable, 0, |c, _| {
                c.endpoints[0].write(5, TX);
                c.endpoints[0].write(3, 0x36);
                c.endpoints[1].write(5, control(!enable));
            });
            before(&mut cable, change);
            tick(&mut cable, change, |c, _| {
                c.endpoints[1].write(5, control(enable));
            });
            before(&mut cable, completion + 2);
            let b = &cable.endpoints[1];
            let latched = enable == (change <= completion);
            assert_eq!(b.peek(4, PINS), 0x36);
            assert_eq!(b.nmi.edge_id, u64::from(latched));
            assert_eq!(b.serial_request, latched);
            tick(&mut cable, completion + 2, |c, _| {
                c.endpoints[1].consume_rx(GgRxErrorClear::Retain);
            });
            assert_eq!(cable.endpoints[1].nmi.level, 0);
        }
    }
}

struct Buf<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Buf<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
}

impl<const N: usize> top_state::Put for Buf<N> {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        assert!(end <= N);
        self.bytes[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
}

fn round_trip_cable(cable: &Cable, cut: u64) -> (Cable, Cable) {
    use top_state::Pod;

    assert!(cable.valid(GgLinkOptions::DEFAULT, 0));
    assert!(cable.valid_at_cut(cut));

    let mut wire = Buf::<{ Cable::WIRE_LEN }>::new();
    cable.put(&mut wire);
    assert_eq!(wire.len, Cable::WIRE_LEN);
    let mut wire_in = &wire.bytes[..wire.len];
    let mut pos_restored = Cable::new(GgLinkOptions::STRICT);
    pos_restored.get(&mut wire_in).unwrap();
    assert!(wire_in.is_empty());
    assert_eq!(pos_restored, *cable);
    assert!(pos_restored.valid(GgLinkOptions::DEFAULT, 0));
    assert!(pos_restored.valid_at_cut(cut));

    let mut file = Buf::<{ Cable::FILE_LEN }>::new();
    cable.put_file(&mut file);
    assert_eq!(file.len, Cable::FILE_LEN);
    let mut file_in = &file.bytes[..file.len];
    let mut file_restored = Cable::new(GgLinkOptions::STRICT);
    file_restored.get_file(&mut file_in).unwrap();
    assert!(file_in.is_empty());
    assert_eq!(file_restored, *cable);
    assert!(file_restored.valid(GgLinkOptions::DEFAULT, 0));
    assert!(file_restored.valid_at_cut(cut));

    (pos_restored, file_restored)
}

fn assert_matches_to_completion(
    original: &Cable,
    pos_restored: &mut Cable,
    file_restored: &mut Cable,
    done: u64,
    control: u8,
) {
    let mut live = *original;
    for cable in [&mut live, pos_restored, file_restored] {
        before(cable, done);
        assert_eq!(cable.deadline(), u64::MAX);
        assert_eq!(cable.endpoints.map(|e| e.peek(4, PINS)), [0xf1, 0x3c]);
        assert_eq!(cable.endpoints.map(|e| e.peek(5, PINS)), [control | 2; 2]);
        assert!(cable.endpoints.iter().all(|e| {
            e.nmi.level == 1
                && e.nmi.edge_id == 1
                && e.tx.is_none()
                && e.rx.is_none()
                && e.holding.is_none()
        }));
    }
    assert_eq!(*pos_restored, live);
    assert_eq!(*file_restored, live);
}

#[test]
fn mid_byte_pod_restore_matches_uninterrupted_transfer_and_validates_cuts() {
    let start = 25;
    for (selector, baud) in [4800, 2400, 1200, 300].into_iter().enumerate() {
        let control = (u8::try_from(selector).unwrap() << 6) | RX | TX | SERIAL_NMI;
        let done = phase(start, 40, baud) + 1;
        let mut cable = Cable::new(GgLinkOptions::DEFAULT);
        tick(&mut cable, start, |c, _| {
            for (endpoint, byte) in c.endpoints.iter_mut().zip([0x55, 0x96]) {
                endpoint.write(5, control);
                endpoint.write(3, byte);
            }
        });

        // Cut A: during the pending 1-tick delivery delay of byte 1's start bit.
        let cut_a = start + 1;
        assert_eq!(cable.delivery_at, Some(cut_a));
        let (mut pos_a, mut file_a) = round_trip_cable(&cable, cut_a);

        // Queue byte 2 on both seats so `holding` is occupied during byte 1.
        for c in [&mut cable, &mut pos_a, &mut file_a] {
            tick(c, cut_a, |c, _| {
                c.endpoints[0].write(3, 0x3c);
                c.endpoints[1].write(3, 0xf1);
            });
        }
        let delivery_snap = cable;

        // Cut B: mid-byte during active TX/RX data bits with holding occupied.
        let cut_b = phase(start, 9, baud);
        before(&mut cable, cut_b);
        assert!(
            cable
                .endpoints
                .iter()
                .all(|e| e.tx.is_some() && e.rx.is_some() && e.holding.is_some())
        );
        let (mut pos_b, mut file_b) = round_trip_cable(&cable, cut_b);
        let mid_byte_snap = cable;

        // Cut C: after byte 1 completes with serial NMI held and byte 2 shifted into TX.
        let cut_c = phase(start, 20, baud) + 1;
        assert!(phase(start + 1, 19, baud) < phase(start, 20, baud));
        before(&mut cable, cut_c);
        assert_eq!(cable.delivery_at, Some(cut_c));
        assert!(cable.endpoints.iter().all(|e| e.nmi.level == 1
            && e.nmi.edge_id == 1
            && e.tx.is_some()
            && e.holding.is_none()));
        let (mut pos_c, mut file_c) = round_trip_cable(&cable, cut_c);
        let post_byte_snap = cable;

        assert_matches_to_completion(&delivery_snap, &mut pos_a, &mut file_a, done, control);
        assert_matches_to_completion(&mid_byte_snap, &mut pos_b, &mut file_b, done, control);
        assert_matches_to_completion(&post_byte_snap, &mut pos_c, &mut file_c, done, control);

        if selector == 0 {
            assert_negative_cut_validations(cut_a, &mid_byte_snap, cut_c, &post_byte_snap, done);
        }
    }
}

fn assert_negative_cut_validations(
    cut_a: u64,
    mid_byte_snap: &Cable,
    cut_c: u64,
    post_byte_snap: &Cable,
    done: u64,
) {
    assert!(!mid_byte_snap.valid(GgLinkOptions::STRICT, 0));

    let mut bad_delivery = *post_byte_snap;
    bad_delivery.delivery_at = None;
    assert!(!bad_delivery.valid(GgLinkOptions::DEFAULT, 0));

    let mut bad_cut_delivery = *post_byte_snap;
    bad_cut_delivery.delivery_at = Some(cut_c + 1);
    assert!(!bad_cut_delivery.valid_at_cut(cut_c));
    assert!(!bad_cut_delivery.valid_at_cut(cut_a));

    let mut bad_nmi_cut = *post_byte_snap;
    bad_nmi_cut.endpoints[0].nmi.since = cut_c;
    assert!(!bad_nmi_cut.valid_at_cut(cut_c));

    let mut bad_holding = *mid_byte_snap;
    bad_holding.endpoints[0].tx = None;
    assert!(!bad_holding.valid(GgLinkOptions::DEFAULT, 0));

    let mut bad_tx_floor = *mid_byte_snap;
    bad_tx_floor.endpoints[0].rx = None;
    bad_tx_floor.endpoints[1].rx = None;
    let tx_floor = bad_tx_floor.endpoints[0].tx.unwrap().floor;
    assert!(!bad_tx_floor.valid(GgLinkOptions::DEFAULT, tx_floor + 1));

    let mut bad_receive_origin = *mid_byte_snap;
    for endpoint in &mut bad_receive_origin.endpoints {
        endpoint.tx = None;
        endpoint.holding = None;
    }
    let rx_origin = bad_receive_origin.endpoints[0].rx.unwrap().origin;
    assert!(!bad_receive_origin.valid(GgLinkOptions::DEFAULT, rx_origin + 1));

    let mut completed = *post_byte_snap;
    before(&mut completed, done);
    assert!(completed.valid(GgLinkOptions::DEFAULT, 0));
    let nmi_since = completed.endpoints[0].nmi.since;
    assert!(!completed.valid(GgLinkOptions::DEFAULT, nmi_since + 1));
}

#[test]
fn pad_aliases_hack_reporting_error_clear_latch_and_tick_rate() {
    use top_state::Pod;

    assert_eq!(TICK_RATE, top_time::md_ticks_per_second(false));
    assert_eq!(TICK_RATE, 3 * 53_693_175);

    let mut endpoint = Endpoint::new();
    assert_eq!(endpoint.pad(false, 0x6b, 0x5a), 0xab);
    assert_eq!(endpoint.pad(true, 0x6b, 0x5a), 0xf6);
    endpoint.write(2, 0xfe);
    endpoint.write(1, 0x01);
    assert_eq!(endpoint.pad(false, 0x15, 0x1a), 0xd5);
    assert_eq!(endpoint.pad(true, 0x00, 0x1a), 0x76);
    assert_eq!(endpoint.pad(true, 0xff, 0x1a), 0x76);

    assert!(!endpoint.hack_used(HackId::GgLinkModel));
    assert!(!endpoint.hack_used(HackId::GgRxErrorClear));
    assert!(!endpoint.hack_used(HackId::ScBusRead));
    assert!(endpoint.activate_model());
    assert!(!endpoint.activate_model());
    assert!(endpoint.hack_used(HackId::GgLinkModel));
    assert!(!endpoint.hack_used(HackId::GgRxErrorClear));
    assert!(!endpoint.hack_used(HackId::ScBusRead));

    let completion = phase(1, 19, 4800) + 1;
    let mut cable = Cable::new(GgLinkOptions::DEFAULT);
    tick(&mut cable, 0, |c, _| {
        c.endpoints[0].write(1, !TX);
        c.endpoints[0].write(2, !TX);
        c.endpoints[1].write(5, RX | SERIAL_NMI);
    });
    before(&mut cable, completion);
    for (policy, clears) in [
        (GgRxErrorClear::Clear, true),
        (GgRxErrorClear::Strict, true),
        (GgRxErrorClear::Retain, false),
    ] {
        let mut rx = cable.endpoints[1];
        assert!(rx.error && rx.ready && rx.serial_request && !rx.used_error_clear);
        rx.consume_rx(policy);
        assert!(!rx.ready && !rx.serial_request);
        assert_eq!(rx.error, !clears);
        // The serialized latch still records the clear, but reports nothing.
        assert_eq!(rx.used_error_clear, clears);
        assert!(!rx.hack_used(HackId::GgRxErrorClear));
    }

    const { assert!(Cable::WIRE_LEN > 0) };
    const { assert!(Cable::FILE_LEN > Cable::WIRE_LEN) };
    const { assert!(Endpoint::WIRE_LEN > 0) };
    const { assert!(Endpoint::FILE_LEN > Endpoint::WIRE_LEN) };
    let cable_layout = top_state::file::layout::<Cable>();
    let cable_layout_again = top_state::file::layout::<Cable>();
    let endpoint_layout = top_state::file::layout::<Endpoint>();
    let options_layout = top_state::file::layout::<GgLinkOptions>();
    let policy_layout = top_state::file::layout::<GgRxErrorClear>();
    assert_eq!(cable_layout, cable_layout_again);
    assert_ne!(cable_layout, 0);
    assert_ne!(endpoint_layout, 0);
    assert_ne!(options_layout, 0);
    assert_ne!(policy_layout, 0);
    assert_ne!(cable_layout, endpoint_layout);
    assert_ne!(cable_layout, options_layout);
    assert_ne!(cable_layout, policy_layout);
    assert_ne!(endpoint_layout, options_layout);
    assert_ne!(endpoint_layout, policy_layout);
    assert_ne!(options_layout, policy_layout);
}
