// SPDX-License-Identifier: MPL-2.0

extern crate std;

use alloc::vec;
use top_core::gba::{
    GbaEntry, GbaFirmwareSource, KeyMask, Size,
    cart::{Overrides, SaveHardware},
    resolve_gba_firmware,
};
use top_host_api::{
    StateContext,
    clock::{CivilTime, ClockAct},
};

use super::*;

const STARTUP: u64 = 74_928_750;
const FIELD: u64 = 105_336_000;
const KEYS: u32 = 0x0400_0130;

/// The canonical state holds four seats by value, and unoptimized builds copy
/// it through several frames. The runtime's core thread has the same stack.
pub(super) fn on_large_stack(test: fn()) {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

pub(super) fn boot(tag: u8) -> GbaLinkSeatBoot {
    let (boot, bytes) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
    // ARM B . followed by a byte distinguishing the synthetic cartridge.
    let rom = vec![0xfe, 0xff, 0xff, 0xea, tag, 0].into_boxed_slice();
    let pak = GbaGamePak::resolve(
        rom,
        Overrides {
            save: Some(SaveHardware::Sram32K),
            rtc: Some(true),
            ..Overrides::default()
        },
        None,
    )
    .unwrap();
    GbaLinkSeatBoot {
        console: GbaConsole::Agb001,
        firmware: GbaFirmware { boot, bytes },
        pak: Some(pak),
        cold: GbaCartInputs {
            save: Some(vec![tag; 32768].into_boxed_slice()),
            rtc: RtcSeed {
                second: tag,
                ..RtcSeed::default()
            },
        },
    }
}

fn launch(tags: &[u8]) -> GbaLinkSession {
    GbaLinkSession::launch(
        NonZeroU64::MIN,
        if tags.len() == 2 {
            GbaLinkTopology::Crossed
        } else {
            GbaLinkTopology::Chain
        },
        tags.iter().copied().map(boot).collect(),
    )
    .unwrap()
}

fn keys(bits: u16) -> GbaInput {
    GbaInput::Keys(KeyMask::new(bits).unwrap())
}

#[test]
fn anchor_closes_at_the_slice_and_secondary_picture_is_delivered_on_the_next_slice() {
    on_large_stack(|| {
        let mut system = launch(&[5, 5]);
        assert!(system.confirmed_save(SeatId(0)).is_none());
        let first = system.run_slice().unwrap().unwrap();
        assert_eq!(first.end.edge(), STARTUP);
        assert_eq!(first.seats[0].pictures.len(), 1);
        let anchor = first.seats[0].pictures[0].frame();
        assert_eq!(anchor.field.unwrap().end.edge, STARTUP);
        assert!(anchor.field.unwrap().complete);
        assert!(first.seats[1].pictures.is_empty());
        assert_eq!(first.seats[0].audio().unwrap().first, 0);
        assert_eq!(first.seats[1].audio().unwrap().frames.len(), 571);
        let save_a = system.confirmed_save(SeatId(0)).unwrap();
        let save_b = system.confirmed_save(SeatId(1)).unwrap();
        assert_eq!(save_a.key.media_sha256, save_b.key.media_sha256);
        assert_ne!(save_a.key.filename(), save_b.key.filename());
        assert_ne!(save_a.key.rtc_filename(), save_b.key.rtc_filename());
        assert_eq!(save_b.bytes[0], 5);
        assert_eq!(save_b.rtc.unwrap().second, 5);
        let second = system.run_slice().unwrap().unwrap();
        assert_eq!(second.end.edge(), STARTUP + FIELD);
        assert_eq!(second.seats[1].pictures.len(), 1);
        let peer = second.seats[1].pictures[0].frame();
        assert_eq!(peer.field.unwrap().end.edge, STARTUP);
        assert!(peer.field.unwrap().complete);
        assert_eq!(second.seats[1].audio().unwrap().first, 571);
    });
}

#[test]
fn rewind_restores_the_pending_picture_and_both_seats() {
    on_large_stack(|| {
        let mut system = launch(&[7, 9]);
        assert!(system.configure_rewind(8 * 1024 * 1024, 3));
        system.run_slice().unwrap().unwrap();
        assert!(system.capture_rewind().unwrap().is_some());
        let exclusive = system.cut();
        let mut checkpoint = system.checkpoint().unwrap();
        let file = system.save_bytes(StateContext::File).unwrap();
        system.push_input(SeatId(1), exclusive, keys(2)).unwrap();
        system.run_slice().unwrap().unwrap();
        assert!(system.capture_rewind().unwrap().is_some());
        assert_eq!(
            system.system.gba_link_peek(SeatId(1), KEYS, Size::Word),
            Some(0x03fd)
        );
        assert_ne!(system.cut(), exclusive);

        system.rewind(1).unwrap();
        assert_eq!(system.cut(), exclusive);
        assert!(system.video(SeatId(1)).is_none());
        assert!(system.take_save_notice().is_none());
        assert_eq!(system.confirmed_save(SeatId(1)).unwrap().bytes[0], 9);
        assert_eq!(
            system.system.gba_link_peek(SeatId(1), KEYS, Size::Word),
            Some(0x03ff)
        );
        let out = system.run_slice().unwrap().unwrap();
        let peer = out.seats[1].pictures[0].frame();
        assert_eq!(peer.field.unwrap().end.edge, STARTUP);
        assert!(peer.field.unwrap().complete);

        system.restore_checkpoint(&mut checkpoint).unwrap();
        assert_eq!(system.cut(), exclusive);
        assert!(system.video(SeatId(0)).unwrap().field.unwrap().complete);
        let mut swapped = launch(&[9, 7]);
        assert_eq!(
            swapped.load_bytes(StateContext::File, &file),
            Err(StateError::Incompatible)
        );
        assert_eq!(swapped.cut().edge(), 0);
        assert!(
            system
                .load_bytes(StateContext::File, &file[..file.len() - 1])
                .is_err()
        );
        assert!(system.video(SeatId(0)).is_some());
        system.load_bytes(StateContext::File, &file).unwrap();
        assert!(system.video(SeatId(0)).is_none());
    });
}

#[test]
fn movie_admits_ordered_seat_inputs_and_keeps_cold_evidence() {
    on_large_stack(|| {
        let mut system = launch(&[1, 2]);
        system.start_recording().unwrap();
        system
            .push_input(SeatId(1), GbaCut::new(1), keys(4))
            .unwrap();
        system
            .push_input(SeatId(0), GbaCut::new(1), keys(8))
            .unwrap();
        system.run_slice().unwrap().unwrap();
        system
            .push_input(SeatId(1), GbaCut::new(STARTUP + 1), keys(1))
            .unwrap();
        let movie = system.finish_recording().unwrap();
        let bytes = movie.encode().unwrap();
        assert_eq!(GbaLinkMovie::decode(&bytes).unwrap(), movie);
        assert!(GbaLinkMovie::decode(&bytes[..bytes.len() - 1]).is_err());

        let mut swapped = launch(&[2, 1]);
        assert_eq!(
            swapped.start_playback(movie.clone()),
            Err(GbaLinkSessionError::IncompatibleMovie)
        );
        let mut session = launch(&[1, 2]);
        session.start_playback(movie).unwrap();
        session.run_slice().unwrap().unwrap();
        assert_eq!(session.cut().edge(), STARTUP);
        assert_eq!(
            session.system.gba_link_peek(SeatId(0), KEYS, Size::Word),
            Some(0x03f7)
        );
        assert_eq!(
            session.system.gba_link_peek(SeatId(1), KEYS, Size::Word),
            Some(0x03fb)
        );
        assert!(session.run_slice().unwrap().is_none());
        assert!(session.playback_finished());
        assert_eq!(session.system.gba_link_last_input_seq(SeatId(1)), Some(1));
        session.stop_playback();
        assert!(session.confirmed_save(SeatId(1)).is_none());
    });
}

#[test]
fn refused_movie_admissions_leave_the_whole_slice_unpublished() {
    on_large_stack(|| {
        let mut system = launch(&[1, 2]);
        let admission = GbaCut::new(1_000);
        let movie = GbaLinkMovie {
            manifest: system.movie_manifest(),
            end: GbaCut::new(STARTUP),
            events: (0..65)
                .map(|seq| GbaLinkMovieEvent {
                    admitted_at: admission,
                    mutation: GbaLinkMutation::Input(GbaInputEvent {
                        at: admission,
                        seat: SeatId(1),
                        seq,
                        input: keys(1),
                    }),
                })
                .collect(),
        };
        system.start_playback(movie).unwrap();
        let before = system.save_bytes(StateContext::SameBinary).unwrap();
        assert!(matches!(
            system.run_slice(),
            Err(GbaLinkSessionError::Input(InputError::QueueFull))
        ));
        assert_eq!(system.cut().edge(), 0);
        assert!(system.confirmed_output().is_none());
        assert_eq!(system.save_bytes(StateContext::SameBinary).unwrap(), before);
    });
}

#[test]
fn a_clock_change_belongs_to_one_console_and_replays() {
    on_large_stack(|| {
        let date = CivilTime::new(1_709_211_909).unwrap();
        let mut system = launch(&[1, 2]);
        system.start_recording().unwrap();
        system.run_slice().unwrap().unwrap();
        let other = system.system.gba_link_rtc(SeatId(0));
        system.change_clock(SeatId(1), ClockAct::Set(date)).unwrap();
        assert_eq!(
            system.system.gba_link_rtc(SeatId(1)),
            Some(RtcSeed::from_civil(date))
        );
        assert_eq!(system.system.gba_link_rtc(SeatId(0)), other);
        assert_eq!(
            system.change_clock(SeatId(2), ClockAct::Advance(1)),
            Err(EventError::Unsupported)
        );
        system.run_slice().unwrap().unwrap();
        let movie = system.finish_recording().unwrap();
        assert_eq!(movie.events.len(), 1);
        let movie = GbaLinkMovie::decode(&movie.encode().unwrap()).unwrap();

        let mut replay = launch(&[1, 2]);
        replay.start_playback(movie).unwrap();
        assert_eq!(
            replay.change_clock(SeatId(1), ClockAct::Advance(1)),
            Err(EventError::Refused)
        );
        while !replay.playback_finished() {
            replay.run_slice().unwrap().unwrap();
        }
        assert_eq!(
            replay.save_bytes(StateContext::File).unwrap(),
            system.save_bytes(StateContext::File).unwrap()
        );
    });
}

#[test]
fn a_movie_of_the_first_version_still_decodes() {
    on_large_stack(|| {
        let input = GbaInputEvent {
            at: GbaCut::new(1_000),
            seat: SeatId(1),
            seq: 1,
            input: keys(1),
        };
        let movie = GbaLinkMovie {
            manifest: launch(&[1, 2]).movie_manifest(),
            end: GbaCut::new(STARTUP),
            events: vec![GbaLinkMovieEvent {
                admitted_at: input.at,
                mutation: GbaLinkMutation::Input(input),
            }],
        };
        let mut bytes = movie.encode().unwrap();
        // The last event is a cut, its tag, a cut, a seat, a sequence number
        // and a record. The first version had no tag.
        let tag = bytes.len() - input.input.to_record().len() - 18;
        assert_eq!(bytes.remove(tag), 0);
        assert_eq!(
            GbaLinkMovie::decode(&bytes),
            Err(GbaLinkSessionError::InvalidMovie)
        );
        bytes[7] = 1;
        assert_eq!(GbaLinkMovie::decode(&bytes), Ok(movie));
        bytes[7] = 3;
        assert_eq!(
            GbaLinkMovie::decode(&bytes),
            Err(GbaLinkSessionError::IncompatibleMovie)
        );
    });
}

#[test]
fn rewind_replaces_the_battery_image_and_keeps_saving_without_a_notice() {
    use super::super::saves::{GbaSaveKey, GbaSaves};
    use crate::WriteAck;

    on_large_stack(|| {
        let program = [
            0xe59f_0014, // LDR r0, =KEYINPUT
            0xe59f_1014, // LDR r1, =SRAM
            0xe1d0_20b0, // poll: LDRH r2, [r0]
            0xe202_2003, // AND r2, r2, #3
            0xe352_0003, // CMP r2, #3
            0x15c1_2000, // STRBNE r2, [r1]
            0xeaff_fffa, // B poll
            KEYS,
            0x0e00_0000,
        ];
        let rom: alloc::boxed::Box<[u8]> =
            program.iter().flat_map(|word| word.to_le_bytes()).collect();
        let make_seat = |tag: u8| {
            let (boot, bytes) =
                resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
            let pak = GbaGamePak::resolve(
                rom.clone(),
                Overrides {
                    save: Some(SaveHardware::Sram32K),
                    ..Overrides::default()
                },
                None,
            )
            .unwrap();
            GbaLinkSeatBoot {
                console: GbaConsole::Agb001,
                firmware: GbaFirmware { boot, bytes },
                pak: Some(pak),
                cold: GbaCartInputs {
                    save: Some(vec![tag; 32768].into_boxed_slice()),
                    rtc: RtcSeed::default(),
                },
            }
        };
        let mut system = GbaLinkSession::launch(
            NonZeroU64::MIN,
            GbaLinkTopology::Crossed,
            vec![make_seat(0x37), make_seat(0x48)],
        )
        .unwrap();
        assert!(system.configure_rewind(8 * 1024 * 1024, 4));
        system.run_slice().unwrap().unwrap();
        assert!(system.capture_rewind().unwrap().is_some());
        let initial = system.confirmed_save(SeatId(0)).unwrap().bytes.to_vec();
        let mut battery = initial.clone();
        let mut saves = GbaSaves::open(
            GbaSaveKey {
                media_sha256: [0; 32],
                hardware: SaveHardware::Sram32K,
                seat: SeatId(0),
            },
            Some(&initial),
        )
        .unwrap();
        let mut publish = |session: &GbaLinkSession, battery: &mut Vec<u8>| {
            saves
                .confirm(session.confirmed_save(SeatId(0)).unwrap().bytes)
                .unwrap();
            let (write, base) = saves.offer_with_base().unwrap();
            let mut image = base.to_vec();
            for page in write.pages() {
                image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
            }
            *battery = image;
            let id = write.id();
            assert!(saves.acknowledge(id, WriteAck::Complete));
        };
        let state = system.save_bytes(StateContext::File).unwrap();

        system.push_input(SeatId(0), system.cut(), keys(1)).unwrap();
        system.run_slice().unwrap().unwrap();
        assert!(system.capture_rewind().unwrap().is_some());
        publish(&system, &mut battery);
        assert_eq!(battery[0], 2);

        system.rewind(1).unwrap();
        assert!(system.take_save_notice().is_none());
        publish(&system, &mut battery);
        assert_eq!(battery, initial);

        system.push_input(SeatId(0), system.cut(), keys(2)).unwrap();
        system.run_slice().unwrap().unwrap();
        publish(&system, &mut battery);
        assert_eq!(battery[0], 1);

        system.load_bytes(StateContext::File, &state).unwrap();
        assert!(system.take_save_notice().is_some());
        assert!(system.take_save_notice().is_none());
        system.push_input(SeatId(0), system.cut(), keys(1)).unwrap();
        system.run_slice().unwrap().unwrap();
        assert!(system.confirmed_save(SeatId(0)).is_none());
        assert_eq!(battery[0], 1);
    });
}

#[test]
fn rfu_session_movie_and_file_require_the_same_pair() {
    on_large_stack(|| {
        let wireless = || {
            GbaLinkSession::launch(
                NonZeroU64::MIN,
                GbaLinkTopology::Wireless,
                vec![boot(1), boot(2)],
            )
            .unwrap()
        };
        let mut session = wireless();
        session.start_recording().unwrap();
        session
            .push_input(SeatId(1), GbaCut::new(3750), GbaInput::Reset)
            .unwrap();
        session.run_slice().unwrap().unwrap();
        let movie = session.finish_recording().unwrap();
        let decoded = GbaLinkMovie::decode(&movie.encode().unwrap()).unwrap();
        assert_eq!(decoded, movie);
        let mut old = movie.encode().unwrap();
        old[7] = 1;
        assert_eq!(
            GbaLinkMovie::decode(&old),
            Err(GbaLinkSessionError::InvalidMovie)
        );
        let file = session.save_bytes(StateContext::File).unwrap();
        let mut replay = wireless();
        replay.start_playback(decoded.clone()).unwrap();
        replay.run_slice().unwrap().unwrap();
        assert_eq!(session.state_hash().unwrap(), replay.state_hash().unwrap());
        let mut cable = launch(&[1, 2]);
        assert_eq!(
            cable.start_playback(decoded),
            Err(GbaLinkSessionError::IncompatibleMovie)
        );
        let cable_file = cable.save_bytes(StateContext::File).unwrap();
        let cable_hash = cable.state_hash().unwrap();
        let wireless_hash = session.state_hash().unwrap();
        assert_eq!(
            cable.load_bytes(StateContext::File, &file),
            Err(StateError::Incompatible)
        );
        assert_eq!(cable.state_hash().unwrap(), cable_hash);
        assert_eq!(
            session.load_bytes(StateContext::File, &cable_file),
            Err(StateError::Incompatible)
        );
        assert_eq!(session.state_hash().unwrap(), wireless_hash);
        cable.load_bytes(StateContext::File, &cable_file).unwrap();
        session.load_bytes(StateContext::File, &file).unwrap();
        let mut invalid = movie;
        invalid.manifest.cold.push(boot(3).cold);
        assert_eq!(invalid.encode(), Err(GbaLinkSessionError::InvalidMovie));
        assert!(matches!(
            GbaLinkSession::launch(
                NonZeroU64::MIN,
                GbaLinkTopology::Wireless,
                vec![boot(1), boot(2), boot(3)],
            ),
            Err(GbaLinkSessionError::Launch(GbaLinkError::Topology))
        ));
    });
}
