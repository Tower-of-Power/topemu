// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_intv::{
    cartridge::{Features, JlpConfig, JlpMode, MapDescription, RomSegment},
    jlp,
};

use crate::{Intellivision, IntellivisionExt as _};

use super::*;

const PROFILE: BoardProfile = BoardProfile {
    model: Model::MasterComponent,
    video: VideoStandard::Ntsc,
    voice: false,
    ecs: false,
};

fn launch(profile: BoardProfile, cartridge: Option<Cartridge>, fill: u8) -> Machine {
    let firmware = Firmware {
        executive: vec![0; 4096].into_boxed_slice(),
        grom: vec![fill; 2048].into_boxed_slice(),
        extension: Some(vec![0; 256].into_boxed_slice()),
        ecs_rom: None,
    };
    Machine::power_on(profile, firmware, cartridge).unwrap()
}

fn cartridge(page: Option<u8>) -> Cartridge {
    let standard = MapDescription::standard(0x1000);
    let rom = standard
        .rom
        .iter()
        .map(|segment| RomSegment { page, ..*segment })
        .collect();
    Cartridge::new(
        MapDescription { rom, ..standard },
        vec![0; 0x1000].into_boxed_slice(),
    )
    .unwrap()
}

#[test]
fn every_instance_is_registered_in_path_order() {
    struct Witness(Vec<([u8; 4], [u8; 4])>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            self.0.push((path, schema.tag));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let machine = launch(PROFILE, None, 0);
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"IVBD"),
            ([1, 0, 0, 0], *b"IVCP"),
            ([2, 0, 0, 0], *b"IVST"),
            ([3, 0, 0, 0], *b"AY38"),
            ([4, 0, 0, 0], *b"IVSL"),
            ([7, 1, 0, 0], *b"IVHC"),
            ([7, 2, 0, 0], *b"IVHC"),
            ([8, 0, 0, 0], *b"IVAU"),
        ]
    );
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |machine: Machine| machine.identity().fingerprint;
    let stock = fingerprint(launch(PROFILE, None, 0));
    assert_eq!(stock, fingerprint(launch(PROFILE, None, 0)));
    let sears = BoardProfile {
        model: Model::Sears,
        ..PROFILE
    };
    let others = [
        launch(sears, None, 0),
        launch(PROFILE, None, 1),
        launch(PROFILE, Some(cartridge(None)), 0),
        // The same words on another map.
        launch(PROFILE, Some(cartridge(Some(0))), 0),
    ]
    .map(fingerprint);
    for (index, other) in others.iter().enumerate() {
        assert_ne!(*other, stock);
        assert!(!others[..index].contains(other));
    }
    assert!(Machine::resource_table().closed(1));
}

fn refused(machine: &Machine, change: impl FnOnce(&mut Scalars)) {
    let cut = Time::md(machine.now());
    let mut scalars = machine.scalars();
    assert_eq!(
        Machine::validate_cut(&scalars, machine.params(), cut),
        Ok(())
    );
    change(&mut scalars);
    assert!(Machine::validate_cut(&scalars, machine.params(), cut).is_err());
}

#[test]
fn an_impossible_state_is_refused() {
    let mut machine = launch(PROFILE, Some(cartridge(None)), 0);
    refused(&machine, |s| s.board.reset_vector = false);
    machine.step();
    refused(&machine, |s| s.board.reset_vector = true);
    refused(&machine, |s| s.board.cycles += 1);
    refused(&machine, |s| s.video.frame.cycle += 1);
    refused(&machine, |s| s.video.frame.table_row = 2);
    // No picture and no bus request before the register window ends.
    refused(&machine, |s| s.video.frame.enabled = true);
    refused(&machine, |s| s.video.frame.request_left = 1);
    refused(&machine, |s| s.video.frame.granted = true);
    refused(&machine, |s| s.video.registers.raw[0x2c] = 0x10);
    refused(&machine, |s| s.cpu.registers.flags = 1);
    refused(&machine, |s| s.cpu.micro.step = 1);
    refused(&machine, |s| s.sound.prescaler ^= 1);
    refused(&machine, |s| s.sound.variant = 0);
    refused(&machine, |s| s.audio = PsgMixer::SILENT);
    refused(&machine, |s| s.left.disc = 17);
    refused(&machine, |s| s.right.keys = 0x1000);
    // Pages belong to a mapped cartridge and banks to an Intellicart.
    refused(&machine, |s| s.slot = latches([1; 16], [0; 32]));
    refused(&machine, |s| {
        s.slot = latches([16; 16], top_intv::cartridge::rom::HOME_BANKS);
    });
    let bare = launch(PROFILE, None, 0);
    let paged = latches([1; 16], top_intv::cartridge::rom::HOME_BANKS);
    refused(&bare, |s| s.slot = paged);
    let mut scalars = machine.scalars();
    scalars.slot = paged;
    assert_eq!(Machine::validate(&scalars, machine.params()), Ok(()));
}

/// Latches with any contents, through their wire form.
fn latches(pages: [u8; 16], banks: [u8; 32]) -> Latches {
    let mut value = Latches::COLD;
    let bytes = [pages.as_slice(), &banks].concat();
    value.get(&mut bytes.as_slice()).unwrap();
    value
}

#[test]
fn a_cut_off_the_machine_cycle_is_refused() {
    let machine = launch(PROFILE, None, 0);
    let scalars = machine.scalars();
    for cut in [Time::md(45), Time::md(180), Time::odyssey2(0)] {
        assert!(Machine::validate_cut(&scalars, machine.params(), cut).is_err());
    }
}

fn launch_voice(speech_fill: u8) -> Machine {
    let firmware = Firmware {
        executive: vec![0; 4096].into_boxed_slice(),
        grom: vec![0; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    };
    let profile = BoardProfile {
        voice: true,
        ..PROFILE
    };
    Machine::power_on_with_units(
        profile,
        firmware,
        crate::Units {
            cartridge: None,
            speech_rom: Some(vec![speech_fill; 2048].into_boxed_slice()),
        },
    )
    .unwrap()
}

#[test]
fn every_instance_is_registered_in_path_order_with_voice() {
    struct Witness(Vec<([u8; 4], [u8; 4])>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            self.0.push((path, schema.tag));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let machine = launch_voice(0);
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"IVBD"),
            ([1, 0, 0, 0], *b"IVCP"),
            ([2, 0, 0, 0], *b"IVST"),
            ([3, 0, 0, 0], *b"AY38"),
            ([4, 0, 0, 0], *b"IVSL"),
            ([6, 0, 0, 0], *b"IVVO"),
            ([6, 1, 0, 0], *b"S256"),
            ([7, 1, 0, 0], *b"IVHC"),
            ([7, 2, 0, 0], *b"IVHC"),
            ([8, 0, 0, 0], *b"IVAU"),
        ]
    );
}

#[test]
fn voice_launch_identity_differs_from_stock_and_checks_rom() {
    let stock = launch(PROFILE, None, 0);
    let voice_a = launch_voice(0);
    let voice_b = launch_voice(1);
    assert_eq!(stock.identity().behaviour_epoch, 1);
    assert_eq!(voice_a.identity().behaviour_epoch, 2);
    assert_ne!(stock.identity().fingerprint, voice_a.identity().fingerprint);
    assert_ne!(
        voice_a.identity().fingerprint,
        voice_b.identity().fingerprint
    );
    assert!(voice_a.positional_scalar_len() > stock.positional_scalar_len());

    let firmware = Firmware {
        executive: vec![0; 4096].into_boxed_slice(),
        grom: vec![0; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    };
    let voice_profile = BoardProfile {
        voice: true,
        ..PROFILE
    };
    assert!(matches!(
        Machine::power_on(voice_profile, firmware.clone(), None),
        Err(top_intv::profile::LaunchError::MissingFirmware(
            top_intv::profile::FirmwareRole::SpeechRom
        ))
    ));
    assert!(matches!(
        Machine::power_on_with_units(
            voice_profile,
            firmware,
            crate::Units {
                cartridge: None,
                speech_rom: Some(vec![0; 1024].into_boxed_slice()),
            },
        ),
        Err(top_intv::profile::LaunchError::MissingFirmware(
            top_intv::profile::FirmwareRole::SpeechRom
        ))
    ));
}

#[test]
fn impossible_voice_state_is_refused() {
    let stock = launch(PROFILE, None, 0);
    refused(&stock, |s| s.voice = Some(VoiceScalars::COLD));

    let voice = launch_voice(0);
    refused(&voice, |s| s.voice = None);
    refused(&voice, |s| {
        let bad = [0xffu8; VoiceModuleScalars::WIRE_LEN];
        s.voice
            .as_mut()
            .unwrap()
            .module
            .get(&mut bad.as_slice())
            .unwrap();
    });
    refused(&voice, |s| {
        let bad = [0u8; Sp0256::WIRE_LEN];
        s.voice
            .as_mut()
            .unwrap()
            .speech
            .get(&mut bad.as_slice())
            .unwrap();
    });
}

fn jlp_cartridge(mode: JlpMode, flash_sectors: u16) -> Cartridge {
    let mut map = MapDescription::standard(0x100);
    map.features = Features {
        jlp: JlpConfig {
            mode,
            flash_sectors,
        },
        ..Features::default()
    };
    Cartridge::new(map, vec![0; 0x100].into_boxed_slice()).unwrap()
}

fn launch_jlp(mode: JlpMode, flash_sectors: u16, voice: bool) -> Machine {
    let firmware = Firmware {
        executive: vec![0; 4096].into_boxed_slice(),
        grom: vec![0; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    };
    let profile = BoardProfile { voice, ..PROFILE };
    Machine::power_on_with_units(
        profile,
        firmware,
        crate::Units {
            cartridge: Some(jlp_cartridge(mode, flash_sectors)),
            speech_rom: voice.then(|| vec![0; 2048].into_boxed_slice()),
        },
    )
    .unwrap()
}

#[test]
fn every_instance_is_registered_in_path_order_with_jlp_and_voice() {
    struct Witness(Vec<([u8; 4], [u8; 4])>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            self.0.push((path, schema.tag));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let jlp_only = launch_jlp(JlpMode::Enabled, 1, false);
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut jlp_only.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"IVBD"),
            ([1, 0, 0, 0], *b"IVCP"),
            ([2, 0, 0, 0], *b"IVST"),
            ([3, 0, 0, 0], *b"AY38"),
            ([4, 0, 0, 0], *b"IVSL"),
            ([4, 1, 0, 0], *b"IVJL"),
            ([7, 1, 0, 0], *b"IVHC"),
            ([7, 2, 0, 0], *b"IVHC"),
            ([8, 0, 0, 0], *b"IVAU"),
        ]
    );

    let both = launch_jlp(JlpMode::SwitchableOn, 2, true);
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut both.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"IVBD"),
            ([1, 0, 0, 0], *b"IVCP"),
            ([2, 0, 0, 0], *b"IVST"),
            ([3, 0, 0, 0], *b"AY38"),
            ([4, 0, 0, 0], *b"IVSL"),
            ([4, 1, 0, 0], *b"IVJL"),
            ([6, 0, 0, 0], *b"IVVO"),
            ([6, 1, 0, 0], *b"S256"),
            ([7, 1, 0, 0], *b"IVHC"),
            ([7, 2, 0, 0], *b"IVHC"),
            ([8, 0, 0, 0], *b"IVAU"),
        ]
    );
}

fn jlp_roundtrip_firmware() -> Firmware {
    fn mvii(program: &mut Vec<u16>, reg: u16, value: u16) {
        program.extend([0x0001, 0x02b8 | (reg & 7), value & 0x00ff, value >> 8]);
    }
    const fn mvo(src: u16, ptr: u16) -> u16 {
        0x0240 | ((ptr & 7) << 3) | (src & 7)
    }
    const fn mvi(ptr: u16, dst: u16) -> u16 {
        0x0280 | ((ptr & 7) << 3) | (dst & 7)
    }

    let mut program = Vec::new();
    mvii(&mut program, 4, jlp::RAM_START);
    mvii(&mut program, 0, 0x4242);
    program.push(mvo(0, 4));
    mvii(&mut program, 0, 0x9988);
    program.push(mvo(0, 4));
    mvii(&mut program, 4, 0x9f80);
    mvii(&mut program, 0, 12);
    program.push(mvo(0, 4));
    mvii(&mut program, 0, 34);
    program.push(mvo(0, 4));
    mvii(&mut program, 1, jlp::REG_CRC_ACCUM);
    mvii(&mut program, 0, 0x1357);
    program.push(mvo(0, 1));
    mvii(&mut program, 1, jlp::REG_CRC_DATA);
    mvii(&mut program, 0, 0x2468);
    program.push(mvo(0, 1));
    mvii(&mut program, 1, jlp::REG_RNG);
    program.push(mvi(1, 0));
    mvii(&mut program, 1, jlp::REG_FLASH_RAM_ADDR);
    mvii(&mut program, 0, jlp::RAM_START);
    program.push(mvo(0, 1));
    mvii(&mut program, 1, jlp::REG_FLASH_ROW);
    mvii(&mut program, 0, 0);
    program.push(mvo(0, 1));
    mvii(&mut program, 1, jlp::REG_FLASH_WRITE);
    mvii(&mut program, 0, jlp::MAGIC_FLASH_WRITE);
    program.push(mvo(0, 1));
    program.push(0x0000); // HLT

    let mut executive = vec![0; 4096];
    executive[..program.len()].copy_from_slice(&program);
    Firmware {
        executive: executive.into_boxed_slice(),
        grom: vec![0; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    }
}

#[test]
fn jlp_launch_identity_validation_and_file_roundtrip() {
    let stock = launch(PROFILE, Some(cartridge(None)), 0);
    let jlp_a = launch_jlp(JlpMode::Enabled, 1, false);
    let jlp_b = launch_jlp(JlpMode::Enabled, 2, false);
    let jlp_c = launch_jlp(JlpMode::SwitchableOff, 1, false);
    assert_ne!(stock.identity().fingerprint, jlp_a.identity().fingerprint);
    assert_ne!(jlp_a.identity().fingerprint, jlp_b.identity().fingerprint);
    assert_ne!(jlp_a.identity().fingerprint, jlp_c.identity().fingerprint);
    assert!(jlp_a.positional_scalar_len() > stock.positional_scalar_len());

    refused(&stock, |s| {
        s.jlp = Some(jlp::JlpScalars::cold(JlpConfig {
            mode: JlpMode::Enabled,
            flash_sectors: 1,
        }));
    });
    refused(&jlp_a, |s| s.jlp = None);
    refused(&jlp_a, |s| s.jlp.as_mut().unwrap().rng = 0);
    refused(&jlp_a, |s| s.jlp.as_mut().unwrap().ram_enabled = false);

    // Run a CP1610 program after power-on so JLP RAM, flash, math, CRC, and PRNG
    // are mutated live, then verify full savestate encode/decode round-trip.
    let firmware = jlp_roundtrip_firmware();
    let mut system = Intellivision::power_on(
        PROFILE,
        firmware.clone(),
        Some(jlp_cartridge(JlpMode::SwitchableOn, 1)),
        NonZeroU64::MIN,
    )
    .unwrap();
    crate::run::tests::run_to(&mut system, 1000);
    assert!(system.machine().cpu().halted());
    let expected_crc = jlp::crc16_step(0x1357, 0x2468);
    let next_rng = system.machine().board().peek(jlp::REG_RNG);
    assert_ne!(
        next_rng,
        jlp::JlpScalars::cold(JlpConfig {
            mode: JlpMode::SwitchableOn,
            flash_sectors: 1,
        })
        .peek(
            JlpConfig {
                mode: JlpMode::SwitchableOn,
                flash_sectors: 1,
            },
            jlp::REG_RNG,
        )
        .unwrap()
    );

    let mut scratch = system.state_scratch();
    let (bound, chunks) = system.intv_file_requirements(&mut scratch).unwrap();
    let mut buf = vec![0u8; bound];
    let len = system.intv_save_file(&mut buf, &mut scratch).unwrap();
    buf.truncate(len);

    // Load into a cold JLP system and verify every JLP register and memory block restored.
    let mut target = Intellivision::power_on(
        PROFILE,
        firmware,
        Some(jlp_cartridge(JlpMode::SwitchableOn, 1)),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut dir = top_state::file::Directory::try_new(chunks).unwrap();
    let mut target_scratch = target.state_scratch();
    target
        .intv_load_file(&buf, &mut target_scratch, &mut dir)
        .unwrap();

    let restored = target.machine().board().cartridge().unwrap();
    assert_eq!(restored.read(jlp::RAM_START), Some(0x4242));
    assert_eq!(restored.read(jlp::RAM_START + 1), Some(0x9988));
    assert_eq!(restored.read(0x9f8e), Some(12 * 34));
    assert_eq!(restored.read(jlp::REG_CRC_ACCUM), Some(expected_crc));
    assert_eq!(restored.read(jlp::REG_RNG), Some(next_rng));
    assert_eq!(&restored.flash().unwrap()[0..4], &[0x42, 0x42, 0x99, 0x88]);
}

#[test]
fn ecs_instances_and_validation_with_all_slot_units() {
    let firmware = Firmware {
        executive: vec![0; 4096].into(),
        grom: vec![0; 2048].into(),
        extension: None,
        ecs_rom: Some(vec![0; crate::ECS_ROM_WORDS].into()),
    };
    let profile = BoardProfile {
        ecs: true,
        voice: true,
        ..PROFILE
    };
    let units = crate::Units {
        cartridge: Some(jlp_cartridge(JlpMode::Enabled, 1)),
        speech_rom: Some(vec![0; 2048].into()),
    };
    let machine = Machine::power_on_with_units(profile, firmware, units).unwrap();
    file::assert_locked_layout(ECS_SCHEMA.tag, ECS_SCHEMA.version, file::layout::<Ecs>());
    let mut seen = Vec::new();
    Machine::scalar_instances(&machine.scalars(), |path, tag, _| seen.push((path, tag)));
    assert_eq!(
        &seen[5..10],
        &[
            ([4, 1, 0, 0], *b"IVJL"),
            ([5, 0, 0, 0], *b"IVEC"),
            ([5, 1, 0, 0], *b"AY38"),
            ([6, 0, 0, 0], *b"IVVO"),
            ([6, 1, 0, 0], *b"S256"),
        ]
    );
    refused(&machine, |s| s.ecs = None);
    refused(&machine, |s| s.ecs.as_mut().unwrap().unit.pages[1] = 16);
    refused(&machine, |s| {
        s.ecs.as_mut().unwrap().unit.controllers[1].disc = 17;
    });
    refused(&machine, |s| s.ecs.as_mut().unwrap().unit.keys = 1);
    for (input, invalid) in [(crate::EcsInput::Computer, 7), (crate::EcsInput::Music, 49)] {
        refused(&machine, |s| {
            let unit = &mut s.ecs.as_mut().unwrap().unit;
            unit.input = input;
            unit.keys = 1 << invalid;
        });
        refused(&machine, |s| {
            let unit = &mut s.ecs.as_mut().unwrap().unit;
            unit.input = input;
            unit.controllers[0].keys = 1;
        });
    }
    refused(&machine, |s| s.ecs.as_mut().unwrap().sound.variant = 0);
    refused(&machine, |s| s.ecs.as_mut().unwrap().sound.prescaler ^= 2);
    refused(&launch(PROFILE, None, 0), |s| {
        s.ecs = Some(EcsScalars::default());
    });
}

#[test]
fn pal_identity_separates_from_ntsc_and_validates_pal_cuts() {
    let pal_profile = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    let ntsc = launch(PROFILE, None, 0);
    let pal = launch(pal_profile, None, 0);
    assert_ne!(ntsc.identity().fingerprint, pal.identity().fingerprint);
    assert_eq!(
        pal.identity().fingerprint,
        launch(pal_profile, None, 0).identity().fingerprint
    );
    for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
        let a = launch(
            BoardProfile {
                model,
                video: VideoStandard::Ntsc,
                ..PROFILE
            },
            None,
            0,
        );
        let b = launch(
            BoardProfile {
                model,
                video: VideoStandard::Pal,
                ..PROFILE
            },
            None,
            0,
        );
        assert_ne!(a.identity().fingerprint, b.identity().fingerprint);
    }

    // Cold PAL cut must be on DomainId::Lynx and aligned to 16 ticks.
    let scalars = pal.scalars();
    assert_eq!(
        Machine::validate_cut(&scalars, pal.params(), Time::lynx(0)),
        Ok(())
    );
    for bad in [
        Time::md(0),
        Time::lynx(4),
        Time::lynx(16),
        Time::odyssey2(0),
    ] {
        assert!(Machine::validate_cut(&scalars, pal.params(), bad).is_err());
    }

    // A PAL machine past NTSC's 14,934-cycle frame validates under PAL timing
    // and fails under NTSC timing.
    let mut running = launch(pal_profile, None, 0);
    for _ in 0..17_000 {
        running.cycle();
    }
    let pal_cut = Time::lynx(running.now());
    let running_scalars = running.scalars();
    assert_eq!(running_scalars.video.frame.cycle, 17_000);
    assert_eq!(
        Machine::validate_cut(&running_scalars, running.params(), pal_cut),
        Ok(())
    );
    assert!(Machine::validate(&running_scalars, ntsc.params()).is_err());
    assert!(
        Machine::validate_cut(&running_scalars, running.params(), Time::md(running.now())).is_err()
    );
}
