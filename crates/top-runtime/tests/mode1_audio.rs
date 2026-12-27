// SPDX-License-Identifier: MPL-2.0
//! Cartridge and disc boots of the same synthetic CD images.

use std::{fs, num::NonZeroU64, path::Path};
use top_content::{ImportOptions, StreamOptions, open_paired_disc};
use top_core::{CD_BIOS_LEN, S32xCdFirmware, S32xFirmware};
use top_host_api::MediaControl;
use top_runtime::{
    MdCdLaunch, build_mdcd_session, firmware,
    mdcd::{MdCdMedia, NoDiscMedia},
    x32cd::X32CdMedia,
};
use top_session::{Format, MdSettings};

fn soundtrack(root: &Path) {
    fs::write(root.join("bios.bin"), vec![0; CD_BIOS_LEN]).unwrap();
    let mut program = [0; 2048];
    program[..16].copy_from_slice(b"SEGA SEGASATURN ");
    fs::write(root.join("program.bin"), program).unwrap();
    fs::write(root.join("audio.bin"), [0x24; 2352]).unwrap();
    fs::write(
        root.join("mixed.cue"),
        "FILE program.bin BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n\
         FILE audio.bin BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    fs::write(
        root.join("audio.cue"),
        "FILE audio.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
}

fn cartridge(header: &[u8; 16]) -> Vec<u8> {
    let mut rom = vec![0; 0x800];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(header);
    rom[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    rom
}

fn assert_mounted(session: &dyn MediaControl) {
    assert!(!session.ejected());
    assert_eq!(session.image_count(), 1);
    assert_eq!(session.image_index(), 0);
}

#[test]
fn mode1_md_mounts_foreign_mixed_and_audio_only_cds() {
    let dir = tempfile::tempdir().unwrap();
    soundtrack(dir.path());
    for (name, tracks) in [("mixed.cue", 2), ("audio.cue", 1)] {
        let prepared = build_mdcd_session(MdCdLaunch {
            settings: &MdSettings::default(),
            rom: &cartridge(b"SEGA MEGA DRIVE "),
            format: Format::Raw,
            tmss: Box::default(),
            svp_path: None,
            save: None,
            cue: &dir.path().join(name),
            streaming: &StreamOptions::default(),
            bios: &dir.path().join("bios.bin"),
            instance: NonZeroU64::MIN,
        })
        .unwrap();
        assert_eq!(prepared.manifest.tracks.len(), tracks);
        assert_mounted(&prepared.session);
    }
}

#[test]
fn mode1_32x_mounts_foreign_mixed_and_audio_only_cds() {
    let dir = tempfile::tempdir().unwrap();
    soundtrack(dir.path());
    let settings = MdSettings::default();
    let (cd, dump) =
        firmware::cd_bios(&dir.path().join("bios.bin"), settings.cd_region().unwrap()).unwrap();
    let firmware = S32xCdFirmware {
        cd,
        adapter: S32xFirmware {
            overlay: Box::new([0; 256]),
            master: Box::new([0; 2048]),
            slave: Box::new([0; 1024]),
        },
    };
    for name in ["mixed.cue", "audio.cue"] {
        let path = dir.path().join(name);
        let disc = open_paired_disc(
            &path,
            None,
            &ImportOptions::new(),
            &StreamOptions::default(),
        )
        .unwrap();
        let mut media = X32CdMedia::new(&settings, firmware.clone(), &dump);
        media.cd = media.cd.with_imported_discs(vec![(path, disc)], 0);
        let session = media
            .mode1_session(&cartridge(b"SEGA 32X        "), Box::default(), None, None)
            .unwrap();
        assert_mounted(&session);
    }
}

#[test]
fn mode2_still_refuses_a_foreign_mixed_cd_and_mode1_runs_host_checks() {
    let dir = tempfile::tempdir().unwrap();
    soundtrack(dir.path());
    let settings = MdSettings::default();
    let bios = dir.path().join("bios.bin");
    let cue = dir.path().join("mixed.cue");
    let options = ImportOptions::new();
    let streaming = StreamOptions::default();
    let error = NoDiscMedia::prepare(&settings, &bios, false)
        .unwrap()
        .with_discs(&cue, &options, &streaming)
        .err()
        .unwrap();
    assert!(error.to_string().contains("Saturn"));

    let error = MdCdMedia::import_checked(&settings, &cue, &bios, &options, &streaming, |_| {
        Err(std::io::Error::other("host refused pairing"))
    })
    .err()
    .unwrap();
    assert_eq!(error.to_string(), "host refused pairing");
}
