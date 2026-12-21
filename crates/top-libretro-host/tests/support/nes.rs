// SPDX-License-Identifier: MPL-2.0

use std::{ffi::CString, fs};

use top_host_api::{CoreSession, StateContext, StateSource};
use top_libretro_host::{HostConfig, LoadError, probe_info};
use top_session::{NES_CONSOLE_KEY, NES_OVERSCAN_CROP_KEY, NES_REGION_KEY};

use super::{Audio, PLAY, digest, f6b, hosted_from, library_path, lock, picture, program, run};

const CORE: &str = "TOP_NES_CORE";
const SIDE_LEN: usize = 65_500;

fn write_registers(code: &mut [u8], base: u16, writes: &[(u16, u8)]) {
    let len = writes.len() * 5;
    for (instruction, &(register, value)) in code[..len].chunks_exact_mut(5).zip(writes) {
        let [lo, hi] = register.to_le_bytes();
        instruction.copy_from_slice(&[0xa9, value, 0x8d, lo, hi]);
    }
    let entry = base.to_le_bytes();
    let [lo, hi] = (base + u16::try_from(len).unwrap()).to_le_bytes();
    code[len..len + 3].copy_from_slice(&[0x4c, lo, hi]);
    let vectors = code.len() - 6;
    code[vectors..].copy_from_slice(&[entry[0], entry[1], entry[0], entry[1], entry[0], entry[1]]);
}

fn cartridge() -> Vec<u8> {
    let mut rom = vec![0; 16 + 16_384];
    rom[..5].copy_from_slice(b"NES\x1a\x01");
    write_registers(
        &mut rom[16..],
        0xc000,
        &[
            (0x0000, 0x42),
            (0x4015, 1),
            (0x4000, 0xbf),
            (0x4002, 0xff),
            (0x4003, 0x01),
        ],
    );
    rom
}

// Generated 6502 register-write program from the in-repo FDS session fixture.
// Nonzero PCM depends on the Famicom expansion return path.
fn disk_bios() -> [u8; 8192] {
    let mut bios = [0; 8192];
    write_registers(
        &mut bios,
        0xe000,
        &[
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
        ],
    );
    bios
}

fn disk() -> Vec<u8> {
    let mut image = vec![0; SIDE_LEN * 2];
    for side in image.chunks_exact_mut(SIDE_LEN) {
        side[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        side[56] = 2;
    }
    image[SIDE_LEN + 16] = 1;
    image
}

fn round_trip(core: &mut top_libretro_host::LibretroSession) {
    let mut audio = Audio::default();
    for _ in 0..3 {
        let frame = run(core, PLAY, &mut audio);
        assert!(picture(&frame).height > 0);
    }
    for context in [StateContext::File, StateContext::SameBinary] {
        let state = f6b::serialize(core, context);
        let frame = digest(picture(&run(core, PLAY, &mut audio)));
        assert!(audio.frames.iter().flatten().any(|&sample| sample != 0));
        let pcm = audio.frames.clone();
        let advanced = f6b::serialize(core, context);
        assert_ne!(advanced, state);
        assert_eq!(advanced.len(), state.len());
        core.load_state(context, StateSource::Bytes(&state))
            .unwrap();
        assert_eq!(digest(picture(&run(core, PLAY, &mut audio))), frame);
        assert_eq!(audio.frames, pcm);
        assert_eq!(f6b::serialize(core, context), advanced);
    }
}

#[test]
fn filters_metadata_options_and_media() {
    let _guard = lock();
    // SAFETY: the loopback runner supplies our own freshly built core.
    let metadata = unsafe { probe_info(&library_path(CORE)) }.unwrap();
    assert_eq!(metadata.name, "TopEmu (NES / Famicom / FDS)");
    assert_eq!(metadata.content_types, ["nes", "unf", "unif", "fds", "qd"]);
    assert!(matches!(
        hosted_from(CORE, &program(0), HostConfig::default()),
        Err(LoadError::ContentRefused)
    ));
    assert!(matches!(
        hosted_from("TOP_F6A_CORE", &cartridge(), HostConfig::default()),
        Err(LoadError::ContentRefused)
    ));
    let mut nes = hosted_from(CORE, &cartridge(), HostConfig::default()).unwrap();
    assert!(nes.media().is_none());
    let options = nes.options().schema();
    assert!(
        options
            .iter()
            .any(|option| option.key == NES_REGION_KEY && option.default == "auto")
    );
    assert!(options.iter().all(|option| option.key.starts_with("nes.")));
}

#[test]
fn cartridge_boot_frame_audio_and_state() {
    let _guard = lock();
    let mut nes = hosted_from(
        CORE,
        &cartridge(),
        HostConfig {
            variables: [
                (NES_CONSOLE_KEY.into(), CString::from(c"famicom")),
                (NES_OVERSCAN_CROP_KEY.into(), CString::from(c"off")),
            ]
            .into(),
            ..HostConfig::default()
        },
    )
    .unwrap();
    let av = nes.av_info();
    assert_eq!((av.width, av.height), (256, 240));
    assert_eq!(av.sample_rate.numerator, 48_000);
    round_trip(&mut nes);
    assert_eq!(
        nes.memory_data(top_libretro_abi::RETRO_MEMORY_SYSTEM_RAM)
            .unwrap()[0],
        0x42
    );
}

#[test]
fn disk_boot_frame_audio_and_state() {
    let _guard = lock();
    let directory = tempfile::tempdir().unwrap();
    let bios_path = directory.path().join("disksys.rom");
    let config = || HostConfig {
        system_directory: Some(
            CString::new(directory.path().as_os_str().as_encoded_bytes()).unwrap(),
        ),
        ..HostConfig::default()
    };
    let disk = disk();
    assert!(matches!(
        hosted_from(CORE, &disk, config()),
        Err(LoadError::ContentRefused)
    ));
    fs::write(&bios_path, [0; 8192]).unwrap();
    assert!(matches!(
        hosted_from(CORE, &disk, config()),
        Err(LoadError::ContentRefused)
    ));
    fs::write(bios_path, disk_bios()).unwrap();

    let mut fds = hosted_from(CORE, &disk, config()).unwrap();
    let media = fds.media().unwrap();
    assert_eq!(media.image_count(), 2);
    assert_eq!(media.image_index(), 0);
    assert!(media.set_image_index(1).is_err());
    media.set_ejected(true).unwrap();
    assert!(media.ejected());
    media.set_image_index(1).unwrap();
    media.set_ejected(false).unwrap();
    assert!(!media.ejected());
    assert_eq!(media.image_index(), 1);
    round_trip(&mut fds);
    assert_eq!(fds.media().unwrap().image_index(), 1);
}
