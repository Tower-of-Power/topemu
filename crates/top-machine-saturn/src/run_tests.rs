// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, cuts and saved states.

use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_saturn::bus::{Access, Width};
use top_saturn::controller::switch;
use top_saturn::map::{BACKUP_RAM_BYTES, BOOT_ROM_BYTES};
use top_saturn::profile::Profile;
use top_smpc::rtc::Start;
use top_smpc::{Area, reg};
use top_state::file::{self, Compatibility, Directory, FileMachine};
use top_state::{Pod, StateError, StateHash, Stateful, Synced};
use top_time::Time;

use crate::machine::{BootRomSize, ROOM};
use crate::machine_tests::{START, nmi_count, reset_button_rom, rom, transfer_rom};
use crate::run::owner;
use crate::sound_tests::request_level;
use crate::{FirmwareError, FirmwareGroup, Launch, Model, PowerOnError, Saturn, SaturnExt};

const fn launch(rom: &[u8]) -> Launch<'_> {
    const JAPAN: Profile = Profile { area: Area::Japan };
    const FIRST: Start = START;
    Launch {
        profile: JAPAN,
        boot_rom: rom,
        start: FIRST,
        backup: None,
    }
}

fn power_on(rom: &[u8]) -> System<Saturn> {
    Saturn::power_on(launch(rom), NonZeroU64::MIN).unwrap()
}

fn run_to(system: &mut System<Saturn>, edge: u64) {
    let mut recovery = system.slot();
    let at = Time::saturn(edge);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    assert!(system.machine().now().edge >= edge);
}

fn hash(system: &mut System<Saturn>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn line(system: &System<Saturn>) -> u64 {
    system.machine().devices.time.line()
}

/// Serve the next blank and give the NMI handler a line to return.
fn sample_button(system: &mut System<Saturn>) {
    let end = system.saturn_next_field_cut().edge + line(system);
    run_to(system, end);
}

#[test]
fn both_pads_drive_the_pins_from_power_on_and_preserve_history() {
    let mut system = power_on(&reset_button_rom(false));
    let before = system.history_stamp();
    let pins = |s: &System<Saturn>| s.machine().devices.hw.smpc.state().pins;
    // Both select lines high. The L switch is open on both pads.
    assert_eq!(pins(&system), [0x1C, 0x1C]);
    system.saturn_set_pad(0, switch::L).unwrap();
    assert_eq!(pins(&system), [0x14, 0x1C]);
    system.saturn_set_pad(1, switch::L).unwrap();
    system.saturn_set_pad(0, 0).unwrap();
    assert_eq!(pins(&system), [0x1C, 0x14]);
    assert!(system.history_stamp() == before);
    let _ = system.access(&owner::KEY).begin_pass();
    assert_eq!(system.saturn_set_pad(1, 0), Err(StateError::Provisional));
    assert_eq!(system.machine().pad(1), Some(switch::L));
    assert_eq!(pins(&system), [0x1C, 0x14]);
    assert!(system.history_stamp() == before);
}

#[test]
fn the_direct_port_sees_each_switch_change_without_another_select_write() {
    let mut machine = crate::machine_tests::machine(&reset_button_rom(false));
    let byte = |offset| 0x0010_0000 + offset;
    let write = |offset| Access::write(byte(offset), Width::Byte);
    let read = Access::read(byte(reg::PDR2), Width::Byte);
    machine.devices.hw.write(write(reg::DDR2), 0x60);
    machine.devices.hw.write(write(reg::IOSEL), 2);
    for (select, button, released, held) in [
        (0x60, switch::L, 0x7C, 0x74),
        (0x20, switch::LEFT, 0x3F, 0x3B),
        (0x40, switch::B, 0x5F, 0x5E),
        (0, switch::X, 0x1F, 0x1B),
    ] {
        machine.devices.hw.write(write(reg::PDR2), select);
        assert_eq!(machine.devices.hw.read(read), released);
        machine.set_pad(1, button);
        assert_eq!(machine.devices.hw.read(read), held);
        machine.set_pad(1, 0);
        assert_eq!(machine.devices.hw.read(read), released);
    }
}

#[test]
fn an_epoch_one_file_recovers_live_pins_from_the_saved_switches() {
    let program = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&program);
    machine.blocks_mut(crate::state::power_on);
    // In epoch 1 a held pad did not update the power-on pull-ups.
    machine.devices.hw.board.pads[1] = switch::L;
    let smpc = &mut machine.devices.hw.smpc;
    let mut stale = *smpc.state();
    stale.pins = [0x7F; 2];
    smpc.load_scalars(&stale);
    let params = machine.params.detached();
    let mut identity = params.identity();
    identity.behaviour_epoch = 1;
    identity.fingerprint = machine.prior_file_fingerprint(1).unwrap();
    let mut old = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    old.set_cut(Time::saturn(0));
    let old = System::<Saturn>::from_synced(old);
    let mut scratch = old.state_scratch();
    let (size, entries) = old.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let length = params.with_file_identity(|id| {
        let prior = file::Identity { release: 1, ..*id };
        file::encode(old.state(), &prior, &mut bytes, &mut scratch).unwrap()
    });
    bytes.truncate(length);
    // Both earlier layouts must migrate in the same load.
    restore_board_v5_layout(&mut bytes, &old);
    restore_scsp_v2_layout(&mut bytes);

    let mut fresh = power_on(&program);
    let report = fresh
        .saturn_load_file(&bytes, &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Migrated);
    assert_eq!(fresh.machine().devices.hw.smpc.state().pins, [0x1C, 0x14]);
    let mut expected = power_on(&program);
    expected.saturn_set_pad(1, switch::L).unwrap();
    assert_eq!(hash(&mut fresh), hash(&mut expected));
}

#[test]
fn an_epoch_two_file_migrates_cleanly_to_current_epoch() {
    let program = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&program);
    machine.blocks_mut(crate::state::power_on);
    let params = machine.params.detached();
    let mut identity = params.identity();
    identity.behaviour_epoch = 2;
    identity.fingerprint = machine.prior_file_fingerprint(2).unwrap();
    let mut old = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    old.set_cut(Time::saturn(0));
    let old = System::<Saturn>::from_synced(old);
    let mut scratch = old.state_scratch();
    let (size, entries) = old.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let length = params.with_file_identity(|id| {
        let prior = file::Identity { release: 2, ..*id };
        file::encode(old.state(), &prior, &mut bytes, &mut scratch).unwrap()
    });

    let mut fresh = power_on(&program);
    let report = fresh
        .saturn_load_file(&bytes[..length], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Migrated);
    let mut expected = power_on(&program);
    assert_eq!(hash(&mut fresh), hash(&mut expected));
}

#[test]
fn the_reset_switch_preserves_history_and_requires_a_published_cut() {
    let mut system = power_on(&reset_button_rom(true));
    let before = system.history_stamp();
    for pressed in [false, true, true, false] {
        system.saturn_set_reset_button(pressed).unwrap();
        assert_eq!(system.machine().devices.hw.board.reset_button, pressed);
        assert!(system.history_stamp() == before);
    }

    let _ = system.access(&owner::KEY).begin_pass();
    assert_eq!(
        system.saturn_set_reset_button(true),
        Err(StateError::Provisional)
    );
    assert!(!system.machine().devices.hw.board.reset_button);
    assert!(system.history_stamp() == before);
}

#[test]
fn a_disabled_reset_button_only_changes_status_at_blank() {
    let mut system = power_on(&reset_button_rom(false));
    let sampled = |s: &System<Saturn>| s.machine().devices.hw.smpc.state().sr & 0x10 != 0;
    assert!(!system.machine().devices.hw.board.reset_button);
    system.saturn_set_reset_button(true).unwrap();
    assert_eq!(system.cut(), Time::saturn(0));
    assert!(!sampled(&system));
    for _ in 0..4 {
        sample_button(&mut system);
        assert!(sampled(&system));
    }
    system.saturn_set_reset_button(false).unwrap();
    assert!(sampled(&system));
    sample_button(&mut system);
    assert!(!sampled(&system));
    assert_eq!(system.machine().devices.hw.board.nmi.edge_id(), 0);
    assert_eq!(nmi_count(system.machine()), 0);
}

#[test]
fn the_third_blank_requests_one_master_nmi_per_press() {
    let program = reset_button_rom(true);
    for area in [Area::Japan, Area::EuropePal] {
        let launch = Launch {
            profile: Profile { area },
            ..launch(&program)
        };
        let mut system = Saturn::power_on(launch, NonZeroU64::MIN).unwrap();
        for expected in [0, 0, 1, 1, 1] {
            system.saturn_set_reset_button(true).unwrap();
            sample_button(&mut system);
            assert!(system.machine().devices.hw.smpc.state().reset_enabled);
            assert_eq!(nmi_count(system.machine()), expected);
        }
        // A release between samples is invisible to the chip.
        system.saturn_set_reset_button(false).unwrap();
        system.saturn_set_reset_button(true).unwrap();
        sample_button(&mut system);
        assert_eq!(system.machine().devices.hw.smpc.state().button_blanks, 4);
        system.saturn_set_reset_button(false).unwrap();
        sample_button(&mut system);
        assert_eq!(system.machine().devices.hw.smpc.state().button_blanks, 0);
        system.saturn_set_reset_button(true).unwrap();
        for expected in [1, 1, 2] {
            sample_button(&mut system);
            assert_eq!(nmi_count(system.machine()), expected);
        }
        let machine = system.machine();
        assert_eq!(machine.devices.hw.board.nmi.edge_id(), 2);
        assert_eq!(machine.processors[1].state().nmi_seen(), 0);
        assert_eq!(machine.devices.hw.board.resets[0].line.edge_id, 0);
    }
}

#[test]
fn a_held_button_replays_from_a_slot_and_a_file_before_the_third_blank() {
    let program = reset_button_rom(true);
    let mut system = power_on(&program);
    system.saturn_set_reset_button(true).unwrap();
    sample_button(&mut system);
    sample_button(&mut system);
    assert_eq!(system.machine().devices.hw.smpc.state().button_blanks, 2);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let mut scratch = system.state_scratch();
    let (size, count) = system.saturn_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system.saturn_save_file(&mut file, &mut scratch).unwrap();
    sample_button(&mut system);
    assert_eq!(nmi_count(system.machine()), 1);
    let expected = hash(&mut system);

    system.saturn_set_reset_button(false).unwrap();
    system.load(&mut slot).unwrap();
    let mut fresh = power_on(&program);
    fresh
        .saturn_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    for replay in [&mut system, &mut fresh] {
        assert!(replay.machine().devices.hw.board.reset_button);
        sample_button(replay);
        assert_eq!(nmi_count(replay.machine()), 1);
        assert_eq!(hash(replay), expected);
    }
}

/// File format §§2, 5. Strip the last scalar field and reseal the chunk.
fn remove_last_field(
    bytes: &mut Vec<u8>,
    key: &[u8; 9],
    version: u16,
    layout: u64,
    prefix: &[u8],
    extra: usize,
) {
    let start = bytes.windows(9).position(|k| k == key).unwrap();
    let chunk = &mut bytes[start..];
    let size =
        u32::from_be_bytes(chunk[19..23].try_into().unwrap()) - u32::try_from(extra).unwrap();
    let end = 23 + size as usize;
    assert!(chunk[end..].starts_with(prefix));
    chunk[9..11].copy_from_slice(&version.to_be_bytes());
    chunk[11..19].copy_from_slice(&layout.to_be_bytes());
    chunk[19..23].copy_from_slice(&size.to_be_bytes());
    let seal = top_state::xxh64(0, &chunk[..end]);
    chunk[end..end + 8].copy_from_slice(&seal.to_be_bytes());
    bytes.drain(start + end + 8..start + end + 8 + extra);
}

// Versions 2 through 7 could retain unmasked COEF low bits (written in v2–v4
// and inherited when re-saved as v5–v7). Versions 2 through 6 stored writes
// to both MIDI ports. Through version 5 the DMA registers kept every bit.
fn restore_scsp_common(bytes: &mut [u8], version: u16) {
    let key = b"SASP\x06\0\0\0\x01";
    let start = bytes.windows(9).position(|k| k == key).unwrap();
    let chunk = &mut bytes[start..];
    let end = 23 + u32::from_be_bytes(chunk[19..23].try_into().unwrap()) as usize;
    let common = 23 + 7 + <[top_scsp::SlotRegisters; top_scsp::SLOTS]>::FILE_LEN + 7;
    let coef = common + <[u16; top_scsp::COMMON_WORDS]>::FILE_LEN + 7;
    assert_eq!(&chunk[coef - 7..coef - 4], &[0, 3, 10]);
    chunk[coef + 1] |= 7;
    if version <= 6 {
        chunk[common + 4..common + 8].fill(0xFF);
    }
    if version == 5 {
        chunk[common + 0x13] |= 1;
        chunk[common + 0x15] |= 1;
        chunk[common + 0x16] |= 0x90;
        chunk[common + 0x17] |= 1;
    }
    chunk[9..11].copy_from_slice(&version.to_be_bytes());
    let seal = top_state::xxh64(0, &chunk[..end]);
    chunk[end..end + 8].copy_from_slice(&seal.to_be_bytes());
}

fn restore_scsp_v4_layout(bytes: &mut Vec<u8>) {
    restore_scsp_common(bytes, 5);
    remove_last_field(
        bytes,
        b"SASP\x06\0\0\0\x01",
        4,
        0x228f_ca48_3966_5b15,
        &[0, 19, 12],
        7 + top_scsp::Dsp::FILE_LEN,
    );
}

fn restore_scsp_v3_layout(bytes: &mut Vec<u8>) {
    restore_scsp_v4_layout(bytes);
    remove_last_field(
        bytes,
        b"SASP\x06\0\0\0\x01",
        3,
        0x6677_0a4d_01fe_e413,
        &[0, 18, 10],
        7 + <[u16; 64]>::FILE_LEN,
    );
}

fn restore_scsp_v2_layout(bytes: &mut Vec<u8>) {
    restore_scsp_v3_layout(bytes);
    remove_last_field(
        bytes,
        b"SASP\x06\0\0\0\x01",
        2,
        0xb05c_5809_b275_733f,
        &[0, 17, 10],
        7 + <[top_scsp::Lfo; top_scsp::SLOTS]>::FILE_LEN,
    );
}

fn restore_board_v6_layout(bytes: &mut Vec<u8>, system: &System<Saturn>) {
    struct Payload(Vec<u8>);
    impl top_state::Put for Payload {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }

    let mut payload = Payload(Vec::new());
    system.machine().devices.hw.board.write_v6(&mut payload);
    let start = bytes
        .windows(9)
        .position(|k| k == b"SABD\0\0\0\0\x01")
        .unwrap();
    let header = &mut bytes[start..start + 23];
    let length = u32::from_be_bytes(header[19..23].try_into().unwrap()) as usize;
    header[9..11].copy_from_slice(&6_u16.to_be_bytes());
    header[11..19].copy_from_slice(&0x22ba_7b52_8372_935b_u64.to_be_bytes());
    header[19..23].copy_from_slice(&u32::try_from(payload.0.len()).unwrap().to_be_bytes());
    let end = start + 23 + payload.0.len();
    bytes.splice(start + 23..start + 23 + length, payload.0);
    let seal = top_state::xxh64(0, &bytes[start..end]);
    bytes[end..end + 8].copy_from_slice(&seal.to_be_bytes());
}

fn restore_board_v5_layout(bytes: &mut Vec<u8>, system: &System<Saturn>) {
    restore_board_v6_layout(bytes, system);
    remove_last_field(
        bytes,
        b"SABD\0\0\0\0\x01",
        5,
        0x0652_82bb_9cfd_c39e,
        &[0, 22, 9, 0, 0, 0, 1, 0],
        8,
    );
}

#[test]
fn a_file_between_ipl_samples_preserves_the_pending_seven() {
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    // At three system clocks just one sound clock has sampled the pins.
    // The filter must run even though the SMPC still holds the processor.
    request_level(&mut machine, 7);
    let at = crate::processor::LocalTime::from_clocks(3);
    assert!(machine.devices.reach(at, false));
    let pins = machine.devices.hw.board.sound;
    assert!(pins.is_held());
    assert_eq!(pins.received().level, 0);
    let params = machine.params.detached();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &params.identity()).unwrap();
    synced.set_cut(Time::saturn(0));
    let mut live = System::<Saturn>::from_synced(synced);
    let mut scratch = live.state_scratch();
    let (size, entries) = live.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = live.saturn_save_file(&mut bytes, &mut scratch).unwrap();
    let mut fresh = power_on(&image);
    let report = fresh
        .saturn_load_file(&bytes[..len], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    assert_eq!(fresh.machine().devices.hw.board.sound, pins);
    let period = live.machine().timebase().sound_cpu_clock();
    for system in [&mut live, &mut fresh] {
        after_samples(system, 1);
        let received = system.machine().devices.hw.board.sound.received();
        assert_eq!(
            (received.level, received.since, received.edge_id),
            (7, 2 * period, 1)
        );
    }
    assert_eq!(hash(&mut live), hash(&mut fresh));
}

#[test]
fn an_epoch_seven_file_keeps_the_received_level_and_reset_lines() {
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    machine.set_reset_button(true);
    request_level(&mut machine, 7);
    let params = machine.params.detached();
    let mut identity = params.identity();
    identity.behaviour_epoch = 7;
    identity.fingerprint = machine.prior_file_fingerprint(7).unwrap();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::saturn(0));
    let mut old = System::<Saturn>::from_synced(synced);
    after_samples(&mut old, 1);
    let expected = old.machine().devices.hw.board.sound.received();
    assert_eq!((expected.level, expected.edge_id), (7, 1));
    let mut scratch = old.state_scratch();
    let (size, count) = old.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let length = params.with_file_identity(|id| {
        let prior = file::Identity { release: 7, ..*id };
        file::encode(old.state(), &prior, &mut bytes, &mut scratch).unwrap()
    });
    bytes.truncate(length);
    restore_board_v6_layout(&mut bytes, &old);
    let mut fresh = power_on(&image);
    let report = fresh
        .saturn_load_file(&bytes, &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Migrated);
    assert!(fresh.machine().reset_button());
    assert!(fresh.machine().devices.hw.board.sound.is_held());
    after_samples(&mut fresh, 2);
    assert_eq!(fresh.machine().devices.hw.board.sound.received(), expected);
}

#[test]
fn a_v2_scsp_file_preserves_playback_and_starts_the_missing_oscillators() {
    migrate_scsp_file(3);
}

#[test]
fn a_v3_scsp_file_keeps_the_oscillators_and_clears_only_the_stack() {
    migrate_scsp_file(4);
}

#[test]
fn a_v4_scsp_file_keeps_the_stack_and_starts_the_saved_program_at_reset() {
    migrate_scsp_file(5);
}

#[test]
fn a_v5_scsp_file_keeps_the_dsp_and_does_not_replay_a_stale_dma_start() {
    migrate_scsp_file(6);
}

#[test]
fn a_v6_scsp_file_discards_stale_midi_writes_and_recovers_the_idle_phase() {
    migrate_scsp_file(8);
}

#[test]
fn a_v7_scsp_file_migrates_cleanly_to_v8() {
    migrate_scsp_file(9);
}

/// A cut on the sample edge can leave that edge as the next event.
/// Cut halfway to the following sample to observe the completed writes.
fn after_samples(system: &mut System<Saturn>, samples: u32) {
    let period = system.machine().timebase().sound_sample();
    run_to(system, u64::from(samples) * period + period / 2);
    assert_eq!(system.machine().devices.hw.scsp.state().time, samples);
}

#[test]
fn epoch_ten_files_start_with_silent_dac_history() {
    migrate_scsp_file(10);
}

fn migrate_scsp_file(epoch: u32) {
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    let chip = &mut machine.devices.hw.scsp;
    chip.write(0x12, 0x7C00); // Zero depth also reproduces v2 playback.
    // Older versions stored COEF unmasked and MPRO without running DSP steps.
    chip.write(0x700, 0x1230);
    chip.write(0xBFE, 0x4321);
    chip.write(0x412, 0x1234);
    chip.write(0x414, 0x5002);
    chip.write(0x416, 0x4006);
    chip.write(0x0C, 0x100);
    assert!(chip.write_sound_ram(50, &[0x12, 0x34, 0x56, 0x78]));
    chip.write(0x06, 0x1000);
    chip.write(0x00, 0x1820);
    if epoch == 10 {
        chip.write(0x400, 15);
        chip.write(0x16, 0xFF00);
    }
    let params = machine.params.detached();
    let mut identity = params.identity();
    identity.behaviour_epoch = epoch;
    identity.fingerprint = machine.prior_file_fingerprint(epoch).unwrap();
    let mut old = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    old.set_cut(Time::saturn(0));
    let mut old = System::<Saturn>::from_synced(old);
    after_samples(&mut old, 27);
    let mut expected = *old.machine().devices.hw.scsp.state();
    assert_ne!(expected.lfo[0], top_scsp::Lfo::POWER_ON);
    if epoch == 3 {
        expected.lfo.fill(top_scsp::Lfo::POWER_ON);
    }
    assert_eq!(expected.stack[0], 0x5678);
    assert_eq!(expected.stack[32], 0x1234);
    if epoch < 5 {
        expected.stack.fill(0);
    }
    assert_ne!(expected.dsp.counter, 0);
    if epoch < 6 {
        expected.dsp = top_scsp::Dsp::POWER_ON;
    }
    let mut scratch = old.state_scratch();
    let (size, count) = old.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let length = params.with_file_identity(|id| {
        let prior = file::Identity {
            release: epoch,
            ..*id
        };
        file::encode(old.state(), &prior, &mut bytes, &mut scratch).unwrap()
    });
    bytes.truncate(length);
    match epoch {
        3 => restore_scsp_v2_layout(&mut bytes),
        4 => restore_scsp_v3_layout(&mut bytes),
        5 => restore_scsp_v4_layout(&mut bytes),
        6 => restore_scsp_common(&mut bytes, 5),
        8 => restore_scsp_common(&mut bytes, 6),
        9 => restore_scsp_common(&mut bytes, 7),
        10 => remove_last_field(
            &mut bytes,
            b"SABD\0\0\0\0\x01",
            7,
            0x8b52_f57d_e566_cdfb,
            &[0, 23],
            7 + <[[i16; 2]; crate::audio::HISTORY]>::FILE_LEN,
        ),
        _ => unreachable!(),
    }

    let mut fresh = power_on(&image);
    run_to(&mut fresh, old.cut().edge);
    if epoch == 10 {
        // A v7 board file must never inherit what was playing before load.
        let dac = old.machine().devices.hw.board.dac;
        assert_ne!(dac, [[0; 2]; crate::audio::HISTORY]);
        fresh
            .access(&owner::KEY)
            .drive(|machine| machine.devices.hw.board.dac = dac);
    }
    let report = fresh
        .saturn_load_file(&bytes, &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Migrated);
    assert_eq!(fresh.machine().devices.hw.scsp.state(), &expected);
    assert_eq!(
        fresh.machine().devices.hw.board.dac,
        [[0; 2]; crate::audio::HISTORY]
    );
}

#[test]
fn a_corrupted_scsp_chunk_is_refused_without_mutating_the_console() {
    let image = reset_button_rom(false);
    let mut live = power_on(&image);
    after_samples(&mut live, 5);
    let mut scratch = live.state_scratch();
    let (size, count) = live.saturn_file_requirements(&mut scratch).unwrap();
    let mut good = vec![0; size];
    let len = live.saturn_save_file(&mut good, &mut scratch).unwrap();
    good.truncate(len);

    // Control: the untampered file loads cleanly with exact compatibility.
    let mut control = power_on(&image);
    let report = control
        .saturn_load_file(&good, &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    assert_eq!(hash(&mut control), hash(&mut live));

    // Prepare a target console with distinct state and verify it stays intact.
    let mut target = power_on(&image);
    target.saturn_set_pad(0, switch::START).unwrap();
    after_samples(&mut target, 9);
    let before_hash = hash(&mut target);
    let before_scsp = *target.machine().devices.hw.scsp.state();

    let key = b"SASP\x06\0\0\0\x01";
    let start = good.windows(9).position(|k| k == key).unwrap();
    let slots = 23 + 7;
    assert_eq!(&good[start + slots..start + slots + 3], &[0, 1, 10]);
    let slot0_word0 = slots + 7;
    let common = slots + <[top_scsp::SlotRegisters; top_scsp::SLOTS]>::FILE_LEN + 7;
    let coef = common + <[u16; top_scsp::COMMON_WORDS]>::FILE_LEN + 7;
    assert_eq!(&good[start + coef - 7..start + coef - 4], &[0, 3, 10]);
    let end = 23 + u32::from_be_bytes(good[start + 19..start + 23].try_into().unwrap()) as usize;

    for (label, offset, mask) in [
        ("slot 0 KYONEX", slot0_word0, 0x10_u8),
        ("SCIRE nonzero", common + 0x23, 0x01),
        ("MCIRE nonzero", common + 0x2F, 0x01),
        ("SCIPD bit 15", common + 0x20, 0x80),
        ("COEF low bit", coef + 1, 0x01),
    ] {
        let mut forged = good.clone();
        forged[start + offset] |= mask;
        let seal = top_state::xxh64(0, &forged[start..start + end]);
        forged[start + end..start + end + 8].copy_from_slice(&seal.to_be_bytes());
        assert_eq!(
            target.saturn_load_file(&forged, &mut scratch, &mut Directory::new(count)),
            Err(file::Error::Scalar(StateError::InvalidScalar)),
            "{label} should be rejected"
        );
        assert_eq!(hash(&mut target), before_hash, "{label} mutated hash");
        assert_eq!(
            target.machine().devices.hw.scsp.state(),
            &before_scsp,
            "{label} mutated SCSP"
        );
    }
}

#[test]
fn power_cycle_resets_scsp_and_reseeds_sound_ram_unlike_smpc_warm_reset() {
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    let seeded_head: [u8; 4] = machine.devices.hw.scsp.sound_ram()[..4].try_into().unwrap();
    let marker = [0xCA, 0xFE, 0xBA, 0xBE];
    assert_ne!(seeded_head, marker);
    assert!(machine.devices.hw.scsp.write_sound_ram(0, &marker));
    machine
        .devices
        .transact(Access::write(0x05B0_041E, Width::Word), 0x0020);
    machine
        .devices
        .transact(Access::write(0x05B0_0420, Width::Word), 0x0020);
    machine
        .devices
        .transact(Access::write(0x05B0_042A, Width::Word), 0x0020);
    machine
        .devices
        .transact(Access::write(0x05B0_042C, Width::Word), 0x0020);
    assert!(machine.devices.hw.board.sound_line);

    // Warm chip reset (as performed on SMPC SYSRES / CKCHG) clears SCSP state
    // and sound request line while retaining sound RAM.
    machine.devices.reset_chips();
    assert_eq!(
        machine.devices.hw.scsp.state(),
        &top_scsp::ScspState::power_on()
    );
    assert!(!machine.devices.hw.board.sound_line);
    assert!(machine.devices.hw.board.sound.is_held());
    assert_eq!(&machine.devices.hw.scsp.sound_ram()[..4], &marker);

    // Power cycle (cold reset) resets SCSP state and restores the ADR-0003 §9
    // deterministic power-on sound RAM seed.
    let params = machine.params.detached();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &params.identity()).unwrap();
    synced.set_cut(Time::saturn(0));
    let live = System::<Saturn>::from_synced(synced);
    let cold = live.saturn_power_cycle().unwrap();
    assert_eq!(
        cold.machine().devices.hw.scsp.state(),
        &top_scsp::ScspState::power_on()
    );
    assert_eq!(
        cold.machine().devices.hw.board.sound,
        crate::sound::SoundPins::HELD
    );
    assert_eq!(
        &cold.machine().devices.hw.scsp.sound_ram()[..4],
        &seeded_head
    );
}

#[test]
fn a_saturn_file_resumes_midi_with_a_byte_in_flight_and_another_queued() {
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    for byte in [0x12, 0x34] {
        machine
            .devices
            .transact(Access::write(0x05B0_0407, Width::Byte), byte);
    }
    let params = machine.params.detached();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &params.identity()).unwrap();
    synced.set_cut(Time::saturn(0));
    let mut live = System::<Saturn>::from_synced(synced);
    after_samples(&mut live, 7);
    let mut scratch = live.state_scratch();
    let (size, count) = live.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = live.saturn_save_file(&mut bytes, &mut scratch).unwrap();
    let mut fresh = power_on(&image);
    let report = fresh
        .saturn_load_file(&bytes[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    for system in [&mut live, &mut fresh] {
        after_samples(system, 15);
        let chip = &system.machine().devices.hw.scsp;
        assert_eq!(chip.read(0x404), Some(0x0100));
        assert_eq!(chip.read(0x420), Some(0x400));
        after_samples(system, 16);
        let chip = &system.machine().devices.hw.scsp;
        assert_eq!(chip.read(0x404), Some(0x0900));
        assert_eq!(chip.read(0x420), Some(0x600));
        assert_eq!(chip.read(0x42C), Some(0x600));
    }
    assert_eq!(hash(&mut live), hash(&mut fresh));
}

#[test]
fn a_file_replays_a_final_step_delay_read_into_the_next_pass() {
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    let chip = &mut machine.devices.hw.scsp;
    assert!(chip.write_sound_ram(0x200, &[0xFE, 0xDC]));
    chip.write(0x780, 0x100); // MADRS 0, in words
    chip.write(0xBFC, 0xA000); // step 127, table read
    chip.write(0xBFE, 0x0100); // NOFL
    chip.write(0x80A, 0x003F); // step 1, IWT to MEMS 31
    let params = machine.params.detached();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &params.identity()).unwrap();
    synced.set_cut(Time::saturn(0));
    let mut live = System::<Saturn>::from_synced(synced);
    after_samples(&mut live, 1);
    let state = live.machine().devices.hw.scsp.state();
    assert_eq!(state.mems[31], 0);
    assert_eq!(state.dsp.read_linear, Some(true));
    let mut scratch = live.state_scratch();
    let (size, entries) = live.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = live.saturn_save_file(&mut bytes, &mut scratch).unwrap();
    let mut fresh = power_on(&image);
    let report = fresh
        .saturn_load_file(&bytes[..len], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    for system in [&mut live, &mut fresh] {
        after_samples(system, 2);
        assert_eq!(system.machine().devices.hw.scsp.read(0xE7E), Some(0xFEDC));
    }
    assert_eq!(hash(&mut live), hash(&mut fresh));
}

#[test]
fn a_file_replays_both_sound_stack_banks_and_pending_writes() {
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    let chip = &mut machine.devices.hw.scsp;
    // Slot 31 feeds back both generations at full depth. Sample indices
    // 0, 2, 5 and 8 give successive outputs 2, 4, 6 and 8.
    for (at, sample) in [(0, 2), (4, 4), (10, 6), (16, 8)] {
        assert!(chip.write_sound_ram(at, &[0, sample]));
    }
    chip.write(0x3E6, 32);
    chip.write(0x3EC, 0x100);
    chip.write(0x3EE, 0xF800);
    chip.write(0x3E0, 0x1820);
    let params = machine.params.detached();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &params.identity()).unwrap();
    synced.set_cut(Time::saturn(0));
    let mut live = System::<Saturn>::from_synced(synced);
    after_samples(&mut live, 3);
    let state = live.machine().devices.hw.scsp.state();
    assert_eq!((state.stack[31], state.stack[63]), (2, 4));
    assert_eq!(state.playback[31].output, 6);

    let mut scratch = live.state_scratch();
    let (size, entries) = live.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = live.saturn_save_file(&mut bytes, &mut scratch).unwrap();
    let mut fresh = power_on(&image);
    let report = fresh
        .saturn_load_file(&bytes[..len], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    assert_eq!(fresh.machine().devices.hw.scsp.state(), state);
    for system in [&mut live, &mut fresh] {
        after_samples(system, 4);
        assert_eq!(
            system.machine().devices.hw.scsp.state().playback[31].output,
            8
        );
    }
    assert_eq!(hash(&mut live), hash(&mut fresh));
}

#[test]
fn a_v5_board_file_restores_the_reset_switch_released() {
    let program = reset_button_rom(true);
    let mut system = power_on(&program);
    system.saturn_set_pad(0, 0x0100).unwrap();
    sample_button(&mut system);
    let expected = hash(&mut system);
    let mut scratch = system.state_scratch();
    let (size, count) = system.saturn_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system.saturn_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(len);

    restore_board_v5_layout(&mut file, &system);

    system.saturn_set_reset_button(true).unwrap();
    sample_button(&mut system);
    let report = system
        .saturn_load_file(&file, &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(
        report.compatibility,
        top_state::file::Compatibility::Migrated
    );
    assert!(!system.machine().devices.hw.board.reset_button);
    assert_eq!(hash(&mut system), expected);
}

/// A cut inside a long transfer does not run the rest of it, and a run in
/// many parts, each from a restored state, is the same run.
#[test]
fn a_restored_run_is_the_same_run() {
    let rom = transfer_rom();
    let mut whole = power_on(&rom);
    let line = line(&whole);
    let end = 12 * line;
    run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let mut parts = power_on(&rom);
    let mut kept = parts.slot();
    let mut inside = 0;
    for part in 1..=60 {
        run_to(&mut parts, end / 60 * part);
        inside += u32::from(parts.machine().devices.hw.board.dma_at.is_some());
        let ahead = parts.machine().now().edge - parts.cut().edge;
        assert!(ahead < line, "a run went {ahead} ticks past its cut");
        parts.save(&mut kept).unwrap();
        parts.load(&mut kept).unwrap();
    }
    assert!(inside > 5, "{inside} cuts inside the transfer");
    run_to(&mut parts, end);
    assert!(hash(&mut parts) == expected, "the runs differ");
}

#[test]
fn a_state_file_opens_in_a_new_console_with_the_same_boot_rom() {
    let rom = transfer_rom();
    let mut system = power_on(&rom);
    let line = line(&system);
    system.saturn_set_pad(1, 0x0100).unwrap();
    run_to(&mut system, 3 * line + 17);
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.saturn_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.saturn_save_file(&mut file, &mut scratch).unwrap();
    run_to(&mut system, 6 * line);

    let mut fresh = power_on(&rom);
    let mut directory = Directory::new(entries);
    fresh
        .saturn_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::saturn(3 * line + 17));
    run_to(&mut fresh, 6 * line);
    assert!(hash(&mut fresh) == hash(&mut system), "the runs differ");

    // Another boot ROM and another area are other machines.
    let mut other = rom.clone();
    other[0x7_FFFF] = 1;
    let area = Area::Korea;
    let korea = Launch {
        profile: Profile { area },
        ..launch(&rom)
    };
    for launch in [launch(&other), korea] {
        let mut other = Saturn::power_on(launch, NonZeroU64::MIN).unwrap();
        let before = hash(&mut other);
        assert!(
            other
                .saturn_load_file(&file[..length], &mut scratch, &mut directory)
                .is_err()
        );
        assert!(hash(&mut other) == before, "a refused file left a trace");
    }
}

#[test]
fn a_target_without_room_before_the_horizon_is_refused() {
    let mut system = power_on(&rom(false, |_| {}));
    let mut recovery = system.slot();
    let time = system.machine().devices.time;
    let room = 2 * ROOM * time.line();
    for edge in [time.horizon() - room, time.horizon(), u64::MAX] {
        let outcome = system.run_until(&mut Play, Time::saturn(edge), &mut recovery);
        assert_eq!(outcome, RunOutcome::InvalidTarget);
    }
    let outcome = system.run_until(&mut Play, Time::pippin(1), &mut recovery);
    assert_eq!(outcome, RunOutcome::InvalidTarget);
    assert_eq!(system.cut(), Time::saturn(0));
}

#[test]
fn console_launch_checks_the_model_before_power_on() {
    let rom = transfer_rom();
    let short = &rom[1..];
    for (model, image, error) in [
        (
            Model::Victor,
            None,
            FirmwareError::Missing(FirmwareGroup::VSaturn),
        ),
        (
            Model::Sega(Area::Japan),
            Some(short),
            FirmwareError::Size(short.len()),
        ),
        (
            Model::Sega(Area::EuropePal),
            Some(rom.as_slice()),
            FirmwareError::Unknown(FirmwareGroup::Overseas),
        ),
    ] {
        let result = Saturn::power_on_console(model, image, START, None, NonZeroU64::MIN);
        assert_eq!(result.err(), Some(PowerOnError::Firmware(error)));
    }
}

#[test]
fn a_launch_checks_its_files_and_keeps_the_backup_memory() {
    let rom = vec![0; BOOT_ROM_BYTES as usize];
    let start = |launch| Saturn::power_on(launch, NonZeroU64::MIN);
    let none = start(launch(&[]));
    assert_eq!(none.err(), Some(PowerOnError::BootRom(BootRomSize)));
    let file: Vec<u8> = (0..=255).cycle().take(BACKUP_RAM_BYTES as usize).collect();
    let with = |file| {
        start(Launch {
            backup: Some(file),
            ..launch(&rom)
        })
    };
    assert_eq!(with(&file[1..]).err(), Some(PowerOnError::BackupSize));
    assert_eq!(with(&file).ok().unwrap().saturn_backup(), &file[..]);
}

#[test]
fn an_epoch_eleven_file_starts_a_pending_query_from_the_saved_host_words() {
    use top_cdblock::{hirq, reg as cd_reg, report::Dispatch};
    let image = reset_button_rom(false);
    let mut machine = crate::machine_tests::machine(&image);
    machine.blocks_mut(crate::state::power_on);
    machine.devices.hw.vdp2.write(top_vdp2::reg::BKTAU, 2);
    machine.devices.hw.vdp2.write(top_vdp2::reg::BKTAL, 0x1234);
    let cd = &mut machine.devices.hw.cd;
    cd.write(cd_reg::HIRQ, 0);
    cd.write(cd_reg::CR1, 0x0100);
    cd.write(cd_reg::CR4, 0);
    let params = machine.params.detached();
    let mut identity = params.identity();
    identity.behaviour_epoch = 11;
    identity.fingerprint = machine.prior_file_fingerprint(11).unwrap();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::saturn(0));
    let old = System::<Saturn>::from_synced(synced);
    let mut scratch = old.state_scratch();
    let (size, count) = old.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = params.with_file_identity(|id| {
        let prior = file::Identity { release: 11, ..*id };
        file::encode(old.state(), &prior, &mut bytes, &mut scratch).unwrap()
    });
    bytes.truncate(len);
    restore_vdp2_v3_layout(&mut bytes);
    remove_last_field(
        &mut bytes,
        b"SAV2\x05\0\0\0\x01",
        2,
        0x7304_fd4a_b645_607a,
        &[0, 14, 10],
        7 + <[[i32; 2]; 2]>::FILE_LEN,
    );
    remove_last_field(
        &mut bytes,
        b"SACD\x07\0\0\0\x01",
        6,
        0x571f_8099_10f3_208a,
        &[0, 25, 10],
        7 + <[u16; 2]>::FILE_LEN,
    );
    remove_last_field(
        &mut bytes,
        b"SACD\x07\0\0\0\x01",
        5,
        0x9929_bf46_229d_75d7,
        &[0, 24, 12],
        7 + top_cdblock::drive::Drive::FILE_LEN,
    );
    remove_last_field(
        &mut bytes,
        b"SACD\x07\0\0\0\x01",
        4,
        0x5c8f_4a4d_5c75_081e,
        &[0, 22, 12],
        7 + top_cdblock::selector::Reset::FILE_LEN + 7 + <[u8; 2]>::FILE_LEN,
    );
    remove_last_field(
        &mut bytes,
        b"SACD\x07\0\0\0\x01",
        3,
        0x0285_9c19_8991_5e5a,
        &[0, 21, 3],
        7 + u32::FILE_LEN,
    );
    remove_last_field(
        &mut bytes,
        b"SACD\x07\0\0\0\x01",
        2,
        0x580f_2b42_4be7_cd44,
        &[0, 20, 12],
        7 + Dispatch::FILE_LEN,
    );
    let mut fresh = power_on(&image);
    let report = fresh
        .saturn_load_file(&bytes, &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Migrated);
    assert_eq!(fresh.machine().vdp2().state().back_word, 0x2_1234);
    assert_eq!(fresh.machine().vdp2().state().rotation_origin, [[0; 2]; 2]);
    assert_eq!(fresh.machine().cd().next_event(), 84);
    after_samples(&mut fresh, 1);
    let state = fresh.machine().cd().state();
    assert_eq!(state.response, [0x0700, 2, 0, 0x0600]);
    assert_eq!(state.hirq, hirq::CMOK);
}

fn restore_vdp2_v4_layout(bytes: &mut Vec<u8>) {
    remove_last_field(
        bytes,
        b"SAV2\x05\0\0\0\x01",
        4,
        0x73d8_a2e9_0492_b642,
        &[0, 16, 3],
        7 + u32::FILE_LEN,
    );
}

fn restore_vdp2_v3_layout(bytes: &mut Vec<u8>) {
    restore_vdp2_v4_layout(bytes);
    remove_last_field(
        bytes,
        b"SAV2\x05\0\0\0\x01",
        3,
        0xebf2_8ceb_442a_84ea,
        &[0, 15, 3],
        7 + u32::FILE_LEN,
    );
}

#[test]
fn legacy_line_tables_count_each_line_once_across_horizontal_sync() {
    check_legacy_tables(15);
    check_legacy_tables(16);
}

fn check_legacy_tables(epoch: u32) {
    use top_vdp2::reg as video;
    let image = reset_button_rom(false);
    for mode in [0x8000, 0x8080, 0x80C0] {
        let mut machine = crate::machine_tests::machine(&image);
        machine.blocks_mut(crate::state::power_on);
        let chip = &mut machine.devices.hw.vdp2;
        chip.write(video::TVMD, mode);
        chip.write(video::BKTAU, 0x8000);
        chip.write(video::BKTAL, 100);
        chip.write(video::LCTAU, 0x8007);
        chip.write(video::LCTAL, 0xFFF0);
        let params = machine.params.detached();
        let mut identity = params.identity();
        identity.behaviour_epoch = epoch;
        identity.fingerprint = machine.prior_file_fingerprint(epoch).unwrap();
        let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
        synced.set_cut(Time::saturn(0));
        let mut old = System::<Saturn>::from_synced(synced);
        let period = line(&old);
        let mut scratch = old.state_scratch();
        let (size, count) = old.saturn_file_requirements(&mut scratch).unwrap();
        // Just before line zero, during line 9, in sync before line 10,
        // and after the line 10 latch.
        for (raster, tenth, sync, next) in [
            (262, 9, true, 0),
            (272, 5, false, 10),
            (272, 9, true, 10),
            (273, 5, false, 11),
        ] {
            run_to(&mut old, period * raster + period * tenth / 10);
            assert_eq!(old.machine().vdp2().horizontal_sync_age().is_some(), sync);
            let mut bytes = vec![0; size];
            let length = params.with_file_identity(|id| {
                let prior = file::Identity {
                    release: epoch,
                    ..*id
                };
                file::encode(old.state(), &prior, &mut bytes, &mut scratch).unwrap()
            });
            bytes.truncate(length);
            if epoch == 15 {
                restore_vdp2_v3_layout(&mut bytes);
            } else {
                restore_vdp2_v4_layout(&mut bytes);
            }
            let mut fresh = power_on(&image);
            let report = fresh
                .saturn_load_file(&bytes, &mut scratch, &mut Directory::new(count))
                .unwrap();
            assert_eq!(report.compatibility, Compatibility::Migrated);
            run_to(&mut fresh, period * (raster + 1) + period / 4);
            let chip = fresh.machine().vdp2();
            assert_eq!(chip.state().line, next);
            let row = if mode == 0x80C0 {
                u32::from(next) * 2 + u32::from(chip.lower_rows())
            } else {
                u32::from(next)
            };
            assert_eq!(chip.state().line_word, (0x3_FFF0 + row) & 0x3_FFFF);
            assert_eq!(
                chip.state().back_word,
                100 + row,
                "mode {mode:X}, sync {sync}"
            );
        }
    }
}

#[test]
fn streamed_disc_fault_replays_the_prefix_and_retries_the_missing_sector() {
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicBool, Ordering};
    use top_cdblock::reg as cd;
    use top_disc::{CdMedia, CdTrack, Frame, FrameSource, MediaFault, SectorKind};

    struct Source(AtomicBool);
    impl FrameSource for Source {
        fn identity(&self) -> [u8; 32] {
            [1; 32]
        }
        fn media_digest(&self) -> [u8; 32] {
            [2; 32]
        }
        fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
            assert_eq!(frame, 150);
            if self.0.load(Ordering::Relaxed) {
                return Err(MediaFault {
                    frame,
                    code: 5,
                    container: "test".into(),
                    path: "disc".into(),
                    reason: "unavailable".into(),
                });
            }
            *out = Frame {
                kind: SectorKind::Mode1,
                ..Frame::default()
            };
            out.raw[16..32].copy_from_slice(b"SEGA SEGASATURN ");
            Ok(())
        }
    }

    let source = Arc::new(Source(AtomicBool::new(true)));
    let media = CdMedia::new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        170,
    )
    .unwrap()
    .with_frame_source(source.clone())
    .unwrap();
    let rom = reset_button_rom(false);
    let mut system =
        Saturn::power_on_with_disc(launch(&rom), Some(media), NonZeroU64::MIN).unwrap();
    system
        .access(&owner::KEY)
        .admit(|machine| {
            let block = &mut machine.devices.hw.cd;
            block.write(cd::CR1, 0xe000);
            block.write(cd::CR4, 0);
            block.advance(84 + 1_309_696 - 50);
            machine.devices.restored();
            Ok::<_, StateError>(())
        })
        .unwrap();
    let mut recovery = system.slot();
    let end = Time::saturn(line(&system));
    let outcome = system.run_until(&mut Play, end, &mut recovery);
    let RunOutcome::MediaFault { cut, fault } = &outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(fault.frame, 150);
    assert_eq!(fault.code, 5);
    assert!(cut.edge > 0 && cut.edge < end.edge);
    assert_eq!(system.cut(), *cut);
    let stopped = hash(&mut system);
    assert_eq!(system.run_until(&mut Play, end, &mut recovery), outcome);
    assert_eq!(hash(&mut system), stopped);
    source.0.store(false, Ordering::Relaxed);
    run_to(&mut system, end.edge);
    assert!(system.machine().cd().state().authenticated);
}
