// SPDX-License-Identifier: MPL-2.0
//! Imported media through the Mono-I processor, drive and CDIC. All sectors
//! and the program in the system ROM socket are authored here.

#[path = "../../../testroms/ngcd/boot_volume.rs"]
mod boot_volume;
#[path = "../../../testroms/disc/chd_fixture.rs"]
mod chd_fixture;

use std::num::NonZeroU64;

use top_content::{
    ImportOptions, ResidentDisc, StreamOptions, identify_disc, import_cooked_iso, stream_disc,
};
use top_core::{
    Frame, Play, RunOutcome, System, Time,
    cdi::{Cdi, Config, DiscSet, Launch, Machine},
};
use top_time::{CdiStandard, CdiTimebase, civil::CivilTime};

const READ_CONTENTS: u16 = 0x27;
const READ_MODE_2: u16 = 0x2a;
const BUFFER_1: u16 = 0x0a00;
const Q: u16 = 2340;

/// Set TIME, CMD and DBUF, then sleep with interrupts masked.
fn read(disc: &ResidentDisc, command: u16, time: u32) -> System<Cdi> {
    let [m, s, f, unused] = time.to_be_bytes();
    let high = u16::from_be_bytes([m, s]);
    let low = u16::from_be_bytes([f, unused]);
    let words = [
        0x23fc, high, low, 0x0030, 0x3c02, // MOVE.L #time,TIME
        0x33fc, command, 0x0030, 0x3c00, // MOVE.W #command,CMD
        0x33fc, 0xc000, 0x0030, 0x3ffe, // MOVE.W #$C000,DBUF
        0x4e72, 0x2700, // STOP #$2700
    ];
    let mut rom = vec![0; 512 * 1024];
    rom[..4].copy_from_slice(&0x8000_u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x0040_0008_u32.to_be_bytes());
    for (cell, word) in rom[8..].chunks_exact_mut(2).zip(words) {
        cell.copy_from_slice(&word.to_be_bytes());
    }
    let media = disc.cdi_media().unwrap();
    assert_eq!(media.fingerprint(), Some(disc.fingerprint()));
    assert_eq!(media.media_digest(), disc.toc().media_digest());
    let machine = Machine::new(Launch {
        config: Config {
            standard: CdiStandard::Hz50,
        },
        system_rom: Some(rom.into()),
        cartridge_rom: None,
        battery: None,
        now: CivilTime::Y2000,
        away: None,
        discs: DiscSet::new([media].into()).unwrap(),
        pointers: [false; 2],
    })
    .unwrap();
    let mut player = Cdi::power_on(machine, NonZeroU64::MIN).unwrap();
    // Six seek periods, then the first sector reaches buffer 1.
    let cut = Time::cdi(7 * CdiTimebase::DISC_SECTOR + 1);
    let mut slot = player.slot();
    assert!(matches!(
        player.run_until(&mut Play, cut, &mut slot),
        RunOutcome::Reached(at) if at == cut
    ));
    player
}

/// Point and the three value bytes of one table entry.
fn entry(disc: &ResidentDisc, time: u32) -> [u16; 4] {
    let player = read(disc, READ_CONTENTS, time);
    let chip = player.machine().board().disc_interface();
    [2, 7, 8, 9].map(|i| chip.memory_word(BUFFER_1 + Q + 2 * i))
}

#[test]
fn cdi_bridge_lists_track_one_and_plain_hides_it_at_the_cdic() {
    let mut volume = boot_volume::boot_volume();
    volume[boot_volume::PVD][8..25].copy_from_slice(b"CD-RTOS CD-BRIDGE");
    let bridge = import_cooked_iso(volume.as_flattened()).unwrap();
    assert!(identify_disc(Some(&bridge)).unwrap().cdi.bridge);
    assert_eq!(entry(&bridge, 0), [1, 0, 2, 0]);
    // Each entry occupies three consecutive lead-in frames.
    assert_eq!(entry(&bridge, 0x0300), [0xa0, 1, 0x20, 0]);

    volume[boot_volume::PVD][..7].copy_from_slice(b"\x01CD-I \x01");
    let plain = import_cooked_iso(volume.as_flattened()).unwrap();
    assert!(identify_disc(Some(&plain)).unwrap().cdi.plain);
    assert_eq!(entry(&plain, 0), [0xa0, 2, 0x10, 0]);
}

#[test]
fn cdi_ready_data_pregap_delivers_the_label_that_the_importer_found() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ready.chd");
    let mut units = vec![[0; 2448]; 2104];
    // The rip starts at 00:02:00 and has exchanged the bytes of each word.
    let raw = &mut units[16][..2352];
    raw[1..11].fill(0xff);
    raw[12..16].copy_from_slice(&[0, 2, 0x16, 2]);
    raw[16..24].copy_from_slice(&[0, 0, 8, 0, 0, 0, 8, 0]);
    raw[24..31].copy_from_slice(b"\x01CD-I \x01");
    raw.chunks_exact_mut(2).for_each(<[u8]>::reverse);
    chd_fixture::synthetic_with_data(
        &path,
        &[
            "TRACK:1 TYPE:AUDIO SUBTYPE:NONE FRAMES:2101 PREGAP:2100 PGTYPE:VMODE2_RAW PGSUB:NONE POSTGAP:0",
        ],
        units.as_flattened(),
    );
    let disc = stream_disc(&path, &ImportOptions::new(), &StreamOptions::default()).unwrap();
    assert!(identify_disc(Some(&disc)).unwrap().cdi.ready);
    assert_eq!(entry(&disc, 0x0300), [0xa0, 1, 0, 0]);
    let player = read(&disc, READ_MODE_2, 0x0002_1600);
    let chip = player.machine().board().disc_interface();
    // The CDIC drops the twelve sync bytes.
    let label = [12, 14, 16, 18].map(|offset| chip.memory_word(BUFFER_1 + offset));
    assert_eq!(label, [0x0143, 0x442d, 0x4920, 0x0100]);
    let mut frame = Frame::default();
    disc.toc().read_normalized(166, &mut frame).unwrap();
    assert_eq!(frame.raw, units[16][..2352]);
}
