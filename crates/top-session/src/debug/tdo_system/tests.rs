// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    CdMedia, CdSector, CdTrack, Inspect, Play, RunOutcome, System, TableKind, Time,
    av::{AudioSink, PcmBatch, audio_digest},
    tdo::{PREGAP_FRAMES, ROM_LEN, Tdo, TdoConfig, TdoDisc, TdoFirmware, TdoProfile, prelude::*},
};
use top_host_api::{TdoCdRecord, TdoNvramStatus, TdoOperaRole, TdoPbusDevice, TdoSystemEvent};

use super::{TdoOperaIndex, TdoSystemCapture, parse_tdo_nvram, tdo_nvram_view, tdo_pbus_view};

const READ: [u8; 7] = [0x10, 0, 2, 3, 0, 0, 1];

const CLIO: u32 = 0x0340_0000;

const fn store(address: u32, value: u32) -> [u32; 6] {
    [
        0xe59f_0008, // ldr r0, [pc, #8]
        0xe59f_1008, // ldr r1, [pc, #8]
        0xe580_1000, // str r1, [r0]
        0xea00_0001, // b past both literals
        address,
        value,
    ]
}

fn synthetic_system() -> System<Tdo> {
    let mut writes = vec![
        (CLIO + 0x08, 12), // VINT0 at line 12.
        (CLIO + 0x48, 1),  // Unmask that source in CLIO.
    ];
    for (offset, value) in [(0x570, 0x400), (0x574, 4), (0x578, 0x800), (8, 1 << 15)] {
        writes.push((0x0330_0000 + offset, value)); // PBUS DMA.
    }
    writes.push((CLIO + 0x580, 8)); // Single-byte MEI Abort produces a response.
    writes.extend(READ.map(|byte| (CLIO + 0x580, u32::from(byte))));
    system_writing(&writes)
}

/// Boots a program that acknowledges the disc, performs `writes` and idles.
fn system_writing(writes: &[(u32, u32)]) -> System<Tdo> {
    let mut arm: Vec<u32> = vec![0xe51f_f004, 0x0300_0008];
    // A cold drive reports media access, and the first command would only latch
    // DIPIR. Acknowledge it and soft reset once, as the boot firmware does.
    arm.extend([
        0xe59f_000c, // ldr r0, [pc, #12]
        0xe590_1000, // ldr r1, [r0]
        0xe311_0901, // tst r1, #0x4000 (DIPIR1 already handled)
        0x1a00_000e, // bne past the acknowledgement
        0xea00_0000, // b past the literal
        CLIO + 0x410,
    ]);
    arm.extend(store(CLIO + 0x540, 0x80)); // Acknowledge media access.
    arm.extend(store(CLIO + 0x28, 0x30)); // Soft reset and clear DIPIR.
    arm.push(0xeaff_fffe); // b .
    for &(address, value) in writes {
        arm.extend(store(address, value));
    }
    arm.push(0xeaff_fffe); // b .
    let mut rom = vec![0; ROM_LEN];
    for (bytes, word) in rom.chunks_exact_mut(4).zip(arm) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = TdoFirmware::synthetic(rom.into_boxed_slice(), None).unwrap();
    System::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        synthetic_disc(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn synthetic_disc() -> TdoDisc {
    let blocks = opera_blocks();
    let lead_out = PREGAP_FRAMES + u32::try_from(blocks.len()).unwrap();
    let tracks = vec![CdTrack {
        start: 0,
        index_one: PREGAP_FRAMES,
        data: true,
    }]
    .into_boxed_slice();
    let blank = || CdSector {
        raw: [0; 2352],
        subcode: [0; 96],
    };
    let mut sectors: Vec<_> = (0..PREGAP_FRAMES).map(|_| blank()).collect();
    for payload in blocks {
        let mut sector = blank();
        sector.raw[15] = 1;
        sector.raw[16..2064].copy_from_slice(&payload);
        sectors.push(sector);
    }
    let media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    TdoDisc::from_media(media).unwrap()
}

#[derive(Default)]
struct Pcm {
    first: Option<u64>,
    samples: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.first.get_or_insert(batch.first);
        self.samples.extend_from_slice(batch.frames);
    }
}

fn positional(system: &System<Tdo>) -> Vec<u8> {
    let mut bytes = vec![0; system.tdo_positional_len()];
    system
        .tdo_save_positional(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

fn file_state(system: &System<Tdo>) -> Vec<u8> {
    let mut tools = system.tdo_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let len = system.tdo_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    bytes
}

fn state_hash(system: &mut System<Tdo>) -> u64 {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn observed_and_unobserved_play_keep_digests_and_savestate_bytes() {
    let mut observed = synthetic_system();
    let mut baseline = synthetic_system();
    let mut capture = Inspect::trace(TdoSystemCapture::new(&observed), TableKind::Fast);
    let mut observed_slot = observed.slot();
    let mut baseline_slot = baseline.slot();
    let mut observed_pcm = Pcm::default();
    let mut baseline_pcm = Pcm::default();
    let target = Time::tdo(observed.tdo_timebase().field());
    assert_eq!(
        observed.tdo_run_until_audio(&mut capture, target, &mut observed_slot, &mut observed_pcm),
        RunOutcome::Reached(target)
    );
    assert_eq!(
        baseline.tdo_run_until_audio(&mut Play, target, &mut baseline_slot, &mut baseline_pcm),
        RunOutcome::Reached(target)
    );
    assert_eq!(state_hash(&mut observed), state_hash(&mut baseline));
    assert_eq!(positional(&observed), positional(&baseline));
    assert_eq!(file_state(&observed), file_state(&baseline));
    assert_eq!(
        audio_digest(observed_pcm.first.unwrap(), &observed_pcm.samples),
        audio_digest(baseline_pcm.first.unwrap(), &baseline_pcm.samples),
    );

    let timeline = capture.obs.timeline(&observed, Some(0));
    let vint = timeline
        .events
        .iter()
        .find(|row| row.stamp.line == 12 && row.event == TdoSystemEvent::Vint(0))
        .unwrap();
    assert_eq!((vint.stamp.line, vint.stamp.dot), (12, 4));
    assert_eq!(
        vint.stamp.tick,
        12 * u64::from(observed.tdo_timebase().line())
            + 4 * u64::from(observed.tdo_timebase().dot())
    );
    assert!(
        timeline
            .events
            .iter()
            .any(|row| row.event == TdoSystemEvent::VBlank(false))
    );
    assert!(
        timeline
            .events
            .iter()
            .any(|row| row.event == TdoSystemEvent::VBlank(true))
    );
    assert!(
        timeline
            .events
            .windows(2)
            .all(|pair| pair[0].stamp.tick <= pair[1].stamp.tick)
    );
}

#[test]
fn all_views_preserve_an_exclusive_stopped_cut() {
    let mut system = synthetic_system();
    assert!(system.tdo_set_pad(0, Some(1 << 8)));
    let mut capture = Inspect::trace(TdoSystemCapture::new(&system), TableKind::Fast);
    let mut slot = system.slot();
    let target = Time::tdo(system.tdo_timebase().field());
    assert_eq!(
        system.run_until(&mut capture, target, &mut slot),
        RunOutcome::Reached(target)
    );

    let before = positional(&system);
    let file_before = file_state(&system);
    let digest = state_hash(&mut system);
    let timeline = capture.obs.timeline(&system, Some(0));
    let cd = capture.obs.cd(&system);
    let pbus = tdo_pbus_view(&system);
    let nvram = tdo_nvram_view(&system);
    assert_eq!(system.cut(), target);
    assert_eq!((timeline.cut, cd.cut, pbus.cut), (target, target, target));
    assert_eq!(pbus.slots.len(), 8);
    assert_eq!(pbus.slots[0].live.device, TdoPbusDevice::Pad);
    assert_eq!(pbus.slots[0].latched.device, TdoPbusDevice::Pad);
    assert_eq!(nvram.label, "nvram");
    assert_eq!(nvram.free_bytes, Some(32_596));
    assert!(
        cd.entries
            .iter()
            .any(|row| matches!(&row.record, TdoCdRecord::Response(packet)
        if packet.bytes[0] == 8 && packet.len == 2))
    );
    let command = cd
        .entries
        .iter()
        .find(|row| {
            matches!(&row.record, TdoCdRecord::Command(packet)
        if packet.bytes[..7] == READ && packet.len == 7)
        })
        .unwrap();
    let sector = cd
        .entries
        .iter()
        .find(|row| {
            matches!(&row.record, TdoCdRecord::Sector {
        lba: Some(3), msf: (0, 2, 3), speed: 2, paths,
    } if paths.iter().any(|hit| hit.path == "/dir/game" && hit.role == TdoOperaRole::File))
        })
        .unwrap();
    assert_eq!(
        sector.stamp.tick,
        command.stamp.tick + system.tdo_timebase().sector_150()
    );
    assert_eq!(capture.obs.cd(&system), cd);
    assert_eq!(positional(&system), before);
    assert_eq!(file_state(&system), file_before);
    assert_eq!(state_hash(&mut system), digest);
}

#[test]
fn cd_view_omits_an_abort_dropped_by_either_reset() {
    let abort = (CLIO + 0x580, 8);
    let drive_reset = (CLIO + 0x540, 8); // Poll register bit 3.
    let xbus_reset = (CLIO + 0x400, 0x8000); // Set EXPRST.
    for (reset, accepted) in [(None, 1), (Some(drive_reset), 0), (Some(xbus_reset), 0)] {
        let writes: Vec<_> = reset.into_iter().chain([abort]).collect();
        let mut system = system_writing(&writes);
        let mut capture = Inspect::trace(TdoSystemCapture::new(&system), TableKind::Fast);
        let mut slot = system.slot();
        let target = Time::tdo(system.tdo_timebase().field());
        assert_eq!(
            system.run_until(&mut capture, target, &mut slot),
            RunOutcome::Reached(target)
        );
        assert_eq!(system.tdo_clio().xbus_in_reset(), reset == Some(xbus_reset));
        assert_eq!(
            system.tdo_drive().state().poll_ctrl & 8 != 0,
            reset == Some(drive_reset)
        );
        let commands = capture
            .obs
            .cd(&system)
            .entries
            .iter()
            .filter(|row| matches!(row.record, TdoCdRecord::Command(_)))
            .count();
        assert_eq!(commands, accepted, "{reset:x?}");
    }
}

#[test]
fn inspecting_pbus_while_shifting_keeps_the_next_bit_pending() {
    let mut system = synthetic_system();
    assert!(system.tdo_set_pad(0, Some(1 << 8)));
    let mut slot = system.slot();
    let timebase = system.tdo_timebase();
    let loading = Time::tdo(2 * u64::from(timebase.line()));
    assert_eq!(
        system.run_until(&mut Play, loading, &mut slot),
        RunOutcome::Reached(loading)
    );
    let view = tdo_pbus_view(&system);
    assert!(view.load_pending);
    let load_edge = view.next_edge.unwrap();
    let mid_shift = Time::tdo(load_edge + 318 * u64::from(timebase.dspp()) + 1);
    assert_eq!(
        system.run_until(&mut Play, mid_shift, &mut slot),
        RunOutcome::Reached(mid_shift)
    );
    let before = positional(&system);
    let view = tdo_pbus_view(&system);
    assert_eq!(view.bits_shifted, 1);
    assert_eq!(view.incoming_bit, 1);
    assert!(view.next_edge.is_some());
    assert_eq!(view.slots[0].latched, view.slots[0].live);
    assert_eq!(positional(&system), before);
}

fn word(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

#[test]
fn linked_mem_rejects_bad_links_and_keeps_validated_file_entries() {
    const FILE_FIELDS: [u32; 6] = [0xbe4f_32a6, 0xd9, 0x84, 65, 64, 1];
    const FREE_FIELDS: [u32; 5] = [0x7aa5_65bd, 0x84, 0x98, 32_551, 20];
    let system = synthetic_system();
    let mut nvram = system.tdo_nvram().to_vec();
    let anchor = 0x84;
    let first = 0x98;
    let free = 0xd9;
    for (index, value) in FILE_FIELDS.into_iter().enumerate() {
        word(&mut nvram, first + 4 * index, value);
    }
    for (index, value) in FREE_FIELDS.into_iter().enumerate() {
        word(&mut nvram, free + 4 * index, value);
    }
    word(&mut nvram, anchor + 8, 0xd9);
    nvram[first + 32..first + 37].copy_from_slice(b"save\0");

    let valid = parse_tdo_nvram(&nvram);
    assert_eq!(valid.status, TdoNvramStatus::Valid);
    assert_eq!(valid.files[0].name, "save");
    assert_eq!(valid.files[0].byte_len, 1);
    assert_eq!(valid.files[0].data_offset, 0xd8);
    assert_eq!(valid.free_bytes, Some(32_531));

    word(&mut nvram, free + 4, 0x98); // Loop back to the file, skipping the anchor.
    let corrupt = parse_tdo_nvram(&nvram);
    assert_eq!(corrupt.status, TdoNvramStatus::Corrupt);
    assert_eq!(corrupt.files, valid.files);
    assert_eq!(corrupt.free_bytes, None);
    assert_eq!(
        parse_tdo_nvram(&[0xff; 32]).status,
        TdoNvramStatus::Unformatted
    );
}

fn opera_blocks() -> [[u8; 2048]; 6] {
    let mut blocks = [[0; 2048]; 6];
    blocks[0][..7].copy_from_slice(b"\x01ZZZZZ\x01");
    for (offset, value) in [(0x4c, 2048), (0x50, 6), (0x58, 1), (0x5c, 2048), (0x64, 1)] {
        word(&mut blocks[0], offset, value);
    }
    directory(&mut blocks[1], 0x8000_0001, b"dir", 2048, 2);
    directory(&mut blocks[2], 0x8000_0000, b"game", 100, 3);
    blocks
}

fn directory(block: &mut [u8], flags: u32, name: &[u8], bytes: u32, avatar: u32) {
    for (offset, value) in [
        (0, u32::MAX),
        (4, u32::MAX),
        (12, 92),
        (16, 20),
        (20, flags),
        (32, 2048),
        (36, bytes),
        (40, 1),
        (44, 1),
        (88, avatar),
    ] {
        word(block, offset, value);
    }
    block[52..52 + name.len()].copy_from_slice(name);
}

#[test]
fn opera_walker_resolves_nested_paths_padding_and_corrupt_directory_cycles() {
    let mut blocks = opera_blocks();
    let count = u32::try_from(blocks.len()).unwrap();
    let index =
        TdoOperaIndex::from_reader(count, |lba| blocks.get(usize::try_from(lba).ok()?).copied())
            .unwrap();
    assert_eq!(index.query(0).0[0].role, TdoOperaRole::Volume);
    assert_eq!(index.query(2).0[0].role, TdoOperaRole::Directory);
    let (hits, truncated) = index.query(3);
    assert!(!truncated);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].path, "/dir/game");
    assert_eq!((hits[0].role, hits[0].bytes), (TdoOperaRole::File, 100));
    assert_eq!((hits[1].role, hits[1].bytes), (TdoOperaRole::Padding, 1948));
    assert!(index.query(5).0.is_empty());

    word(&mut blocks[2], 88, 1); // Make the child into a directory alias of its ancestor.
    word(&mut blocks[2], 20, 0x8000_0001);
    let cyclic =
        TdoOperaIndex::from_reader(count, |lba| blocks.get(usize::try_from(lba).ok()?).copied())
            .unwrap();
    assert!(cyclic.query(3).0.is_empty());
    blocks[0][0] = 0;
    assert!(
        TdoOperaIndex::from_reader(count, |lba| blocks.get(usize::try_from(lba).ok()?).copied())
            .is_none()
    );
}
