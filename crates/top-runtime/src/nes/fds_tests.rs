// SPDX-License-Identifier: MPL-2.0
use top_core::{Play, RunOutcome, System, Time, nes::Nes};
use top_host_api::{CoreSession, HostEvent, HostEventKind, StateContext};
use top_session::{WriteAck, nes::NesOutput};

use super::*;

const BIOS_LEN: usize = 8192;
const SIDE_LEN: usize = 65_500;
const BIOS_SHA256: [u8; 32] = [
    0xbb, 0x1a, 0xa6, 0x26, 0x4c, 0x61, 0xa8, 0x13, 0x95, 0xfb, 0x61, 0x3d, 0x0f, 0x33, 0xb4, 0x9c,
    0x39, 0xf1, 0x45, 0x1a, 0xeb, 0xa8, 0xf2, 0x45, 0x60, 0x79, 0x5e, 0xb2, 0xb8, 0x22, 0x2f, 0xa7,
];

pub(crate) fn bios() -> [u8; BIOS_LEN] {
    let mut bios = [0; BIOS_LEN];
    let writes: [(u16, u8); 16] = [
        (0x4023, 3),
        (0x4089, 0x80),
        (0x4040, 63),
        (0x4041, 47),
        (0x4042, 33),
        (0x4080, 0xa0),
        (0x4084, 0xa0),
        (0x4087, 0x80),
        (0x4088, 1),
        (0x4086, 0xff),
        (0x4087, 15),
        (0x4082, 0xff),
        (0x4083, 15),
        (0x4089, 0),
        (0x4024, 0xa5),
        (0x4025, 0x41),
    ];
    for (slot, (register, value)) in bios.chunks_exact_mut(5).zip(writes) {
        let [lo, hi] = register.to_le_bytes();
        slot.copy_from_slice(&[0xa9, value, 0x8d, lo, hi]);
    }
    bios[80..83].copy_from_slice(&[0x4c, 80, 0xe0]);
    bios[BIOS_LEN - 6..].copy_from_slice(&[0, 0xe0, 0, 0xe0, 0, 0xe0]);
    bios
}

pub(crate) fn disk() -> Vec<u8> {
    let mut image = vec![0; SIDE_LEN * 2];
    for side in image.chunks_exact_mut(SIDE_LEN) {
        side[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        side[56] = 2;
    }
    image[SIDE_LEN + 16] = 1;
    image
}

pub(crate) fn session(image: &[u8], delta: Option<&[u8]>) -> NesSession {
    build_nes_session_from_bytes(
        image,
        &NesLaunch {
            fds_bios: Some(&bios()),
            fds_bios_sha256: Some(BIOS_SHA256),
            fds_delta: delta,
            ..NesLaunch::default()
        },
    )
    .unwrap()
}

fn machine(routing: ExpansionAudioRouting) -> System<Nes> {
    let board = FdsBoard::mount_verified(Some(&bios()), BIOS_SHA256, &disk(), None, false).unwrap();
    System::nes_power_on_board_media(
        NesConfig::new(NesConsoleProfile::FamicomRf).with_expansion_routing(routing),
        NesBoard::Fds(board),
        NesBootMedia {
            patch_digests: &[],
            battery_ram: None,
            tape: None,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn audio_to(system: &mut System<Nes>, target: Time) -> NesOutput {
    let mut output = NesOutput::default();
    assert_eq!(
        system.nes_run_until_video(&mut Play, target, &mut output),
        RunOutcome::Reached(target)
    );
    output
}

#[test]
fn queued_side_selection_ejection_and_insertion_survive_file_restore() {
    let disk = disk();
    let mut original = session(&disk, None);
    assert_eq!(
        original.system().nes_config().profile,
        NesConsoleProfile::FamicomRf
    );
    assert_eq!(original.media().unwrap().image_count(), 2);
    for (tick, kind) in [
        (240, HostEventKind::DiscEjected(true)),
        (240, HostEventKind::DiscIndex(1)),
        (480, HostEventKind::DiscEjected(false)),
    ] {
        CoreSession::push_event(
            &mut original,
            HostEvent {
                at: Some(Time::nes(tick)),
                kind,
            },
        )
        .unwrap();
    }
    let file = original.save_bytes(StateContext::File).unwrap();
    let mut restored = session(&disk, None);
    restored.load_bytes(StateContext::File, &file).unwrap();
    restored.advance_to(Time::nes(241)).unwrap();
    assert!(restored.media().unwrap().ejected());
    assert_eq!(restored.media().unwrap().image_index(), 1);
    restored.advance_to(Time::nes(481)).unwrap();
    assert!(!restored.media().unwrap().ejected());
    assert_eq!(restored.media().unwrap().image_index(), 1);
}

#[test]
fn positional_restore_mid_transfer_preserves_modulated_audio_and_state_digest() {
    let mut original = machine(ExpansionAudioRouting::StockFamicomLoop);
    let mut restored = machine(ExpansionAudioRouting::StockFamicomLoop);
    let mut muted = machine(ExpansionAudioRouting::StockNesNone);
    let split = Time::nes(50_800 * 24 + 1);
    let target = Time::nes(53_000 * 24);
    let prefix = audio_to(&mut original, split);
    assert!(original.nes_fds().unwrap().write_serial() > 0);
    assert!(prefix.pcm().unwrap().1.iter().any(|frame| frame[0] != 0));
    let quiet = audio_to(&mut muted, split);
    assert!(quiet.pcm().unwrap().1.iter().all(|frame| frame[0] == 0));

    let (mut scratch, mut cache) = original.hash_tools();
    let mut positional = vec![0; original.nes_positional_len()];
    original.nes_encode(&mut positional, &mut scratch).unwrap();
    restored.nes_decode(&positional, &mut scratch).unwrap();
    let expected = audio_to(&mut original, target);
    let actual = audio_to(&mut restored, target);
    assert_eq!(expected.pcm(), actual.pcm());
    assert_eq!(
        original.state_hash(&mut scratch, &mut cache).unwrap(),
        restored.state_hash(&mut scratch, &mut cache).unwrap()
    );
}

#[test]
fn run_ahead_rollback_flush_retry_and_reopen_use_only_confirmed_delta() {
    let image = disk();
    let mut original = session(&image, None);
    let initial = original.confirmed_save().unwrap().to_vec();
    original.set_run_ahead(2).unwrap();
    original.run_frame().unwrap();
    assert_eq!(original.system().nes_fds().unwrap().write_serial(), 0);
    assert_eq!(original.confirmed_save(), Some(initial.as_slice()));
    assert!(original.take_save_write().is_none());

    original.run_frame().unwrap();
    let write = original.take_save_write().unwrap();
    assert_ne!(write.bytes(), initial.as_slice());
    assert!(original.acknowledge_save(write.id(), WriteAck::Incomplete));
    let retry = original.take_save_write().unwrap();
    assert_eq!(retry.id(), write.id());
    assert_eq!(retry.bytes(), write.bytes());
    let reopened = session(&image, Some(retry.bytes()));
    assert_eq!(reopened.confirmed_save(), Some(retry.bytes()));
    assert_eq!(
        reopened.system().nes_fds().unwrap().disk_block().bytes(),
        original.system().nes_fds().unwrap().disk_block().bytes()
    );
    let mut other_image = image;
    other_image[SIDE_LEN + 16] ^= 1;
    assert!(matches!(
        build_nes_session_from_bytes(
            &other_image,
            &NesLaunch {
                fds_bios: Some(&bios()),
                fds_bios_sha256: Some(BIOS_SHA256),
                fds_delta: Some(retry.bytes()),
                ..NesLaunch::default()
            },
        ),
        Err(NesLaunchError::Fds(FdsLoadError::InvalidDelta))
    ));
}

/// The bytes of `fds-<key>.fdsd` that players have (ADR-0070, step 1): a tag,
/// the kind of image, its SHA-256, and a checked patch. The patch is one bit for
/// each cell of 64 bytes, then the XOR of the changed cells and the disk, without
/// the zeros at its end.
#[test]
fn a_disk_save_file_put_together_by_hand_reads_back() {
    use sha2::{Digest, Sha256};

    let image = disk();
    let clean = session(&image, None);
    let base = clean.system().nes_fds().unwrap().disk_block().bytes();
    let cells = base.len().div_ceil(64);
    let mut patch = vec![0; cells.div_ceil(8)];
    patch[0] = 0b0000_0010;
    patch.extend_from_slice(&[0; 6]);
    patch.push(0x5a);
    let mut file = b"FDSD\x01\x02".to_vec();
    file.extend_from_slice(&Sha256::digest(&image));
    file.extend_from_slice(&top_session::xxh64(0, &patch).to_be_bytes());
    file.extend_from_slice(&patch);

    let reopened = session(&image, Some(&file));
    let mut expected = base.to_vec();
    expected[64 + 6] ^= 0x5a;
    let bytes = reopened.system().nes_fds().unwrap().disk_block().bytes();
    assert_eq!(bytes, expected);
    assert_eq!(reopened.confirmed_save(), Some(file.as_slice()));
}

#[test]
fn old_file_from_before_confirmed_write_detaches_reopened_disk() {
    let image = disk();
    let mut original = session(&image, None);
    let old = original.save_bytes(StateContext::File).unwrap();
    for _ in 0..2 {
        original.run_frame().unwrap();
    }
    let committed = original.take_save_write().unwrap().into_bytes();
    let mut reopened = session(&image, Some(&committed));
    reopened.load_bytes(StateContext::File, &old).unwrap();
    assert!(reopened.fds_save_detached());
    for _ in 0..2 {
        reopened.run_frame().unwrap();
    }
    assert!(reopened.take_save_write().is_none());
    assert_eq!(reopened.confirmed_save(), Some(committed.as_slice()));
}

#[test]
fn portable_and_positional_refusals_leave_the_live_disk_and_cut_intact() {
    let image = disk();
    let mut original = session(&image, None);
    let mut other_image = image;
    other_image[SIDE_LEN + 16] ^= 1;
    let mut other = session(&other_image, None);
    for _ in 0..2 {
        original.run_frame().unwrap();
    }
    let hash = original.state_hash().unwrap();
    let cut = original.cut();
    let save = original.confirmed_save().unwrap().to_vec();
    for context in [StateContext::File, StateContext::SameBinary] {
        let foreign = other.save_bytes(context).unwrap();
        let own = original.save_bytes(context).unwrap();
        assert!(original.load_bytes(context, &foreign).is_err());
        assert!(original.load_bytes(context, &own[..own.len() - 1]).is_err());
        assert_eq!(original.state_hash().unwrap(), hash);
        assert_eq!(original.cut(), cut);
        assert_eq!(original.confirmed_save(), Some(save.as_slice()));
        assert!(!original.fds_save_detached());
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One tray sequence, checked step by step."
)]
fn runtime_exposes_fds_tray_status_and_handles_eject_select_insert() {
    use crate::{Command, Event, MonotonicClock, NullAudioDevice, Runtime, RuntimeOptions};

    let image = disk();
    let (rt, _frames) = Runtime::spawn_with(
        MonotonicClock::default(),
        None,
        RuntimeOptions {
            audio_device: Box::new(NullAudioDevice::default()),
            ..RuntimeOptions::default()
        },
        move |_| {
            build_nes_session_from_bytes(
                &image,
                &NesLaunch {
                    fds_bios: Some(&bios()),
                    fds_bios_sha256: Some(BIOS_SHA256),
                    ..NesLaunch::default()
                },
            )
            .map_err(|err| std::io::Error::other(err.to_string()))
        },
    )
    .unwrap();

    let send_and_wait = |tag: u64, cmd: Command| {
        rt.send(tag, cmd).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            for event in rt.events().try_iter() {
                if let Event::Command { tag: got, result } = event
                    && got == tag
                {
                    return result;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "command {tag} timed out"
            );
            std::thread::yield_now();
        }
    };

    assert_eq!(
        rt.status().cd_tray.map(crate::CdTrayStatus::state),
        Some((false, 2, 0))
    );
    assert!(
        send_and_wait(
            1,
            Command::Input(HostEvent {
                at: None,
                kind: HostEventKind::DiscEjected(true),
            }),
        )
        .is_ok()
    );
    assert_eq!(
        rt.status().cd_tray.map(crate::CdTrayStatus::state),
        Some((true, 2, 0))
    );
    assert!(
        send_and_wait(
            2,
            Command::Input(HostEvent {
                at: None,
                kind: HostEventKind::DiscIndex(1),
            }),
        )
        .is_ok()
    );
    assert_eq!(
        rt.status().cd_tray.map(crate::CdTrayStatus::state),
        Some((true, 2, 1))
    );
    assert!(
        send_and_wait(
            3,
            Command::Input(HostEvent {
                at: None,
                kind: HostEventKind::DiscEjected(false),
            }),
        )
        .is_ok()
    );
    assert_eq!(
        rt.status().cd_tray.map(crate::CdTrayStatus::state),
        Some((false, 2, 1))
    );
    // Advancing a frame commits the queued cut events without changing tray state.
    assert!(send_and_wait(4, Command::RunField).is_ok());
    assert_eq!(
        rt.status().cd_tray.map(crate::CdTrayStatus::state),
        Some((false, 2, 1))
    );
    assert_eq!(fds_side_labels(2), vec!["Side A", "Side B"]);
    assert_eq!(
        fds_side_labels(4),
        vec![
            "Disk 1 · Side A",
            "Disk 1 · Side B",
            "Disk 2 · Side A",
            "Disk 2 · Side B",
        ]
    );
    rt.shutdown().unwrap();
}
