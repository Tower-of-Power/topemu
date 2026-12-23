// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use core::num::NonZeroU64;
use top_core::gba::{
    GbaEntry, GbaFirmwareSource, KeyMask, SioPins, Size,
    cart::{Overrides, SaveHardware},
    link::GbaLinkTopology,
    resolve_gba_firmware,
};

use super::*;
use crate::gba::{
    GbaFirmware, GbaGamePak,
    link::{
        GbaLinkSeatBoot,
        tests::{boot, on_large_stack},
    },
};

const SIODATA8: u32 = 0x0400_012a;
const KEYS: u32 = 0x0400_0130;
const STARTUP: u64 = 74_928_750;

fn link_program(tag: u8, parent: bool) -> GbaLinkSeatBoot {
    let instructions = [
        0xe59f_0010, // ldr r0, =serial
        0xe59f_1010, // ldr r1, =word
        0xe1c0_10ba, // strh r1, [r0, #10]
        0xe59f_100c, // ldr r1, =control
        0xe1c0_10b8, // strh r1, [r0, #8]
        0xeaff_fffe, // b .
        0x0400_0120,
        u32::from(tag),
        0x4080 | u32::from(parent),
    ];
    let rom = instructions
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let mut seat = boot(tag);
    seat.pak = Some(
        GbaGamePak::resolve(
            rom,
            Overrides {
                save: Some(SaveHardware::Sram32K),
                rtc: Some(true),
                ..Overrides::default()
            },
            None,
        )
        .unwrap(),
    );
    seat
}

fn session(instance: u64, tags: [u8; 2]) -> GbaLinkSession {
    GbaLinkSession::launch(
        NonZeroU64::new(instance).unwrap(),
        GbaLinkTopology::Crossed,
        vec![link_program(tags[0], true), link_program(tags[1], false)],
    )
    .unwrap()
}

fn peer(instance: u64) -> GbaLinkNetplay {
    let mut session = session(instance, [5, 9]);
    let identity = session.netplay_identity().unwrap();
    GbaLinkNetplay::new(session, &identity, GbaNetplayPolicy::default()).unwrap()
}

fn keys(seat: u8, mask: u16) -> GbaLinkNetplayInput {
    GbaLinkNetplayInput {
        offset: 375,
        seat: SeatId(seat),
        input: GbaInput::Keys(KeyMask::new(mask).unwrap()),
    }
}

#[test]
fn handshake_binds_version_order_topology_boot_and_cold_evidence() {
    on_large_stack(|| {
        let mut session_a = session(1, [5, 9]);
        let identity = session_a.netplay_identity().unwrap();
        assert!(matches!(
            GbaLinkNetplay::new(session(2, [9, 5]), &identity, GbaNetplayPolicy::default()),
            Err(Error::Incompatible)
        ));

        let mut child = link_program(9, false);
        let (boot, bytes) =
            resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::Intro, None).unwrap();
        child.firmware = GbaFirmware { boot, bytes };
        let mut other_boot = GbaLinkSession::launch(
            NonZeroU64::MIN,
            GbaLinkTopology::Crossed,
            vec![link_program(5, true), child],
        )
        .unwrap();
        let other_identity = other_boot.netplay_identity().unwrap();
        assert_eq!(other_identity.manifest.cold, identity.manifest.cold);
        assert_ne!(other_identity.manifest.machine, identity.manifest.machine);
        assert!(matches!(
            GbaLinkNetplay::new(other_boot, &identity, GbaNetplayPolicy::default()),
            Err(Error::Incompatible)
        ));

        let mut remote = identity.clone();
        remote.version += 1;
        assert!(matches!(
            GbaLinkNetplay::new(session(2, [5, 9]), &remote, GbaNetplayPolicy::default()),
            Err(Error::Incompatible)
        ));
        remote = identity.clone();
        remote.manifest.topology = GbaLinkTopology::Chain;
        assert!(matches!(
            GbaLinkNetplay::new(session(2, [5, 9]), &remote, GbaNetplayPolicy::default()),
            Err(Error::Incompatible)
        ));
        remote = identity.clone();
        remote.manifest.cold[1].rtc.second += 1;
        assert!(matches!(
            GbaLinkNetplay::new(session(2, [5, 9]), &remote, GbaNetplayPolicy::default()),
            Err(Error::Incompatible)
        ));
        remote = identity.clone();
        remote.manifest.cold[0].save.as_mut().unwrap()[0] ^= 1;
        assert!(matches!(
            GbaLinkNetplay::new(session(2, [5, 9]), &remote, GbaNetplayPolicy::default()),
            Err(Error::Incompatible)
        ));
    });
}

#[test]
fn distributed_sio_is_refused_at_handshake_input_and_resync() {
    on_large_stack(|| {
        let mut session_a = session(1, [5, 9]);
        let mut remote = session_a.netplay_identity().unwrap();
        remote.mode = GbaLinkNetplayMode::DistributedSio;
        assert!(matches!(
            GbaLinkNetplay::new(session_a, &remote, GbaNetplayPolicy::default()),
            Err(Error::DistributedSio)
        ));
        let mut player = peer(1);
        let pulse = GbaLinkNetplayInput {
            offset: 0,
            seat: SeatId(1),
            input: GbaInput::ExternalSio(SioPins {
                sc: false,
                si: false,
                sd: true,
                so: true,
            }),
        };
        assert_eq!(player.advance(&[pulse], true), Err(Error::DistributedSio));
        let mut snapshot = player.resync_snapshot();
        snapshot.identity.mode = GbaLinkNetplayMode::DistributedSio;
        player.request_resync();
        assert_eq!(player.install_resync(snapshot), Err(Error::DistributedSio));
        assert_eq!(player.simulated_cut().edge(), 0);
    });
}

#[test]
fn input_order_and_seat_are_checked_and_ties_preserve_list_order() {
    on_large_stack(|| {
        let mut player = peer(1);
        assert_eq!(
            player.advance(&[keys(1, 1), keys(0, 1)], true),
            Err(Error::Input(InputError::OutOfOrder))
        );
        assert_eq!(
            player.advance(&[keys(2, 1)], true),
            Err(Error::Input(InputError::WrongSeat))
        );
        assert_eq!(player.receive(1, &[]), Err(Error::InvalidSlice));
        assert_eq!(player.simulated_cut().edge(), 0);

        player.advance(&[keys(0, 1), keys(0, 2)], true).unwrap();
        assert_eq!(
            player
                .session
                .system
                .gba_link_peek(SeatId(0), KEYS, Size::Word),
            Some(0x03fd)
        );
    });
}

#[test]
fn out_of_order_authority_replays_the_pair_and_releases_output_once() {
    on_large_stack(|| {
        let mut predicted = peer(1);
        let mut actual = peer(2);
        let opening = predicted.confirmed_frontier();
        let first = [
            keys(0, 4),
            keys(1, 8),
            GbaLinkNetplayInput {
                offset: 3750,
                seat: SeatId(0),
                input: GbaInput::Reset,
            },
        ];
        let second = [keys(0, 1), keys(1, 2)];

        predicted.advance(&[], false).unwrap();
        predicted.advance(&second, false).unwrap();
        assert_eq!(predicted.simulated_cut().edge(), STARTUP + 105_336_000);
        assert_eq!(predicted.confirmed_frontier(), opening);
        assert!(predicted.take_confirmed().is_none());
        assert_eq!(
            predicted.receive(1, &second).unwrap(),
            GbaNetplayOutcome::Matched
        );
        assert_eq!(predicted.confirmed_frontier(), opening);
        assert!(predicted.take_confirmed().is_none());

        let speculative = predicted.session.save_bytes(StateContext::Netplay).unwrap();
        let bad = [
            keys(0, 1),
            GbaLinkNetplayInput {
                offset: STARTUP,
                ..keys(1, 1)
            },
        ];
        assert_eq!(predicted.receive(0, &bad), Err(Error::InvalidSlice));
        assert_eq!(
            predicted.session.save_bytes(StateContext::Netplay).unwrap(),
            speculative
        );
        assert_eq!(predicted.confirmed_frontier(), opening);
        assert!(predicted.take_confirmed().is_none());

        assert_eq!(
            predicted.receive(0, &first).unwrap(),
            GbaNetplayOutcome::RolledBack { fields: 2 },
        );
        actual.advance(&first, true).unwrap();
        assert_eq!(actual.simulated_cut().edge(), STARTUP + 3750);
        actual.advance(&second, true).unwrap();
        assert_eq!(predicted.confirmed_frontier(), actual.confirmed_frontier());
        for (seat, data, keyinput) in [(SeatId(0), 9, 0x03fe), (SeatId(1), 5, 0x03fd)] {
            assert_eq!(
                predicted
                    .session
                    .system
                    .gba_link_peek(seat, SIODATA8, Size::Word),
                Some(data)
            );
            assert_eq!(
                predicted
                    .session
                    .system
                    .gba_link_peek(seat, KEYS, Size::Word),
                Some(keyinput)
            );
        }
        for i in 0..2 {
            let expected = actual.take_confirmed().unwrap();
            let recovered = predicted.take_confirmed().unwrap();
            assert_eq!(recovered.index, i);
            assert_eq!(recovered.state_hash, expected.state_hash);
            assert_eq!(recovered.output.end, expected.output.end);
            for (seat, tag) in [5, 9].into_iter().enumerate() {
                assert_eq!(
                    recovered.output.seats[seat].audio(),
                    expected.output.seats[seat].audio()
                );
                let save = recovered.saves[seat].as_ref().unwrap();
                assert_eq!(save.key, predicted.session.seats()[seat].save_key.unwrap());
                assert_eq!(save.bytes[0], tag);
                assert_eq!(save.rtc.unwrap().second, tag);
            }
        }
        assert_eq!(
            predicted.receive(0, &first).unwrap(),
            GbaNetplayOutcome::Matched
        );
        assert!(predicted.take_confirmed().is_none());
    });
}

#[test]
fn resync_validates_the_whole_image_before_discarding_prediction() {
    on_large_stack(|| {
        let mut authority = peer(1);
        let mut follower = peer(2);
        let first = [keys(0, 8), keys(1, 4)];
        let second = [keys(1, 2)];
        authority.advance(&first, false).unwrap();
        authority.advance(&second, false).unwrap();
        assert_eq!(
            authority.receive(0, &first).unwrap(),
            GbaNetplayOutcome::Matched
        );
        let prefix = authority.resync_snapshot();
        assert_eq!(prefix.frontier.next_slice, 1);
        assert_eq!(prefix.frontier.cut.edge(), STARTUP);
        let mut verifier = peer(3);
        verifier.request_resync();
        verifier.install_resync(prefix).unwrap();
        assert_eq!(
            verifier
                .session
                .system
                .gba_link_peek(SeatId(1), KEYS, Size::Word),
            Some(0x03fb)
        );

        authority.receive(1, &second).unwrap();
        follower.advance(&first, true).unwrap();
        follower.advance(&[], false).unwrap();

        let mut altered = authority.resync_snapshot();
        altered.frontier.cut = GbaCut::new(altered.frontier.cut.edge() + 1);
        let before = follower.session.save_bytes(StateContext::Netplay).unwrap();
        let frontier = follower.confirmed_frontier();
        assert_eq!(
            follower.install_resync(authority.resync_snapshot()),
            Err(Error::Refused)
        );
        assert_eq!(
            follower.receive(0, &[keys(0, 1)]).unwrap(),
            GbaNetplayOutcome::ResyncRequired,
        );
        assert_eq!(
            follower.receive(1, &second).unwrap(),
            GbaNetplayOutcome::ResyncRequired,
        );
        assert_eq!(follower.install_resync(altered), Err(Error::InvalidSlice));
        assert_eq!(
            follower.session.save_bytes(StateContext::Netplay).unwrap(),
            before
        );
        assert_eq!(follower.confirmed_frontier(), frontier);
        assert_eq!(follower.outputs.len(), 1);
        assert_eq!(follower.pending.len(), 1);
        let mut wrong_hash = authority.resync_snapshot();
        wrong_hash.frontier.hash ^= 1;
        assert_eq!(
            follower.install_resync(wrong_hash),
            Err(Error::InvalidSlice)
        );
        assert_eq!(
            follower.session.save_bytes(StateContext::Netplay).unwrap(),
            before
        );
        let mut corrupt = authority.resync_snapshot();
        corrupt.state.truncate(corrupt.state.len() - 1);
        assert!(follower.install_resync(corrupt).is_err());
        assert_eq!(
            follower.session.save_bytes(StateContext::Netplay).unwrap(),
            before
        );

        follower
            .install_resync(authority.resync_snapshot())
            .unwrap();
        assert_eq!(
            follower.confirmed_frontier(),
            authority.confirmed_frontier()
        );
        assert_eq!(follower.simulated_cut(), authority.simulated_cut());
        assert!(follower.pending.is_empty());
        assert!(follower.take_confirmed().is_none());
        let third = [keys(0, 16)];
        follower.advance(&third, true).unwrap();
        authority.advance(&third, true).unwrap();
        assert_eq!(
            follower.confirmed_frontier(),
            authority.confirmed_frontier()
        );
    });
}

#[test]
fn four_seats_share_one_bounded_confirmation_window() {
    on_large_stack(|| {
        let mut session = GbaLinkSession::launch(
            NonZeroU64::MIN,
            GbaLinkTopology::Chain,
            (1..=4).map(boot).collect(),
        )
        .unwrap();
        let identity = session.netplay_identity().unwrap();
        let mut driver = GbaLinkNetplay::new(
            session,
            &identity,
            GbaNetplayPolicy {
                rollback_fields: 1,
                allow_resync: false,
            },
        )
        .unwrap();
        let input = [keys(0, 1), keys(1, 2), keys(2, 4), keys(3, 8)];
        driver.advance(&input, true).unwrap();
        assert_eq!(driver.advance(&[], false), Err(Error::WindowFull));
        let out = driver.take_confirmed().unwrap();
        assert_eq!(out.output.seats.len(), 4);
        for (i, save) in (0u8..).zip(&out.saves) {
            let seat = SeatId(i);
            assert_eq!(save.as_ref().unwrap().key.seat, seat);
            assert_eq!(
                driver.session.system.gba_link_peek(seat, KEYS, Size::Word),
                Some(0x03ff ^ (1 << i))
            );
        }
        driver.advance(&[], false).unwrap();
        assert_eq!(driver.advance(&[], false), Err(Error::WindowFull));
        assert!(driver.take_confirmed().is_none());

        driver.request_resync();
        assert_eq!(
            driver.install_resync(driver.resync_snapshot()),
            Err(Error::Refused)
        );
    });
}
