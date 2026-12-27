// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_state::{
    MemClass, MemId, Pod, Stateful,
    file::{self, Compatibility, Directory, FileMachine, Schema, Visitor},
    xxh64,
};

fn save(system: &System<TvBoy>) -> Vec<u8> {
    let mut scratch = system.state_scratch();
    let (size, _) = system.tvboy_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = system.tvboy_save_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(len);
    bytes
}

fn load(system: &mut System<TvBoy>, bytes: &[u8]) -> Result<file::LoadReport, file::Error> {
    let mut scratch = system.state_scratch();
    let (_, entries) = system.tvboy_file_requirements(&mut scratch)?;
    system.tvboy_load_file(bytes, &mut scratch, &mut Directory::new(entries))
}

fn digest(system: &mut System<TvBoy>) -> u64 {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn locked_instances_and_single_shared_memory_block() {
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
            panic!("no predecessor")
        }
    }

    let system = boot(Hd6801V0P, PROGRAM);
    let mut seen = Witness(Vec::new());
    let mut scalars = system.machine().board().scalars();
    Machine::visit(&mut scalars, &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"TVBD"),
            ([1, 0, 0, 0], *b"M681"),
            ([2, 0, 0, 0], *b"6847"),
            ([4, 0, 0, 0], *b"TVAU"),
            ([5, 0, 0, 0], *b"TVIN"),
        ]
    );
    let mut hashed = Vec::new();
    Machine::scalar_instances(&scalars, |path, tag, _| hashed.push((path, tag)));
    assert_eq!(hashed, seen.0);
    let mut blocks = Vec::new();
    system
        .machine()
        .blocks(|ram| blocks.push((ram.id(), ram.class(), ram.len())));
    assert_eq!(
        blocks,
        [(
            MemId {
                path: [3, 0, 0, 0],
                key: 1
            },
            MemClass::Volatile,
            2048
        )]
    );
    assert_eq!(system.machine().media().map(|(_, len)| len), [4096, 280]);
}

#[test]
fn file_and_slot_replay_each_phase_fetch_pulse_and_decay() {
    let store = 18 * E_TICKS;
    let release = 38 * E_TICKS - CLOCK_TICKS;
    for part in PARTS {
        let mut live = boot(part, PROGRAM);
        live.tvboy_set_button(Button::Left, true).unwrap();
        let mut saved = live.slot();
        let mut recovery = live.slot();
        for at in [
            0,
            1,
            CLOCK_TICKS,
            store + 1,
            store + CLOCK_TICKS + 1,
            SAMPLE_TICKS,
            store + 3 * CLOCK_TICKS,
            store + 3 * CLOCK_TICKS + 1,
            release + 1,
            release + DECAY_TICKS,
            FETCH,
            FETCH + 1,
            ACTIVE + 5 * DOT_TICKS,
            FS,
            FS + 1,
            FS + E_TICKS,
            FS + IRQ_TICKS,
            FS + IRQ_TICKS + 1,
            FIELD_TICKS,
            FIELD_TICKS + 1,
        ] {
            run(&mut live, at);
            let before = digest(&mut live);
            let file = save(&live);
            live.save(&mut saved).unwrap();
            let mut resumed = boot(part, PROGRAM);
            let report = load(&mut resumed, &file).unwrap();
            assert_eq!(report.compatibility, Compatibility::Exact);
            assert!(!report.tainted);
            assert_eq!(digest(&mut resumed), before);
            assert_eq!(save(&resumed), file);
            assert!(resumed.machine().board() == live.machine().board());
            let end = at + 2 * LINE_TICKS + 1;
            let mut expected = Capture::default();
            let mut actual = Capture::default();
            capture(&mut live, &mut recovery, end, &mut expected);
            capture(&mut resumed, &mut recovery, end, &mut actual);
            assert!(actual == expected, "divergent output at {at}");
            assert_eq!(digest(&mut resumed), digest(&mut live));
            live.load(&mut saved).unwrap();
            assert_eq!(digest(&mut live), before);
        }
    }
}

#[test]
fn pending_timer_acknowledgement_survives_file_restore() {
    // The V0P counter write presets FFF8. Let it overflow, read status
    // and save before reading the high counter byte to acknowledge.
    let code = [0x97, 9, 1, 1, 1, 1, 0x96, 8, 0xd6, 9];
    let mut live = boot(Hd6801V0P, &code);
    run(&mut live, 16 * E_TICKS);
    assert_ne!(live.machine().board().mcu().registers().a & 0x20, 0);
    assert_ne!(live.machine().board().peek(8) & 0x20, 0);
    let mut restored = boot(Hd6801V0P, &code);
    load(&mut restored, &save(&live)).unwrap();
    run(&mut live, 19 * E_TICKS);
    run(&mut restored, 19 * E_TICKS);
    assert_eq!(restored.machine().board().peek(8) & 0x20, 0);
    assert!(live.machine().board() == restored.machine().board());
}

#[test]
fn wrong_program_part_mask_or_mask_decoding_cannot_replace_the_machine() {
    let mut source = boot(Mc6801U4, PROGRAM);
    run(&mut source, ACTIVE + 1);
    let file = save(&source);
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let with_mask = |mask, rows| {
        let firmware = Firmware::new(&mask, rows);
        TvBoy::power_on(cartridge(Mc6801U4, PROGRAM), &firmware, NonZeroU64::MIN).unwrap()
    };
    let mut rows = CharacterRows::blank();
    rows.set_glyph(42, [1; 7]);
    for mut destination in [
        boot(Hd6801V0P, PROGRAM),
        boot(Mc6801U4, &[1]),
        with_mask([1; MASK_LEN], CharacterRows::blank()),
        with_mask([0; MASK_LEN], rows),
    ] {
        run(&mut destination, E_TICKS + 7);
        let before = save(&destination);
        assert!(matches!(
            load(&mut destination, &file),
            Err(file::Error::Identity(_) | file::Error::Manifest(_))
        ));
        assert_eq!(destination.load(&mut slot), Err(StateError::Identity));
        assert_eq!(save(&destination), before);
    }
}

// Keep the chunk checksum valid so these files reach semantic validation.
// The first two TVBD fields are tick and oscillator phase origin.
fn change_origin(bytes: &mut [u8], origin: u8) {
    let start = bytes.windows(4).position(|w| w == b"TVBD").unwrap();
    let payload = start + 23;
    let length = u32::from_be_bytes(bytes[payload - 4..payload].try_into().unwrap()) as usize;
    bytes[payload + 7 + 8 + 7] = origin;
    let end = payload + length;
    let checksum = xxh64(0, &bytes[start..end]);
    bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
}

#[test]
fn corrupt_phase_epoch_or_checksum_is_atomic() {
    let mut system = boot(Mc6801U4, PROGRAM);
    run(&mut system, 18 * E_TICKS + 1);
    let original = save(&system);
    run(&mut system, FIELD_TICKS);
    let before = save(&system);
    let epoch = system.debug_epoch();
    for origin in [1, 4] {
        let mut invalid = original.clone();
        change_origin(&mut invalid, origin);
        assert_eq!(
            load(&mut system, &invalid),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );
    }
    let mut invalid = original.clone();
    invalid[6..10].fill(0);
    assert_eq!(
        load(&mut system, &invalid),
        Err(file::Error::Identity("behaviour epoch"))
    );
    let mut invalid = original;
    *invalid.last_mut().unwrap() ^= 1;
    assert!(matches!(
        load(&mut system, &invalid),
        Err(file::Error::Checksum(_))
    ));
    assert_eq!(system.debug_epoch(), epoch);
    assert_eq!(save(&system), before);
}

#[test]
fn restored_prefetch_keeps_the_byte_from_before_a_tied_store() {
    // At E cycle 1436 a store and the prefetch both use address 1000.
    // The setup and store cost 19 cycles, the branch three and each NOP two.
    let mut code = Vec::from([0x86, 0xff, 0x97, 5, 0x86, 0x11, 0xb7, 0x20, 0, 0x20, 0]);
    code.resize(code.len() + (1436 - 19 - 3) / 2, 1);
    code.extend([0x86, 0xc0, 0xb7, 0x10, 0]);
    for part in PARTS {
        let mut original = boot(part, &code);
        run(&mut original, FETCH);
        assert_eq!(original.machine().board().pending_address(), Some(0x1000));
        assert_eq!(original.machine().board().vram()[0], 0);
        run(&mut original, FETCH + 1);
        assert_eq!(original.machine().board().vram()[0], 0xc0);
        let mut resumed = boot(part, &code);
        load(&mut resumed, &save(&original)).unwrap();
        let mut slot = resumed.slot();
        let mut sink = Capture::default();
        capture(&mut resumed, &mut slot, ACTIVE + LINE_TICKS + 1, &mut sink);
        let pixel = |tick| sink.dots.iter().find(|dot| dot.0 == tick).unwrap().1.0 & 0xff;
        assert_eq!(pixel(ACTIVE), u32::from(video::Colour::Green as u8));
        assert_eq!(
            pixel(ACTIVE + LINE_TICKS),
            u32::from(video::Colour::Red as u8)
        );
    }
}
