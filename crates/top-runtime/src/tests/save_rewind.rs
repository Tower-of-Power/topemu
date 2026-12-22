// SPDX-License-Identifier: MPL-2.0
use super::{Scratch, VirtualClock, native};
use crate::{Command, Event, Reply, Runtime};
use std::{
    fs, io,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use top_host_api::{HostEvent, HostEventKind, ResetKind, Time};

const TIMEOUT: Duration = Duration::from_secs(10);

fn send(runtime: &Runtime, command: Command) -> Reply {
    runtime.send(7, command).unwrap();
    let mut reply = None;
    until(|| {
        reply = runtime.events().try_iter().find_map(|event| match event {
            Event::Command { tag: 7, result } => Some(result),
            Event::RewindCaptureFailed(error) => panic!("unexpected rewind failure: {error:?}"),
            _ => None,
        });
        reply.is_some()
    });
    reply.unwrap().unwrap()
}

fn until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the selected timeline"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

fn bytes(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

fn open(path: &Path) -> (Runtime, Vec<u8>, Vec<u8>) {
    let mut before = native(None).persisted_save().to_vec();
    before[..2].copy_from_slice(&[0x13, 0x24]);
    fs::write(path, &before).unwrap();
    let (rt, _) = Runtime::spawn(VirtualClock::default(), Some(path.to_owned()), |initial| {
        Ok(native(initial))
    })
    .unwrap();
    let mut after = before.clone();
    after[0] = 0xa5;
    (rt, before, after)
}

fn start(path: &Path) -> (Runtime, Vec<u8>, Vec<u8>) {
    let (rt, before, after) = open(path);
    send(&rt, Command::RunField);
    // The regular asynchronous poll writes a changed field.
    until(|| bytes(path) == after);
    (rt, before, after)
}

fn rewind_to_start(rt: &Runtime) {
    send(rt, Command::RewindHold(true));
    until(|| rt.status().cut == Time::md(0));
    assert!(rt.status().rewinding);
    assert_eq!(rt.status().rewind_fields, 0);
}

#[test]
fn quitting_during_rewind_commits_the_restored_battery_file() {
    let scratch = Scratch::new();
    let path = scratch.0.join("game.srm");
    let (rt, before, after) = open(&path);
    send(&rt, Command::FastForward(true));
    send(&rt, Command::Resume);
    until(|| bytes(&path) == after);
    rewind_to_start(&rt);
    assert!(!rt.status().paused);
    assert_eq!(bytes(&path), after);
    rt.shutdown().unwrap();
    assert_eq!(bytes(&path), before);
}

#[test]
fn game_switch_commits_the_restored_battery_file_even_when_already_paused() {
    let scratch = Scratch::new();
    let path = scratch.0.join("game.srm");
    let (rt, before, after) = start(&path);
    rewind_to_start(&rt);
    assert_eq!(bytes(&path), after);
    assert!(!rt.hold().unwrap().recv_timeout(TIMEOUT).unwrap().unwrap());
    assert!(!rt.status().rewinding);
    assert_eq!(bytes(&path), before);
    rt.shutdown().unwrap();
}

#[test]
fn leaving_rewind_makes_the_restored_battery_file_eligible_for_periodic_save() {
    for exit in [
        Command::RewindHold(false),
        Command::Pause,
        Command::UserPause,
        Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        }),
        Command::SetIntegrityMode(true),
    ] {
        let scratch = Scratch::new();
        let path = scratch.0.join("game.srm");
        let (rt, before, after) = start(&path);
        rewind_to_start(&rt);
        // Fast-forward changes pacing without ending the hold or offering a save.
        for enabled in [true, false] {
            send(&rt, Command::FastForward(enabled));
            let refusal = rt
                .commit_save()
                .unwrap()
                .recv_timeout(TIMEOUT)
                .unwrap()
                .unwrap_err();
            assert_eq!(refusal.kind(), io::ErrorKind::WouldBlock);
            assert!(rt.status().rewinding);
            assert_eq!(rt.status().cut, Time::md(0));
            assert_eq!(bytes(&path), after);
        }
        assert!(
            !rt.events()
                .try_iter()
                .any(|e| matches!(e, Event::RewindCaptureFailed(_)))
        );
        send(&rt, exit);
        assert!(!rt.status().rewinding);
        assert!(rt.status().paused);
        assert_eq!(rt.status().cut, Time::md(0));
        until(|| bytes(&path) == before);
        rt.shutdown().unwrap();
    }
}

#[test]
fn slot_load_undo_and_single_field_rewind_update_the_battery_file_without_a_run() {
    let scratch = Scratch::new();
    let other_path = scratch.0.join("other.srm");
    let path = scratch.0.join("game.srm");
    let mut loaded = native(None).persisted_save().to_vec();
    loaded[..2].copy_from_slice(&[0xa5, 0x42]);
    fs::write(&other_path, &loaded).unwrap();
    let (other, _) = Runtime::spawn(VirtualClock::default(), Some(other_path), |initial| {
        Ok(native(initial))
    })
    .unwrap();
    send(&other, Command::RunField);
    let Reply::State(slot) = send(
        &other,
        Command::Save {
            label: "Other timeline".into(),
        },
    ) else {
        panic!("missing slot");
    };
    other.shutdown().unwrap();

    let (rt, before, after) = start(&path);
    send(&rt, Command::Load(slot));
    until(|| bytes(&path) == loaded);
    send(&rt, Command::UndoLoad);
    until(|| bytes(&path) == after);
    rt.shutdown().unwrap();

    let (rt, _, _) = start(&path);
    send(&rt, Command::Rewind { fields: 1 });
    rt.commit_save()
        .unwrap()
        .recv_timeout(TIMEOUT)
        .unwrap()
        .unwrap();
    assert_eq!(bytes(&path), before);
    rt.shutdown().unwrap();
}

#[test]
fn holding_rewind_with_no_older_fields_stays_at_the_oldest_cut() {
    let (rt, _) =
        Runtime::spawn(VirtualClock::default(), None, |initial| Ok(native(initial))).unwrap();
    send(&rt, Command::RewindHold(true));
    assert!(rt.status().rewinding);
    assert_eq!(rt.status().cut, Time::md(0));
    send(&rt, Command::RewindHold(false));
    send(&rt, Command::RunField);
    rewind_to_start(&rt);
    send(&rt, Command::RewindHold(true));
    assert!(rt.status().rewinding);
    assert!(
        !rt.events()
            .try_iter()
            .any(|e| matches!(e, Event::RewindCaptureFailed(_)))
    );
    rt.shutdown().unwrap();
}

#[test]
fn palette_command_changes_the_saved_machine_and_rewinds_without_saving_locks() {
    use top_host_api::Probe;
    use top_session::PaletteEdit;
    let (rt, _) = Runtime::spawn(VirtualClock::default(), None, |_| Ok(native(None))).unwrap();
    send(&rt, Command::RunField);
    send(&rt, Command::RunField);
    let cut = rt.status().cut;
    let before = rt
        .inspect(|probe, _| probe.unwrap().vdp().unwrap().cram[6..8].to_vec())
        .unwrap()
        .recv_timeout(TIMEOUT)
        .unwrap();
    send(
        &rt,
        Command::Palette(PaletteEdit::Set {
            index: 3,
            word: 0xa6e,
            locked: true,
        }),
    );
    assert_eq!(rt.status().cut, cut); // An edit runs no CPU or VDP time.
    assert!(!rt.status().debug_modified); // Admission counts nothing (§6) until boundary application.
    // Live changes are coalesced until the next field is drawn.
    let queued = rt
        .inspect(|probe, _| probe.unwrap().vdp().unwrap().cram[6..8].to_vec())
        .unwrap()
        .recv_timeout(TIMEOUT)
        .unwrap();
    assert_eq!(queued, before);
    send(&rt, Command::RunField);
    assert!(rt.status().debug_modified);
    let Reply::State(bytes) = send(
        &rt,
        Command::Save {
            label: "Palette edit".into(),
        },
    ) else {
        panic!("state");
    };
    let mut restored = native(None);
    restored.load_slot(&bytes).unwrap();
    assert_eq!(
        &restored.vdp().unwrap().cram[6..8],
        &0xa6e_u16.to_be_bytes()
    );
    assert_eq!(restored.vdp_palette_locks(), [None; 64]);
    send(&rt, Command::RunField);
    send(&rt, Command::RunField);
    send(&rt, Command::Rewind { fields: 4 });
    let restored = rt
        .inspect(|probe, _| {
            let probe = probe.unwrap();
            (
                probe.vdp().unwrap().cram[6..8].to_vec(),
                probe.vdp_palette_locks(),
            )
        })
        .unwrap()
        .recv_timeout(TIMEOUT)
        .unwrap();
    assert_eq!(restored.0, before);
    assert_eq!(restored.1[3], Some(0xa6e)); // Session lock survives rewind.
    send(&rt, Command::RunField);
    let colour = rt
        .inspect(|probe, _| probe.unwrap().vdp().unwrap().cram[6..8].to_vec())
        .unwrap()
        .recv_timeout(TIMEOUT)
        .unwrap();
    assert_eq!(colour, 0xa6e_u16.to_be_bytes());
    rt.shutdown().unwrap();
}

#[test]
fn palette_capture_command_follows_native_packets_and_releases_when_closed() {
    use top_gfx::FramePacket;
    let (rt, mut frames) =
        Runtime::spawn(VirtualClock::default(), None, |_| Ok(native(None))).unwrap();
    send(&rt, Command::RunField);
    assert!(matches!(frames.take(), Some(FramePacket::Software(ref f)) if f.palette.is_none()));
    let cut = rt.status().cut;
    send(&rt, Command::CapturePalettePixels(true));
    assert_eq!(rt.status().cut, cut);
    send(&rt, Command::RunField);
    let Some(FramePacket::Software(shown)) = frames.take() else {
        panic!("native picture");
    };
    let pixels = shown.palette.as_ref().unwrap();
    let frame = shown.as_frame();
    assert_eq!(pixels.field, *frame.field.unwrap());
    assert_eq!([pixels.width, pixels.height], [frame.width, frame.height]);
    frames.recycle(shown);
    send(&rt, Command::CapturePalettePixels(false));
    assert!(
        !rt.inspect(|probe, _| probe.unwrap().palette_pixels().is_some())
            .unwrap()
            .recv_timeout(TIMEOUT)
            .unwrap()
    );
    send(&rt, Command::RunField);
    assert!(matches!(frames.take(), Some(FramePacket::Software(ref f)) if f.palette.is_none()));
    rt.shutdown().unwrap();
}

#[test]
fn ngcd_titles_share_a_card_across_restore_and_conflicting_writers() {
    use std::num::NonZeroU64;
    use top_core::{
        System,
        ngcd::{Board, CARD_LEN, Firmware, Profile, Region, SYSTEM_ROM_LEN, ZOOM_ROM_LEN},
    };
    use top_session::{NgcdSession, ngcd_card_filename};

    const PROFILE: Profile = Profile {
        board: Board::Cdz,
        region: Region::Japan,
    };
    let scratch = Scratch::new();
    let path = scratch.0.join(ngcd_card_filename(PROFILE));
    assert_eq!(path.file_name().unwrap(), "ngcd-cdz-jp.srm");
    let open = |address: u16, marker: u16, expected: [u8; 2]| {
        Runtime::spawn_ngcd(
            VirtualClock::default(),
            &scratch.0,
            PROFILE,
            crate::RuntimeOptions::default(),
            move |initial| {
                assert_eq!(
                    initial.map_or([0; 2], |card| card[..2].try_into().unwrap()),
                    expected
                );
                let mut rom = vec![0; SYSTEM_ROM_LEN];
                rom[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
                // move.b #marker,$800000+address; stop #$2700
                let code = [0x13fc, marker, 0x0080, address, 0x4e72, 0x2700];
                for (dst, word) in rom[0x100..].chunks_exact_mut(2).zip(code) {
                    dst.copy_from_slice(&word.to_be_bytes());
                }
                let firmware =
                    Firmware::from_normalized(rom.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
                let system =
                    System::ngcd_boot(PROFILE, firmware, initial, NonZeroU64::MIN).unwrap();
                Ok(NgcdSession::from_ngcd_system(system))
            },
        )
        .map(|(runtime, _)| runtime)
    };
    let flush = |runtime: &Runtime| {
        runtime
            .commit_save()
            .unwrap()
            .recv_timeout(TIMEOUT)
            .unwrap()
            .unwrap();
    };

    let game_a = open(1, 0x11, [0, 0]).unwrap();
    send(&game_a, Command::RunField);
    let Reply::State(old_a) = send(
        &game_a,
        Command::Save {
            label: "Title A".into(),
        },
    ) else {
        panic!("missing native NGCD File");
    };
    game_a.shutdown().unwrap();
    assert_eq!(bytes(&path)[..2], [0x11, 0]);

    let stale = open(1, 0x33, [0x11, 0]).unwrap();
    let game_b = open(3, 0x22, [0x11, 0]).unwrap();
    send(&game_b, Command::RunField);
    game_b.shutdown().unwrap();
    let primary = bytes(&path);
    assert_eq!(primary.len(), CARD_LEN);
    assert_eq!(primary[..2], [0x11, 0x22]);

    send(&stale, Command::RunField);
    flush(&stale);
    stale.shutdown().unwrap();
    assert_eq!(bytes(&path), primary);

    let reopened_a = open(1, 0x11, [0x11, 0x22]).unwrap();
    send(&reopened_a, Command::RunField);
    let Reply::State(current_a) = send(
        &reopened_a,
        Command::Save {
            label: "Shared".into(),
        },
    ) else {
        panic!("missing native NGCD File");
    };
    send(&reopened_a, Command::Load(old_a));
    send(&reopened_a, Command::RunField);
    flush(&reopened_a);
    assert_eq!(bytes(&path), primary);
    send(&reopened_a, Command::Load(current_a));
    send(&reopened_a, Command::RunField);
    reopened_a.shutdown().unwrap();
    assert_eq!(bytes(&path), primary);

    fs::write(&path, [1; 7]).unwrap();
    let err = open(1, 0x11, [0, 0])
        .err()
        .expect("invalid card must be rejected before boot");
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert_eq!(bytes(&path), [1; 7]);
}

#[test]
fn pce_bram_survives_old_states_and_competing_writers() {
    use std::num::NonZeroU64;
    use top_core::pce::{PceAccessories, PceProfile};
    use top_host_api::{Effect, EffectKind, MessageLevel};
    use top_session::PceSession;

    let scratch = Scratch::new();
    let path = scratch.0.join("pce-bram-pce-tennokoe2-jp.srm");
    let open = |offset, marker| {
        Runtime::spawn_pce_with_saves(
            VirtualClock::default(),
            scratch.0.clone(),
            crate::RuntimeOptions::default(),
            move || {
                let mut rom = vec![0; 8192];
                let code = [
                    0xa9, 0xff, 0x53, 0x04, // Map I/O at 4000.
                    0xa9, 0xf7, 0x53, 0x08, // Map F7 at 6000.
                    0xa9, 0x80, 0x8d, 7, 0x58, // Open the gate.
                    0xa9, marker, 0x8d, offset, 0x60, 0x80, 0xfe,
                ];
                rom[..code.len()].copy_from_slice(&code);
                rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
                Ok(PceSession::boot_with_accessories(
                    PceProfile::default(),
                    &rom,
                    PceAccessories {
                        tennokoe2: true,
                        memory_base: false,
                    },
                    NonZeroU64::MIN,
                )
                .unwrap())
            },
        )
        .map(|(runtime, _)| runtime)
    };
    let flush = |runtime: &Runtime| {
        runtime
            .commit_save()
            .unwrap()
            .recv_timeout(TIMEOUT)
            .unwrap()
            .unwrap();
    };

    let notified = |runtime: &Runtime, command| {
        runtime.send(19, command).unwrap();
        let mut completed = false;
        let mut notified = false;
        until(|| {
            for event in runtime.events().try_iter() {
                match event {
                    Event::Command { tag: 19, result } => {
                        result.unwrap();
                        completed = true;
                    }
                    Event::Effect(Effect {
                        kind: EffectKind::Message(message),
                        ..
                    }) => {
                        assert_eq!(message.level, MessageLevel::Warn);
                        assert!(message.text.contains("Backup RAM"));
                        notified = true;
                    }
                    _ => {}
                }
            }
            completed && notified
        });
    };

    let game_a = open(0x10, 0xa1).unwrap();
    send(&game_a, Command::RunField);
    let Reply::State(old_a) = send(&game_a, Command::Save { label: "A".into() }) else {
        panic!("missing PCE File state");
    };
    flush(&game_a);
    game_a.shutdown().unwrap();
    assert_eq!(bytes(&path)[0x10..0x12], [0xa1, 0]);

    let stale = open(0x10, 0xe7).unwrap();
    let restore_racer = open(0x10, 0xa1).unwrap();
    let game_b = open(0x11, 0xb2).unwrap();
    send(&game_b, Command::RunField);
    flush(&game_b);
    game_b.shutdown().unwrap();
    let primary = bytes(&path);
    let generation_path = path.with_extension("srm.generation");
    let generation = bytes(&generation_path);
    assert_eq!(primary[0x10..0x12], [0xa1, 0xb2]);
    notified(&stale, Command::RunField);
    notified(&restore_racer, Command::Load(old_a.clone()));
    restore_racer.shutdown().unwrap();
    stale.shutdown().unwrap();
    assert_eq!(bytes(&path), primary);
    assert_eq!(bytes(&generation_path), generation);

    let reopened_a = open(0x10, 0xa1).unwrap();
    send(&reopened_a, Command::Load(old_a));
    send(&reopened_a, Command::RunField);
    flush(&reopened_a);
    reopened_a.shutdown().unwrap();
    assert_eq!(bytes(&path), primary);
    assert_eq!(bytes(&generation_path), generation);

    fs::write(&path, [1; 7]).unwrap();
    assert_eq!(
        open(0x10, 0xa1).err().unwrap().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(bytes(&path), [1; 7]);
}
