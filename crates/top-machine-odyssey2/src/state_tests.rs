// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec, vec::Vec};

use core::num::NonZeroU64;

use top_i8244::CHARACTER_ROM_LEN;
use top_state::file::Directory;

use super::*;
use crate::{
    CARTRIDGE_SPEECH_LEN, CARTRIDGE_SPEECH_MAX_LEN, CHESS_CONSOLE_ROM_LEN, CHESS_ROM_LEN, Key,
    Odyssey2, Odyssey2Ext, SpeechRomLength, VoiceModule, Z80, stick,
};

fn machine(model: Model, cartridge: Option<Cartridge>, fill: u8) -> Machine {
    let characters = CharacterRom([fill; CHARACTER_ROM_LEN]);
    Machine::new(model, Box::new([0; 1024]), characters, cartridge)
}

fn latched() -> Cartridge {
    Cartridge::new(Board::Latched, vec![0; 0x2000]).unwrap()
}

fn with_voice(cartridge: Option<Cartridge>, fill: u8) -> Machine {
    let characters = CharacterRom([0; CHARACTER_ROM_LEN]);
    let port = CartridgePort {
        voice: Some(VoiceModule {
            internal: Box::new([fill; 0x800]),
            rom: Box::new([0; 0x4000]),
        }),
        cartridge,
    };
    Machine::new(Model::Odyssey2, Box::new([0; 1024]), characters, port)
}

fn with_chess(fill: u8) -> Machine {
    let cart = Cartridge::chess(&[0; CHESS_CONSOLE_ROM_LEN], Box::new([fill; CHESS_ROM_LEN]));
    machine(Model::VideopacG7000, Some(cart), 0)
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

    let machine = machine(Model::Odyssey2, None, 0);
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"O2BD"),
            ([1, 0, 0, 0], *b"MC48"),
            ([2, 0, 0, 0], *b"I824"),
            ([3, 0, 0, 0], *b"O2SL"),
            ([4, 0, 0, 0], *b"O2CN"),
            ([5, 0, 0, 0], *b"O2AU"),
        ]
    );
    seen.0.clear();
    let scalars = with_voice(None, 0).scalars();
    Machine::visit(&mut { scalars }, &mut seen).unwrap();
    assert_eq!(
        seen.0[3..],
        [
            ([3, 1, 0, 0], *b"O2VO"),
            ([3, 1, 1, 0], *b"S256"),
            ([3, 1, 2, 0], *b"O2SL"),
            ([4, 0, 0, 0], *b"O2CN"),
            ([5, 0, 0, 0], *b"O2AU"),
        ]
    );
    let mut hashed = Vec::new();
    Machine::scalar_instances(&scalars, |path, tag, _| hashed.push((path, tag)));
    assert_eq!(hashed, seen.0);
    seen.0.clear();
    let chess_scalars = with_chess(0).scalars();
    Machine::visit(&mut { chess_scalars }, &mut seen).unwrap();
    assert_eq!(
        seen.0[3..],
        [
            ([3, 0, 0, 0], *b"O2SL"),
            ([3, 2, 0, 0], *b"O2CH"),
            ([3, 2, 1, 0], Z80::CHUNK),
            ([4, 0, 0, 0], *b"O2CN"),
            ([5, 0, 0, 0], *b"O2AU"),
        ]
    );
    hashed.clear();
    Machine::scalar_instances(&chess_scalars, |path, tag, _| hashed.push((path, tag)));
    assert_eq!(hashed, seen.0);
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |machine: Machine| machine.identity().fingerprint;
    let stock = fingerprint(machine(Model::Odyssey2, None, 0));
    assert_eq!(stock, fingerprint(machine(Model::Odyssey2, None, 0)));
    let standard = Some(Cartridge::new(Board::Standard, vec![0; 0x2000]).unwrap());
    let others = [
        fingerprint(machine(Model::OdysseyBrazil, None, 0)),
        fingerprint(machine(Model::VideopacG7000, None, 0)),
        fingerprint(machine(Model::PhilipsC52, None, 0)),
        fingerprint(machine(Model::Odyssey2, None, 1)),
        fingerprint(machine(Model::Odyssey2, Some(latched()), 0)),
        // The same dump on another board.
        fingerprint(machine(Model::Odyssey2, standard, 0)),
        // The same console with The Voice, and with another ROM in it.
        fingerprint(with_voice(None, 0)),
        fingerprint(with_voice(None, 1)),
        fingerprint(with_voice(Some(latched()), 0)),
        // The C7010 chess module, and with another NSC800 ROM.
        fingerprint(with_chess(0)),
        fingerprint(with_chess(1)),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(*other, stock);
        assert!(!others[..index].contains(other));
    }
    assert!(Machine::resource_table().closed(1));
}

fn refused(machine: &Machine, change: impl FnOnce(&mut Scalars)) {
    let cut = Time::odyssey2(0);
    let mut scalars = machine.scalars();
    assert_eq!(
        Machine::validate_cut(&scalars, &machine.params, cut),
        Ok(())
    );
    change(&mut scalars);
    assert!(Machine::validate_cut(&scalars, &machine.params, cut).is_err());
}

#[test]
fn an_impossible_state_is_refused() {
    let bare = machine(Model::Odyssey2, None, 0);
    refused(&bare, |s| s.slot.bank_latch = 1);
    refused(&bare, |s| s.board.cycle = 60);
    // The beam is not where the time puts it.
    refused(&bare, |s| s.video.half_dot = 1);
    refused(&bare, |s| s.video.line = 1);
    refused(&bare, |s| s.cpu.pc = 0x1000);
    // A sound path that holds another level than the chip drives, or that is
    // ahead of the cut.
    refused(&bare, |s| s.audio.set_level(1_024));
    refused(&bare, |s| {
        s.audio.advance(60 * 44, 945_000_000, false, |_, _| {});
    });
    refused(&bare, |s| s.video.model = top_i8244::Model::I8245);
    // Any latch value is possible on the board that has one.
    let banked = machine(Model::Odyssey2, Some(latched()), 0);
    let mut scalars = banked.scalars();
    scalars.slot.bank_latch = 0xff;
    assert_eq!(Machine::validate(&scalars, &banked.params), Ok(()));
}

#[test]
fn a_state_with_another_slot_module_is_refused() {
    let bare = machine(Model::Odyssey2, None, 0);
    let voice = with_voice(Some(latched()), 0).scalars().voice;
    refused(&bare, |s| s.voice = voice);
    let fitted = with_voice(Some(latched()), 0);
    refused(&fitted, |s| s.voice = None);
    let chess = with_chess(0);
    let chess_state = chess.scalars().chess;
    refused(&bare, |s| s.chess = chess_state);
    refused(&chess, |s| s.chess = None);
    refused(&chess, |s| {
        s.chess.as_mut().unwrap().board.clock = 1;
    });
    refused(&chess, |s| {
        s.chess.as_mut().unwrap().board.board.write_p1(0);
    });
    // The module's level is part of the held output, and the write to the
    // cartridge's latch does not get through.
    refused(&fitted, |s| s.voice.as_mut().unwrap().module.level = 1);
    refused(&fitted, |s| s.slot.bank_latch = 1);
}

#[test]
fn a_voice_held_in_reset_cannot_restore_a_pending_command() {
    let fitted = with_voice(None, 0);
    let mut scalars = fitted.scalars();
    let voice = scalars.voice.as_mut().unwrap();
    voice.module.board.write(&mut voice.speech, 0xaf, 0x85, 0);
    assert!(voice.module.board.held());
    assert_eq!(voice.validate(), Ok(()));
    // Both chunks are valid in isolation, but a reset SP0256 cannot
    // have a command waiting for the next sample.
    assert!(voice.speech.command(5));
    assert_eq!(voice.speech.validate(), Ok(()));
    assert_eq!(
        Machine::validate(&scalars, &fitted.params),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn controls_without_a_contact_are_refused() {
    let mut machine = machine(Model::Odyssey2, None, 0);
    machine.set_key(Key::Digit9, true);
    machine.set_key(Key::Space, true);
    machine.set_joystick(1, 0xff);
    let scalars = machine.scalars();
    assert_eq!(Machine::validate(&scalars, &machine.params), Ok(()));
    assert_eq!(
        scalars.controls.joysticks.bus(0xfb, 0xf1),
        Some(!stick::MASK)
    );
    // Positions 10 and 11 of the matrix have no key.
    let mut bytes = Vec::new();
    scalars.controls.put(&mut Bytes(&mut bytes));
    bytes[1] |= 0x04;
    let mut controls = scalars.controls;
    controls.get(&mut bytes.as_slice()).unwrap();
    refused(&self::machine(Model::Odyssey2, None, 0), |s| {
        s.controls = controls;
    });
}

struct Bytes<'a>(&'a mut Vec<u8>);

impl Put for Bytes<'_> {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_cut_off_the_machine_cycle_is_refused() {
    let machine = machine(Model::Odyssey2, None, 0);
    let mut scalars = machine.scalars();
    scalars.board.cycle = 3;
    scalars.video.half_dot = 1;
    let cut = Time::odyssey2(3);
    assert!(Machine::validate_cut(&scalars, &machine.params, cut).is_err());
    let foreign = Time::md(0);
    let scalars = machine.scalars();
    assert!(Machine::validate_cut(&scalars, &machine.params, foreign).is_err());
}

fn with_speech(voice: bool, fill: Option<u8>) -> Machine {
    let cartridge = Cartridge::new(Board::Standard, vec![0; 0x1000]).unwrap();
    let cartridge = match fill {
        Some(byte) => cartridge
            .with_speech(vec![byte; CARTRIDGE_SPEECH_LEN])
            .unwrap(),
        None => cartridge,
    };
    let port = CartridgePort {
        voice: voice.then(|| VoiceModule {
            internal: Box::new([0; 0x800]),
            rom: Box::new([0; 0x4000]),
        }),
        cartridge: Some(cartridge),
    };
    Machine::new(
        Model::Odyssey2,
        Box::new([0; 1024]),
        CharacterRom([0; CHARACTER_ROM_LEN]),
        port,
    )
}

#[test]
fn a_cartridge_speech_rom_is_bounded_and_part_of_the_identity() {
    let base = || Cartridge::new(Board::Standard, vec![0; 0x1000]).unwrap();
    assert_eq!(base().with_speech(Vec::new()), Err(SpeechRomLength(0)));
    assert_eq!(
        base().with_speech(vec![0; CARTRIDGE_SPEECH_MAX_LEN + 1]),
        Err(SpeechRomLength(CARTRIDGE_SPEECH_MAX_LEN + 1))
    );
    let rom = vec![0x42; CARTRIDGE_SPEECH_LEN];
    assert_eq!(
        base().with_speech(rom.clone()).unwrap().speech(),
        Some(rom.as_slice())
    );
    assert!(
        base()
            .with_speech(vec![0; CARTRIDGE_SPEECH_MAX_LEN])
            .is_ok()
    );

    let cases = [
        (false, None, 3),
        (false, Some(1), 4),
        (false, Some(2), 4),
        (true, None, 5),
        (true, Some(1), 6),
        (true, Some(2), 6),
    ];
    let mut seen = Vec::new();
    for (voice, fill, expected_manifest) in cases {
        let machine = with_speech(voice, fill);
        let fp = machine.identity().fingerprint;
        assert!(
            !seen.contains(&fp),
            "duplicate identity for {voice} {fill:?}"
        );
        seen.push(fp);
        machine
            .params
            .with_file_identity(|id| assert_eq!(id.manifest.len(), expected_manifest));
    }

    let power = |fill: Option<u8>| {
        let cartridge = Cartridge::new(Board::Standard, vec![0; 0x1000]).unwrap();
        let cartridge = match fill {
            Some(byte) => cartridge
                .with_speech(vec![byte; CARTRIDGE_SPEECH_LEN])
                .unwrap(),
            None => cartridge,
        };
        let port = CartridgePort {
            voice: Some(VoiceModule {
                internal: Box::new([0; 0x800]),
                rom: Box::new([0; 0x4000]),
            }),
            cartridge: Some(cartridge),
        };
        Odyssey2::power_on(
            Model::Odyssey2,
            Box::new([0; 1024]),
            CharacterRom([0; CHARACTER_ROM_LEN]),
            port,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let source = power(Some(1));
    let mut scratch = source.state_scratch();
    let (bytes, entries) = source.odyssey2_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let len = source.odyssey2_save_file(&mut file, &mut scratch).unwrap();
    assert!(
        power(Some(1))
            .odyssey2_load_file(&file[..len], &mut scratch, &mut Directory::new(entries))
            .is_ok()
    );
    assert!(
        power(Some(2))
            .odyssey2_load_file(&file[..len], &mut scratch, &mut Directory::new(entries))
            .is_err()
    );
    assert!(
        power(None)
            .odyssey2_load_file(&file[..len], &mut scratch, &mut Directory::new(entries))
            .is_err()
    );
}

#[test]
fn videopac_plus_state_requires_both_chunks_and_valid_chip_registers() {
    let plus = Machine::new_plus(
        PlusModel::Jopac,
        Box::new([0; 1024]),
        CharacterRom([0; CHARACTER_ROM_LEN]),
        ef934x::CharacterRom::EMPTY,
        None,
    );
    let bare = machine(Model::VideopacG7000, None, 0);
    refused(&bare, |s| s.plus = plus.scalars().plus);
    refused(&plus, |s| s.plus = None);
    refused(&plus, |s| s.plus.as_mut().unwrap().chip.x = 64);
    refused(&plus, |s| s.plus.as_mut().unwrap().chip.busy = true);
    let mut paths = Vec::new();
    Machine::scalar_instances(&plus.scalars(), |path, tag, _| paths.push((path, tag)));
    assert_eq!(
        &paths[6..],
        &[([6, 0, 0, 0], *b"O2PL"), ([6, 1, 0, 0], *b"EF93")]
    );
    file::assert_locked_layout(*b"O2PL", 1, file::layout::<PlusBoard>());
    file::assert_locked_layout(*b"EF93", 1, file::layout::<ef934x::Registers>());

    let mut original = plus.scalars();
    let extra = original.plus.as_mut().unwrap();
    extra.board.drive(6, 2);
    extra.chip.ram_b[1023] = 0xfe;
    let mut bytes = Vec::new();
    plus.put_positional(&original, &mut Bytes(&mut bytes));
    assert_eq!(bytes.len(), plus.positional_scalar_len());
    let mut restored = bare.scalars();
    plus.get_positional(&mut restored, &mut bytes.as_slice())
        .unwrap();
    assert_eq!(restored, original);
}
