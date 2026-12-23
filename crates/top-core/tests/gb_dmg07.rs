// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use top_core::{
    Play, RunOutcome, System,
    av::PcmBatch,
    gb::{
        Gb, GbConfig, GbExt, GbFrameBoundary, GbPairExt, GbQuadExt,
        dmg07::{
            DMG07_BIT_TICKS, DMG07_BYTE_TICKS, DMG07_PING_BYTE_GAP_TICKS,
            DMG07_PING_DEFAULT_GAP_TICKS, Dmg07Options, Dmg07Phase, GbQuad, GbQuadOutput,
            GbQuadSeat, QUAD_DELIVERY_TICKS, tx_byte_gap_ticks, tx_packet_gap_ticks,
        },
        pair::{GbPair, GbPairOptions, SerialTopology},
    },
};
use top_time::Time;

const PING_BURST: u64 = 4 * DMG07_BYTE_TICKS + 3 * DMG07_PING_BYTE_GAP_TICKS;
const FIRST_REPLY_PACKET: u64 = PING_BURST + DMG07_PING_DEFAULT_GAP_TICKS;

fn seat(replies: &[u8], cgb: bool) -> System<Gb> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    if cgb {
        rom[0x143] = 0x80;
    }
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &b| sum.wrapping_sub(b).wrapping_sub(1));
    let code = [
        0x01, 0, 3, 0x0b, 0x78, 0xb1, 0x20, 0xfb, // Wait through the cold Ping burst.
        0x21, 0, 0xc0, 0x11, 0, 2, // HL = received-byte log, DE = reply script.
        0x1a, 0x13, 0xe0, 1, 0x3e, 0x80, 0xe0, 2, // Load one reply and arm external SCK.
        0xf0, 2, 0xcb, 0x7f, 0x20, 0xfa, // Wait for SC.7 to clear.
        0xf0, 1, 0x22, 0x18, 0xed, // Log SB and immediately arm the next byte.
    ];
    rom[0x150..0x150 + code.len()].copy_from_slice(&code);
    rom[0x200..0x200 + replies.len()].copy_from_slice(replies);
    let config = if cgb {
        GbConfig::cgb_handover()
    } else {
        GbConfig::dmg_handover()
    };
    System::gb_power_on(config, rom.into_boxed_slice(), None, NonZeroU64::MIN).unwrap()
}

fn quad(occupied: [bool; 4], script: [&[u8]; 4]) -> System<GbQuad> {
    System::gb_quad_from_seats(
        core::array::from_fn(|i| occupied[i].then(|| seat(script[i], i == 3))),
        Dmg07Options::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Output {
    wire: Vec<(GbQuadSeat, u64, bool, bool)>,
    pcm: [Vec<[i16; 2]>; 4],
    video: [Vec<(u64, u64)>; 4],
}

impl GbQuadOutput for Output {
    fn clock(&mut self, seat: GbQuadSeat, at: u64, incoming: bool, outgoing: bool) {
        self.wire.push((seat, at, incoming, outgoing));
    }

    fn pcm(&mut self, seat: GbQuadSeat, batch: PcmBatch<'_>) {
        let samples = &mut self.pcm[seat as usize];
        assert_eq!(batch.first, samples.len() as u64);
        samples.extend_from_slice(batch.frames);
    }

    fn picture(&mut self, seat: GbQuadSeat, boundary: GbFrameBoundary, pixels: &[u8]) {
        self.video[seat as usize].push((boundary.at, top_state::xxh64(0, pixels)));
    }
}

impl Output {
    fn bytes(&self, seat: GbQuadSeat, from: u64) -> Vec<(u64, u8, u8)> {
        let edges: Vec<_> = self
            .wire
            .iter()
            .filter(|(id, at, _, _)| *id == seat && *at >= from)
            .collect();
        edges
            .chunks_exact(8)
            .map(|edges| {
                let at = edges[0].1;
                let (mut incoming, mut outgoing) = (0, 0);
                for (i, &&(_, tick, rx, tx)) in edges.iter().enumerate() {
                    assert_eq!(tick, at + i as u64 * DMG07_BIT_TICKS);
                    incoming = incoming << 1 | u8::from(rx);
                    outgoing = outgoing << 1 | u8::from(tx);
                }
                (at, incoming, outgoing)
            })
            .collect()
    }
}

fn advance(quad: &mut System<GbQuad>, to: u64, out: &mut impl GbQuadOutput) {
    while quad.cut().edge < to {
        let expected = to.min(quad.gb_quad_next_cut().edge);
        assert!(matches!(
            quad.gb_quad_run(&mut Play, Time::gb(to), out),
            RunOutcome::Reached(cut) if cut == Time::gb(expected)
        ));
    }
}

fn snapshot(quad: &System<GbQuad>) -> Vec<u8> {
    let mut bytes = vec![0; quad.gb_quad_state_len()];
    quad.gb_quad_encode(&mut bytes, &mut quad.state_scratch())
        .unwrap();
    bytes
}

#[test]
fn timing_formula_matches_the_seven_spec_points() {
    // F-1 Race, F1 Pole Position, F-1 Hero GB '91, Top Rank Tennis,
    // Yoshi's Cookie, Wave Race / Faceball, Super R.C. Pro-Am.
    for (size, rate, byte_gap, packet_gap) in [
        (4, 0x28, 18_309, 110_490),
        (4, 0x00, 14_781, 29_194),
        (4, 0xff, 41_241, 47_667),
        (3, 0x85, 28_893, 35_319),
        (1, 0xf3, 41_241, 203_245),
        (1, 0xff, 41_241, 404_569),
        (1, 0xf4, 41_241, 220_022),
    ] {
        assert_eq!(tx_byte_gap_ticks(rate), byte_gap);
        assert_eq!(tx_packet_gap_ticks(rate, size), packet_gap);
    }
}

#[test]
fn ping_preserves_physical_player_ids_and_latches_only_seat_a_configuration() {
    let a = [0, 0x88, 0x88, 0x28, 9, 0x88, 0x88, 0, 0, 0x88, 0, 0];
    let peer = [
        0, 0x88, 0x88, 0xff, 2, 0x88, 0x88, 0xff, 1, 0x88, 0x88, 0xff,
    ];
    let second = FIRST_REPLY_PACKET + PING_BURST + 204_682 + 8 * 16_777;
    let third = second + (second - FIRST_REPLY_PACKET);
    for occupied in [
        [true, false, false, false],
        [true, false, false, true],
        [true, true, false, true],
        [true, true, true, true],
    ] {
        let mut quad = quad(occupied, [&a, &peer, &peer, &peer]);
        let mut out = Output::default();
        advance(&mut quad, third + PING_BURST, &mut out);
        let bitmap = occupied
            .into_iter()
            .enumerate()
            .fold(0, |mask, (i, present)| mask | u8::from(present) << i);
        for seat in GbQuadSeat::ALL {
            if occupied[seat as usize] {
                let id = seat as u8 + 1;
                let bytes = out.bytes(seat, FIRST_REPLY_PACKET);
                assert_eq!(bytes[0].0, FIRST_REPLY_PACKET + 1);
                assert_eq!(bytes[4].0, second + 1);
                assert_eq!(bytes[8].0, third + 1);
                assert_eq!(
                    bytes[..4].iter().map(|b| b.1).collect::<Vec<_>>(),
                    [0xfe, id, id, bitmap << 4 | id]
                );
                assert_eq!(
                    bytes[4..8].iter().map(|b| b.1).collect::<Vec<_>>(),
                    [0xfe, bitmap << 4 | id, bitmap << 4 | id, bitmap << 4 | id]
                );
                assert_eq!(bytes[1].2, 0x88);
                assert_eq!(bytes[2].2, 0x88);
                if seat == GbQuadSeat::A {
                    assert_eq!(
                        (bytes[3].2, bytes[4].2, bytes[7].2, bytes[8].2),
                        (0x28, 9, 0, 0)
                    );
                }
            } else {
                assert!(out.bytes(seat, 0).is_empty());
                assert!(quad.gb_quad_lcd(seat).is_none());
            }
        }
        assert_eq!(quad.gb_quad_hub().rate(), 0x28);
        assert_eq!(quad.gb_quad_hub().size(), 4);
        assert_eq!(quad.gb_quad_hub().presence_mask(), bitmap & !1);
    }
}

fn packet_script(seat: GbQuadSeat, fourth: u8) -> [u8; 28] {
    let mut script = [0; 28];
    script[1..3].fill(0x88);
    if seat == GbQuadSeat::A {
        script[4..9].copy_from_slice(&[2, 0xaa, 0xaa, 0xaa, fourth]);
    } else {
        script[5..7].fill(0x88);
    }
    // TX packet 0 begins at reply slot 12. Slot 12 is an ignored pad.
    script[12..15].copy_from_slice(&[0x70, 0x20 + seat as u8, 0x40 + seat as u8]);
    // TX packet 1 begins at slot 20. The restart replies begin at slot 21.
    if seat == GbQuadSeat::A {
        script[21..25].fill(0xff);
    }
    script
}

#[test]
fn start_sync_payload_pipeline_and_restart_use_full_duplex_alignment() {
    let ping_period = PING_BURST + DMG07_PING_DEFAULT_GAP_TICKS;
    let sync_start = FIRST_REPLY_PACKET + 2 * ping_period;
    let tx_gap = tx_packet_gap_ticks(0, 2);
    let tx_start = sync_start + PING_BURST + tx_gap;
    let tx_burst = 8 * DMG07_BYTE_TICKS + 7 * tx_byte_gap_ticks(0);
    let tx_period = tx_burst + tx_gap;
    for fourth in [0xaa, 0] {
        let scripts = GbQuadSeat::ALL.map(|seat| packet_script(seat, fourth));
        let mut quad = quad([true; 4], scripts.each_ref().map(|script| &script[..]));
        let mut out = Output::default();
        let restart_end = tx_start + 2 * tx_period + tx_burst;
        advance(&mut quad, restart_end + 1, &mut out);
        for seat in GbQuadSeat::ALL {
            let bytes = out.bytes(seat, sync_start);
            let observed: Vec<_> = bytes.iter().map(|byte| byte.1).collect();
            assert_eq!(
                observed,
                [
                    0xcc, 0xcc, 0xcc, 0xcc, 0, 0, 0, 0, 0, 0, 0, 0, 0x20, 0x40, 0x21, 0x41, 0x22,
                    0x42, 0x23, 0x43, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
                ]
            );
            assert_eq!(bytes[4].0, tx_start + 1);
            assert_eq!(bytes[12].0, tx_start + tx_period + 1);
            assert_eq!(bytes[20].0, tx_start + 2 * tx_period + 1);
            if seat == GbQuadSeat::A {
                assert_eq!(bytes[0].2, fourth);
            }
        }
        assert_eq!(quad.gb_quad_hub().phase(), Dmg07Phase::Ping);
        assert_eq!(quad.gb_quad_hub().presence_mask(), 0);
        assert_eq!(quad.gb_quad_hub().rate(), 0);
    }
}

#[test]
fn seat_d_can_start_a_sparse_round_and_emit_four_restart_bytes() {
    let a = [0, 0x88, 0x88, 0, 0, 0x88, 0x88, 0];
    let d = [
        0, 0x88, 0x88, 0, 0, 0xaa, 0xaa, 0xaa, 0xaa, 0, 0, 0, 0, 0xff, 0xff, 0xff,
    ];
    let mut quad = quad([true, false, false, true], [&a, &[], &[], &d]);
    let ping_period = PING_BURST + DMG07_PING_DEFAULT_GAP_TICKS;
    let sync_start = FIRST_REPLY_PACKET + 2 * ping_period;
    let tx_gap = tx_packet_gap_ticks(0, 1);
    let tx_start = sync_start + PING_BURST + tx_gap;
    let tx_burst = 4 * DMG07_BYTE_TICKS + 3 * tx_byte_gap_ticks(0);
    let restart = tx_start + tx_burst + tx_gap;
    let mut out = Output::default();
    advance(&mut quad, restart + tx_burst + 1, &mut out);
    assert_eq!(
        out.bytes(GbQuadSeat::A, sync_start)
            .into_iter()
            .map(|(_, rx, _)| rx)
            .collect::<Vec<_>>(),
        [0xcc, 0xcc, 0xcc, 0xcc, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff],
    );
    assert_eq!(quad.gb_quad_hub().phase(), Dmg07Phase::Ping);
}

#[test]
fn hotplug_and_exclusive_cuts_preserve_causality_and_state() {
    let occupied = [true, false, false, true];
    let reply = [0, 0x88, 0x88, 0x28, 2, 0x88, 0x88, 0];
    let make = || quad(occupied, [&reply, &[], &[], &reply]);
    let mut full = make();
    let mut split = make();
    let mut full_out = Output::default();
    let mut split_out = Output::default();
    let end = FIRST_REPLY_PACKET + PING_BURST + 5_000;
    advance(&mut full, end, &mut full_out);
    for cut in [
        1,
        2,
        3,
        269,
        2_143,
        40_001,
        100_001,
        QUAD_DELIVERY_TICKS,
        FIRST_REPLY_PACKET + 1,
        end,
    ] {
        advance(&mut split, cut, &mut split_out);
        if cut == 1 {
            assert!(split_out.wire.is_empty());
        } else if cut == 2 {
            assert_eq!(
                split_out.wire,
                [
                    (GbQuadSeat::A, 1, true, false),
                    (GbQuadSeat::D, 1, true, false),
                ]
            );
        }
        let bytes = snapshot(&split);
        let mut resumed = make();
        resumed
            .gb_quad_decode(&bytes, &mut resumed.state_scratch())
            .unwrap();
        assert_eq!(snapshot(&resumed), bytes);
        split = resumed;
    }
    assert_eq!(full_out, split_out);
    assert_eq!(snapshot(&full), snapshot(&split));
    assert_eq!(
        full.gb_quad_pcm_positions()[0],
        full.gb_quad_pcm_positions()[3]
    );

    full.gb_quad_set_cable(GbQuadSeat::A, false).unwrap();
    let edge_count = full_out.wire.len();
    advance(&mut full, end + 100_000, &mut full_out);
    assert_eq!(full_out.wire.len(), edge_count);
    assert!(!full.gb_quad_hub().powered());
    assert!(full.gb_quad_hub().attached(GbQuadSeat::D));
    assert_eq!(
        (full.gb_quad_hub().rate(), full.gb_quad_hub().size()),
        (0, 1)
    );
    full.gb_quad_set_cable(GbQuadSeat::A, true).unwrap();
    advance(&mut full, end + 100_002, &mut full_out);
    assert!(full.gb_quad_hub().powered());
    assert_eq!(full_out.wire[edge_count].1, end + 100_001);
}

#[test]
fn snapshot_validates_occupancy_and_checksum_before_committing() {
    const HUB_PHASE: usize = 6 + (4 + 2 + 4 + 4 + 8 + 16 + 9) + 3;
    let mut source = quad([true, true, false, false], [&[]; 4]);
    advance(&mut source, 270, &mut ());
    let bytes = snapshot(&source);
    assert_eq!(&bytes[..6], b"GB4P\x00\x01");

    let mut other = quad([true, false, true, false], [&[]; 4]);
    let prior = snapshot(&other);
    assert!(
        other
            .gb_quad_decode(&bytes, &mut other.state_scratch())
            .is_err()
    );
    assert_eq!(snapshot(&other), prior);

    let mut corrupt = bytes.clone();
    corrupt[100] ^= 0x80;
    assert!(
        source
            .gb_quad_decode(&corrupt, &mut source.state_scratch())
            .is_err()
    );
    assert_eq!(snapshot(&source), bytes);

    // Error after the envelope has passed: GB4P magic, followed by the
    // positional header, then the hub's powered, attached, presence and phase.
    let mut bad_phase = bytes.clone();
    bad_phase[HUB_PHASE] = u8::MAX;
    let trailer = bad_phase.len() - 8;
    let checksum = top_state::xxh64(0, &bad_phase[..trailer]).to_be_bytes();
    bad_phase[trailer..].copy_from_slice(&checksum);
    assert!(
        source
            .gb_quad_decode(&bad_phase, &mut source.state_scratch())
            .is_err()
    );
    assert_eq!(snapshot(&source), bytes);
}

#[test]
fn four_player_topology_is_reserved_exclusively_for_quad() {
    let options = GbPairOptions {
        serial: SerialTopology::FourPlayerAdapter,
        ..GbPairOptions::default()
    };
    assert!(
        System::<GbPair>::gb_pair_from_seats(
            [seat(&[], false), seat(&[], false)],
            options,
            NonZeroU64::MIN
        )
        .is_err()
    );
}
