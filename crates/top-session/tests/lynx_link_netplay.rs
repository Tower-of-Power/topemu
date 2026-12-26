// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_core::{
    cartridge::lynx::{ResolveOptions, resolve},
    lynx::LynxConfig,
};
use top_host_api::{AudioSink, PcmBatch, StateError};
use top_session::{
    LynxInitialSaves, LynxLinkSeatBoot, LynxLinkSession, LynxNetplayError, LynxNetplayInput,
    LynxNetplayOutcome, LynxNetplaySession, LynxSeat,
};

const SEATS: [LynxSeat; 2] = [LynxSeat::A, LynxSeat::B];
const WAVE: usize = 4;
const MATCH_WAVES: u64 = 6;

fn absolute(code: &mut Vec<u8>, opcode: u8, address: u16) {
    code.push(opcode);
    code.extend_from_slice(&address.to_le_bytes());
}

fn branch_back(code: &mut Vec<u8>, opcode: u8, target: usize) {
    let displacement = i8::try_from(code.len() + 2 - target).unwrap();
    code.extend([opcode, (-displacement).to_le_bytes()[0]]);
}

/// Original BS93 program. The two seats send their changed pad levels, tagged
/// by sender so they can discard local echo. Only a received peer byte writes
/// the background palette and audio output, making both depend on the wire.
fn title(tag: u8) -> Vec<u8> {
    let mut code = vec![0x78, 0xd8]; // SEI; CLD.
    for (reg, value) in [
        (0xfd00, 126),
        (0xfd01, 0x18),
        (0xfd08, 104),
        (0xfd09, 0x1f),
        (0xfd10, 1),
        (0xfd12, 1),
        (0xfd11, 0x18),
        (0xfd8c, 0x15),
        (0xfd94, 0),
        (0xfd95, 0x20),
    ] {
        code.extend([0xa9, value]); // LDA #value.
        absolute(&mut code, 0x8d, reg);
    }
    let poll = code.len();
    absolute(&mut code, 0xad, 0xfd8c); // LDA SERCTL.
    code.extend([0x29, 0x40, 0xf0, 17]); // AND #RXRDY; BEQ pad.
    absolute(&mut code, 0xad, 0xfd8d); // LDA SERDAT.
    code.extend([0xaa, 0x29, 0xf0, 0xc9, tag, 0xf0, 7]); // TAX; skip own tag.
    code.extend([0x8a]); // TXA.
    absolute(&mut code, 0x8d, 0xfda0); // STA GREEN0.
    absolute(&mut code, 0x8d, 0xfd22); // STA AUD0 output.

    absolute(&mut code, 0xad, 0xfcb0); // LDA JOYSTICK.
    code.extend([0x29, 0x0f, 0xc5, 0x80]); // AND #$0F; CMP last_pad.
    branch_back(&mut code, 0xf0, poll);
    code.extend([0x85, 0x80, 0x09, tag]); // STA last_pad; ORA #tag.
    absolute(&mut code, 0x8d, 0xfd8d); // STA SERDAT.
    branch_back(&mut code, 0x80, poll);

    let size = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
    let mut image = vec![0x80, 8, 2, 0, size[0], size[1], b'B', b'S', b'9', b'3'];
    image.extend(code);
    image
}

fn boot(instance: u64) -> LynxLinkSession {
    let images = [title(0x20), title(0x40)];
    let carts = images
        .each_ref()
        .map(|image| resolve(image, ResolveOptions::default()).unwrap());
    let boots = carts
        .iter()
        .zip(&images)
        .map(|(cart, image)| LynxLinkSeatBoot {
            cart,
            image_sha256: Sha256::digest(image).into(),
            config: LynxConfig::default(),
            boot: None,
            initial: LynxInitialSaves::default(),
        });
    LynxLinkSession::boot(boots, LynxSeat::A, None, NonZeroU64::new(instance).unwrap()).unwrap()
}

fn input(seat: LynxSeat, field: u64) -> LynxNetplayInput {
    let phase = u8::try_from(field / 2).unwrap();
    LynxNetplayInput {
        // Only one seat changes per field, leaving the wire idle between bytes.
        buttons: if seat == LynxSeat::A {
            phase + 1
        } else if field == 0 {
            0
        } else {
            phase + 1 + u8::from(field % 2 != 0)
        },
        pause: field == 7,
        power_on: field == 0,
    }
}

#[derive(Default)]
struct Audio(usize);

impl AudioSink for Audio {
    fn push(&mut self, _: PcmBatch<'_>) {
        self.0 += 1;
    }
}

#[derive(Clone, Copy)]
struct Delivery {
    at: usize,
    receiver: usize,
    sender: LynxSeat,
    bytes: [u8; 10],
}

fn wave(hosts: &mut [LynxNetplaySession; 2], start: u64) {
    let mut in_flight = Vec::new();
    let mut audio = [Audio::default(), Audio::default()];
    let mut rollbacks = [0; 2];
    let mut last_arrival = [None; 2];
    let mut reordered = [false; 2];
    for tick in 0..=9 {
        if tick < WAVE {
            let field = start + u64::try_from(tick).unwrap();
            for (host, sender) in SEATS.into_iter().enumerate() {
                let input = input(sender, field);
                hosts[host].receive_input(sender, field, input).unwrap();
                assert_eq!(
                    hosts[host].step_field(&mut audio[host]).unwrap(),
                    Some(field)
                );
                let packet = Delivery {
                    at: tick + [[5, 0, 1, 3], [4, 0, 2, 1]][host][tick],
                    receiver: 1 - host,
                    sender,
                    bytes: input.encode(field),
                };
                if tick == 1 {
                    // Drop the original packet. Retry after more recent inputs arrive.
                    in_flight.push(Delivery {
                        at: 8 + host,
                        ..packet
                    });
                } else {
                    in_flight.push(packet);
                }
            }
        }
        if tick == WAVE {
            for (host, sink) in hosts.iter_mut().zip(&mut audio) {
                assert_eq!(host.step_field(sink).unwrap(), None);
            }
        }
        for packet in in_flight.iter().filter(|packet| packet.at == tick) {
            let (field, input) = LynxNetplayInput::decode(&packet.bytes).unwrap();
            let index = packet.receiver;
            reordered[index] |= last_arrival[index].is_some_and(|last| field < last);
            last_arrival[index] = Some(field);
            let host = &mut hosts[index];
            if matches!(
                host.receive_input(packet.sender, field, input).unwrap(),
                LynxNetplayOutcome::RolledBack { .. }
            ) {
                rollbacks[index] += 1;
            }
            assert_eq!(
                host.receive_input(packet.sender, field, input).unwrap(),
                LynxNetplayOutcome::Duplicate,
            );
        }
    }
    assert_eq!(reordered, [true; 2]);
    assert!(rollbacks.into_iter().all(|count| count > 0));
    assert!(audio.into_iter().all(|sink| sink.0 == WAVE));
}

#[test]
fn comlynx_match_survives_loss_jitter_and_reordering() {
    let [mut left, mut right] = [boot(452), boot(453)];
    let a = left.netplay_identity().unwrap();
    let b = right.netplay_identity().unwrap();
    let window = u16::try_from(WAVE).unwrap();
    let mut hosts = [
        LynxNetplaySession::new(left, &[b], window).unwrap(),
        LynxNetplaySession::new(right, &[a], window).unwrap(),
    ];
    assert_eq!(hosts[0].peer_identity(), hosts[1].peer_identity());
    hosts[1].set_audio_focus(LynxSeat::B).unwrap();
    for index in 0..MATCH_WAVES {
        let start = index * u64::try_from(WAVE).unwrap();
        wave(&mut hosts, start);
        let [a, b] = &mut hosts;
        let confirmed = start + u64::try_from(WAVE).unwrap();
        assert_eq!(a.confirmed_cut().0, confirmed);
        assert_eq!(a.confirmed_cut(), b.confirmed_cut());
        let checkpoint = a.export_resync_state().unwrap();
        assert_eq!(checkpoint, b.export_resync_state().unwrap());
        for seat in SEATS {
            let digests = a.session().digests(seat).unwrap();
            assert!(digests.raster.is_some());
            assert!(digests.aud1.is_some());
            assert_eq!(Some(digests), b.session().digests(seat));
        }
        if index == 2 {
            assert_eq!(
                b.apply_resync_state(checkpoint.0, &checkpoint.1[..16]),
                Err(LynxNetplayError::State(StateError::Incompatible)),
            );
            assert_eq!(b.export_resync_state().unwrap(), checkpoint);
            b.apply_resync_state(checkpoint.0, &checkpoint.1).unwrap();
            assert_eq!(a.confirmed_cut(), b.confirmed_cut());
        }
    }
    // Let both panels finish a picture with the last exchanged colors.
    let field = MATCH_WAVES * u64::try_from(WAVE).unwrap();
    for host in &mut hosts {
        for seat in SEATS {
            host.receive_input(seat, field, input(seat, field - 1))
                .unwrap();
        }
        assert_eq!(host.step_field(&mut Audio::default()).unwrap(), Some(field));
        assert_eq!(
            host.session().presented_rgb(LynxSeat::A, 0, 0),
            Some([0, 0xdd, 0])
        );
        assert_eq!(
            host.session().presented_rgb(LynxSeat::B, 0, 0),
            Some([0, 0xcc, 0])
        );
    }
    assert_eq!(hosts[0].confirmed_cut(), hosts[1].confirmed_cut());
}

#[test]
fn no_link_input_before_all_peers_match_the_opening() {
    let peer = boot(1).netplay_identity().unwrap();
    let mut wrong = peer.clone();
    wrong.opening_sha256[0] ^= 1;
    for peers in [vec![], vec![peer, wrong]] {
        assert!(matches!(
            LynxNetplaySession::new(boot(2), &peers, 1),
            Err(LynxNetplayError::State(StateError::Incompatible))
        ));
    }
}
