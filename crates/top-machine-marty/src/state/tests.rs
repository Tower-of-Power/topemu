// SPDX-License-Identifier: MPL-2.0
use alloc::{format, vec, vec::Vec};
use core::num::NonZeroU64;

use top_marty::clock::{CPU, FIELD, MICROSECOND};
use top_state::file::{Directory, FillProfile, MediaPolicy};
use top_state::{Scratch, Slot, Synced};

use super::*;
use crate::board::tests::{DEMAND, SINGLE};
use crate::disk::Disk;
use crate::disk::tests::{check_read, image, writing, writing_launch};
use crate::machine::tests::{assert_same, copies, everything, run, show, show_launch};
use crate::testing::{Code, Log, launch, peek};

fn machine() -> Machine {
    Machine::new(launch(&[(0, &Code::default())])).unwrap()
}

#[test]
fn every_instance_is_registered_in_path_order() {
    #[derive(Default)]
    struct Witness(Vec<([u8; 4], [u8; 4])>, Vec<([u8; 4], u16, u64)>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            self.0.push((path, schema.tag));
            self.1
                .push((schema.tag, schema.version, file::layout::<T>()));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let mut seen = Witness::default();
    Machine::visit(&mut machine().scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"MTBD"),
            ([1, 0, 0, 0], *b"I386"),
            ([1, 1, 0, 0], *b"MTST"),
            ([2, 0, 0, 0], *b"MTIC"),
            ([3, 0, 0, 0], *b"MTTM"),
            ([4, 0, 0, 0], *b"MTDM"),
            ([5, 0, 0, 0], *b"MTVD"),
            ([5, 1, 0, 0], *b"MTSP"),
            ([6, 0, 0, 0], *b"MTSN"),
            ([6, 1, 0, 0], *b"OPN2"),
            ([6, 2, 0, 0], *b"MTPC"),
            ([6, 3, 0, 0], *b"M878"),
            ([6, 3, 1, 0], *b"M878"),
            ([7, 0, 0, 0], *b"MTCD"),
            ([8, 0, 0, 0], *b"MTFD"),
            ([8, 1, 0, 0], *b"MTDK"),
            ([9, 0, 0, 0], *b"MTPO"),
            ([9, 1, 0, 0], *b"MTPU"),
            ([9, 2, 0, 0], *b"MTPU"),
            ([10, 0, 0, 0], *b"MTKC"),
            ([10, 1, 0, 0], *b"MTKB"),
            ([12, 0, 0, 0], *b"MTCS"),
            ([13, 1, 0, 0], *b"MTRT"),
        ]
    );
    let row = |&(tag, version, digest): &([u8; 4], u16, u64)| {
        format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag))
    };
    let rows: Vec<_> = seen.1.iter().map(row).collect();
    let locks = [
        include_str!("../../../../schemas/marty.lock"),
        include_str!("../../../../schemas/shared.lock"),
        include_str!("../../../../schemas/md.lock"),
    ];
    for row in &rows {
        let registered = |lock: &&str| lock.lines().any(|line| line == row);
        assert!(locks.iter().any(registered), "{rows:#?}");
    }
    let car = Machine::new(crate::testing::launch_model(Model::Car, &[])).unwrap();
    let mut car_seen = Witness::default();
    car.visit_configured(&mut car.scalars(), &mut car_seen)
        .unwrap();
    seen.0[0].1 = *b"MTCB";
    seen.0.retain(|(path, _)| path[0] != 8);
    assert_eq!(car_seen.0, seen.0);
    assert!(locks[0].lines().any(|line| line == row(&car_seen.1[0])));
    car.blocks(|block| assert_ne!(block.id().path[0], 8));
}

#[test]
fn car_marty_slots_and_files_are_bound_to_the_board_even_with_identical_images() {
    let start = |model| {
        let mut code = Code::default();
        code.start().bytes(&[0xf4]);
        let input = crate::testing::launch_model(model, &[(0, &code)]);
        synced(Machine::new(input).unwrap())
    };
    for (model, other) in [(Model::Car, Model::Console), (Model::Console, Model::Car)] {
        let mut source = start(model);
        run_synced(&mut source, 500 * MICROSECOND, &mut Log::default());
        assert!(source.sys.board.memory.volatile_mut()[0].set(0x500, 0x37));
        let mut slot = Slot::new(&source, source.sys.scalars());
        top_state::save(&mut source, &mut slot).unwrap();
        let mut wrong = start(other);
        let before = everything(&wrong.sys);
        assert_eq!(
            top_state::load(&mut wrong, &mut slot),
            Err(StateError::Identity)
        );
        assert!(matches!(
            restore_file(&source, &mut wrong),
            Err(file::Error::Identity(_) | file::Error::Newer)
        ));
        assert_same(&everything(&wrong.sys), &before, "foreign board");
        let mut same = start(model);
        restore_file(&source, &mut same).unwrap();
        assert_eq!(same.sys.main_ram()[0x500], 0x37);
        assert!(same.sys.board.memory.volatile_mut()[0].set(0x500, 0));
        top_state::load(&mut same, &mut slot).unwrap();
        assert_eq!(same.sys.main_ram()[0x500], 0x37);
        assert_eq!(same.sys.model(), model);
    }
}

#[test]
fn car_marty_refuses_a_disk_card_or_active_drive_state() {
    let car = || crate::testing::launch_model(Model::Car, &[]);
    let mut input = car();
    input.floppy = Some(Disk::from(image(3)));
    assert!(matches!(
        Machine::new(input),
        Err(StateError::IncompatibleOption(_))
    ));
    let mut input = car();
    input.ram = RamSize::Expanded;
    assert!(matches!(
        Machine::new(input),
        Err(StateError::IncompatibleOption(_))
    ));
    let machine = Machine::new(car()).unwrap();
    let good = machine.scalars();
    assert_eq!(Machine::validate(&good, &machine.params), Ok(()));
    let mut changed = good;
    changed.floppy.write(0x0202, 0x12);
    assert_eq!(
        Machine::validate(&changed, &machine.params),
        Err(StateError::InvalidScalar)
    );
    let mut changed = good;
    changed.disk = Disk::from(image(3)).scalars();
    assert_eq!(
        Machine::validate(&changed, &machine.params),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn the_blocks_are_the_memories_of_the_console() {
    let mut blocks = Vec::new();
    machine().blocks(|block| blocks.push((block.id().path, block.id().key, block.len())));
    let record = crate::step::Steps::<Cpu>::RECORD_SIZE;
    let expected = [
        ([0, 0, 0, 0], 1, 0x20_0000),
        ([0, 0, 0, 0], 2, 0x2_0000),
        ([1, 1, 0, 0], 1, record),
        ([5, 0, 0, 0], 1, 0x8_0000),
        ([6, 2, 0, 0], 1, 0x1_0000),
        ([8, 1, 0, 0], 1, 2_334_458),
        ([13, 0, 0, 0], 1, 0x2000),
        ([13, 0, 0, 0], 2, 0x6000),
    ];
    assert_eq!(blocks, expected);
    // The row of ADR-0071, section 5.4: more than 4 MiB.
    assert_eq!(blocks.iter().map(|block| block.2).sum::<usize>() >> 20, 4);
}

fn restore_file(source: &Synced<Machine>, into: &mut Synced<Machine>) -> Result<(), file::Error> {
    let mut scratch = Scratch::new(source.sys.scalars());
    let (file, chunks) = source.sys.params.with_file_identity(|id| {
        let (bytes, chunks) = file::buffer_requirements(source, id, &mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let len = file::encode(source, id, &mut file, &mut scratch).unwrap();
        file.truncate(len);
        (file, chunks)
    });
    let mut directory = Directory::new(chunks);
    into.sys.params.detached().with_file_identity(|id| {
        file::decode(
            into,
            id,
            &file,
            &mut scratch,
            &mut directory,
            MediaPolicy::Require,
        )
        .map(|_| ())
    })
}

#[test]
fn ram_block_length_is_checked_even_when_the_file_claims_the_right_size() {
    let mut into = synced(machine());
    let mut input = launch(&[]);
    input.ram = RamSize::Expanded;
    let mut writer = Machine::new(input).unwrap();
    // A malformed file with valid chunk checksums. Only the identity claims
    // the standard configuration. The main block still contains 4 MiB.
    writer.params = into.sys.params.detached();
    assert!(writer.board.memory.volatile_mut()[0].set(0, 0x42));
    let source = synced(writer);
    let main = file::Key {
        tag: *b"MEM\x01",
        path: [0; 4],
        kind: 2,
    };
    assert_eq!(
        restore_file(&source, &mut into),
        Err(file::Error::Payload(main, StateError::Layout))
    );
    assert_eq!(into.sys.main_ram()[0], 0);
    assert_eq!(into.sys.main_ram().len(), 0x20_0000);
}

#[test]
fn ram_slots_and_files_keep_the_last_word_and_refuse_another_size() {
    let start = |ram| {
        let mut input = launch(&[]);
        input.ram = ram;
        synced(Machine::new(input).unwrap())
    };
    for (ram, other) in [
        (RamSize::Standard, RamSize::Expanded),
        (RamSize::Expanded, RamSize::Standard),
    ] {
        let mut source = start(ram);
        let last = ram.bytes() - 2;
        let [main, _] = source.sys.board.memory.volatile_mut();
        assert!(main.write(0, &[0x35]));
        assert!(main.write(last as usize, &[0xcd, 0xab]));
        let mut slot = Slot::new(&source, source.sys.scalars());
        top_state::save(&mut source, &mut slot).unwrap();
        let mut wrong = start(other);
        assert_eq!(
            top_state::load(&mut wrong, &mut slot),
            Err(StateError::Identity)
        );
        assert_eq!(
            restore_file(&source, &mut wrong),
            Err(file::Error::Identity("composition"))
        );
        assert!(wrong.sys.main_ram().iter().all(|byte| *byte == 0));
        assert_eq!(wrong.sys.main_ram().len(), other.bytes() as usize);

        let mut same = start(ram);
        restore_file(&source, &mut same).unwrap();
        assert_eq!(peek(same.sys.memory(), last), 0xabcd);
        assert!(same.sys.board.memory.volatile_mut()[0].write(last as usize, &[0; 2]));
        top_state::load(&mut same, &mut slot).unwrap();
        assert_eq!(peek(same.sys.memory(), last), 0xabcd);
    }
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |change: fn(&mut Launch)| {
        let mut launch = launch(&[(0, &Code::default())]);
        change(&mut launch);
        Machine::new(launch).unwrap().identity().fingerprint
    };
    let stock = fingerprint(|_| {});
    assert_eq!(stock, fingerprint(|_| {}));
    let changes: [fn(&mut Launch); 4] = [
        |launch| *launch = self::launch(&[(0, Code::default().bytes(&[1]))]),
        |launch| launch.serial_rom[0] ^= 1,
        |launch| launch.power.seed = 1,
        |launch| launch.power.profile = FillProfile::Ones,
    ];
    for (index, change) in changes.into_iter().enumerate() {
        assert_ne!(stock, fingerprint(change), "{index}");
    }
    // The player can change these, so a state brings its own.
    let changes: [fn(&mut Launch); 4] = [
        |launch| launch.battery.settings = vec![1; 0x2000].try_into().ok(),
        |launch| launch.units.swap(0, 1),
        |launch| launch.battery.backup = vec![1; 0x6000].try_into().ok(),
        |launch| {
            launch.clock = top_marty::rtc::Start::Kept {
                chip: top_marty::rtc::Kept {
                    digits: [0; 13],
                    divider: 5,
                    armed: false,
                },
                away: 5,
            };
        },
    ];
    for (index, change) in changes.into_iter().enumerate() {
        assert_eq!(stock, fingerprint(change), "{index}");
    }
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn the_memories_hold_the_fill_of_the_launch() {
    let mut launch = launch(&[(0, &Code::default())]);
    launch.power = PowerOn::default();
    let machine = Machine::new(launch).unwrap();
    let power = PowerOn::default();
    let video = machine.board.video.vram.bytes();
    assert_eq!(video[0x4_1234], power.byte([5, 0, 0, 0], 1, 1, 0x4_1234));
    let main = peek(machine.memory(), 0x1234).to_le_bytes();
    assert_eq!(main[0], power.page_byte([0; 4], 1, 1, 0x1234));
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Whether some change of one byte makes a value that can be read, but that no
/// machine has.
fn is_checked<T: Pod>(mut set: impl FnMut(&mut Scalars, T), value: T) -> bool {
    let mut bytes = Bytes(Vec::new());
    value.put(&mut bytes);
    let params = Parameters::new(&launch(&[(0, &Code::default())]));
    let good = machine().scalars();
    let flips = (0..bytes.0.len()).flat_map(|index| [(index, 0xff), (index, 1)]);
    flips.into_iter().any(|(index, bits)| {
        let mut bytes = bytes.0.clone();
        bytes[index] ^= bits;
        let (mut changed, mut scalars) = (value, good);
        if changed.get(&mut &bytes[..]).is_err() {
            return false;
        }
        set(&mut scalars, changed);
        Machine::validate(&scalars, &params).is_err()
    })
}

#[test]
fn every_unit_is_checked() {
    let s = machine().scalars();
    assert_eq!(Machine::validate(&s, &machine().params), Ok(()));
    macro_rules! check {
        ($($($field:ident).+),+ $(,)?) => {
            $(assert!(
                is_checked(|s, value| s.$($field).+ = value, s.$($field).+),
                stringify!($($field).+)
            );)+
        };
    }
    check!(
        board.latches,
        board.system,
        board.bus,
        cpu,
        steps,
        interrupts,
        timers.channels,
        timers.interval,
        dma,
        video.crtc,
        video.output,
        video.planes,
        video.mask,
        video.line,
        sprites,
        sound.mixer,
        sound.fm,
        opn2,
        pcm,
        volume0,
        volume1,
        cd,
        floppy,
        disk,
        unit1,
        unit2,
        keyboard_port,
        card,
        rtc,
    );
    let keyboard = Keyboard::POWER_ON;
    assert!(is_checked(|s, value| s.keyboard = Some(value), keyboard));
}

/// A state file can hold anything. What passes the check runs, or the machine
/// reports a fault.
fn check_damage(mut machine: Machine, reached: u64) {
    run(&mut machine, reached, &mut Log::default());
    let good = machine.scalars();
    let mut bytes = Bytes(Vec::new());
    good.put(&mut bytes);
    let mut accepted = 0;
    for index in 0..bytes.0.len() {
        for bits in [0x01, 0x80, 0xff] {
            let mut scalars = good;
            bytes.0[index] ^= bits;
            let read = scalars.get(&mut &bytes.0[..]).is_ok();
            bytes.0[index] ^= bits;
            if read && Machine::validate(&scalars, &machine.params).is_ok() {
                accepted += 1;
                machine.load_scalars(&scalars);
                let end = scalars.board.reached + 20 * MICROSECOND;
                let _ = machine.run(end, &mut Log::default());
            }
        }
    }
    assert!(accepted > 100, "{accepted}");
}

#[test]
fn a_damaged_state_is_refused_or_runs() {
    check_damage(show(), 7 * FIELD / 4);
}

#[test]
fn a_damaged_transfer_is_refused_or_runs() {
    let machine = copies(DEMAND);
    let middle = machine.time() + 1000 * MICROSECOND;
    check_damage(machine, middle);
}

#[test]
fn the_place_in_the_picture_is_checked() {
    let mut machine = show();
    run(&mut machine, 7 * FIELD / 4, &mut Log::default());
    let good = machine.scalars();
    let params = &machine.params;
    assert_eq!(Machine::validate(&good, params), Ok(()));
    let given = |rows: u16, start: u64, interlaced: bool| {
        let mut bytes = Bytes(Vec::new());
        rows.put(&mut bytes);
        start.put(&mut bytes);
        interlaced.put(&mut bytes);
        let mut s = good;
        s.video.given.get(&mut &bytes.0[..]).unwrap();
        Machine::validate(&s, params).is_ok()
    };
    assert!(given(0, 0, false) && given(1, FIELD, true) && given(262, 2 * FIELD - 1, false));
    assert!(!given(0, 0, true) && !given(0, FIELD, false));
    assert!(!given(u16::MAX, FIELD, false));
    assert!(!given(1, FIELD - 1, false) && !given(1, 2 * FIELD, false));
    for clock in [1 << 17, u32::MAX] {
        let mut s = good;
        s.video.clock = clock;
        assert!(Machine::validate(&s, params).is_err());
    }
}

#[test]
fn a_state_belongs_to_the_cut_of_its_run() {
    let mut machine = show();
    let params = Parameters::new(&launch(&[]));
    let check = |s: &Scalars, cut| Machine::validate_cut(s, &params, cut);
    let marty = Time::marty;
    assert_eq!(check(&machine.scalars(), marty(0)), Ok(()));
    let reached = 1000 * CPU + 1;
    run(&mut machine, reached, &mut Log::default());
    let s = machine.scalars();
    assert_eq!(check(&s, marty(reached)), Ok(()));
    for cut in [
        marty(reached - 1),
        marty(reached + 1),
        Time::pippin(reached),
    ] {
        assert!(check(&s, cut).is_err(), "{cut:?}");
    }
    // The devices stand elsewhere, or there is no such time.
    for other in [reached + 1, reached - 1, u64::MAX] {
        let mut s = s;
        s.board.reached = other;
        assert!(check(&s, marty(other)).is_err(), "{other}");
    }
}

#[test]
fn a_state_needs_the_floppy_that_it_had() {
    let start = |fill: Option<u8>, protected| {
        let mut launch = launch(&[(0, &Code::default())]);
        launch.floppy = fill.map(|fill| Disk::new(image(fill), protected));
        Machine::new(launch).unwrap()
    };
    let fills = [None, Some(1), Some(2)].into_iter();
    let machines: Vec<_> = fills.map(|fill| start(fill, false)).collect();
    for (index, machine) in machines.iter().enumerate() {
        let s = machine.scalars();
        assert_eq!(Machine::validate(&s, &machine.params), Ok(()));
        // The floppy is not part of the identity.
        assert_eq!(
            machine.identity().fingerprint,
            machines[0].identity().fingerprint
        );
        for (other, machine) in machines.iter().enumerate() {
            // An empty/filled mismatch fails before file admission, with the
            // same diagnosis. A compatible in-memory slot needs no tag check.
            let same_kind = (index == 0) == (other == 0);
            let mismatch = Err(StateError::IncompatibleOption(OTHER_FLOPPY));
            assert_eq!(
                machine.validate_attachments(&s),
                if same_kind { Ok(()) } else { mismatch },
                "validate_attachments {index} {other}"
            );
            // admits_file checks the floppy tag.
            let expected = if index == other { Ok(()) } else { mismatch };
            assert_eq!(
                machine.admits_file(&s),
                expected,
                "admits_file {index} {other}"
            );
        }
    }
    // The switch of the player comes with the state.
    let protected = start(Some(1), true).scalars();
    assert_eq!(machines[1].validate_attachments(&protected), Ok(()));
    assert_eq!(machines[1].admits_file(&protected), Ok(()));
    // The drive and the floppy of a state do not agree.
    let mut mixed = machines[1].scalars();
    mixed.floppy = machines[0].scalars().floppy;
    assert_eq!(
        machines[1].validate_attachments(&mixed),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn a_file_of_another_floppy_is_refused_and_a_slot_load_ignores_the_tag() {
    let start = |fill: u8| {
        let mut launch = launch(&[(0, &Code::default())]);
        launch.floppy = Some(Disk::new(image(fill), false));
        synced(Machine::new(launch).unwrap())
    };
    let mut source = start(1);
    let mut scratch = Scratch::new(source.sys.scalars());
    let (bytes, chunks) = source
        .sys
        .params
        .with_file_identity(|id| file::buffer_requirements(&source, id, &mut scratch))
        .unwrap();
    let mut buffer = vec![0; bytes];
    let length = source
        .sys
        .params
        .with_file_identity(|id| file::encode(&source, id, &mut buffer, &mut scratch))
        .unwrap();
    let mut directory = Directory::new(chunks);
    let mut decode = |into: &mut Synced<Machine>| {
        let params = into.sys.params.detached();
        params.with_file_identity(|id| {
            let (input, policy) = (&buffer[..length], MediaPolicy::Require);
            file::decode(into, id, input, &mut scratch, &mut directory, policy)
        })
    };

    // Another floppy of the same kind is refused by admits_file and leaves the machine untouched.
    let mut other = start(2);
    let before = everything(&other.sys);
    assert_eq!(
        decode(&mut other),
        Err(file::Error::Scalar(StateError::IncompatibleOption(
            OTHER_FLOPPY
        )))
    );
    assert_same(&everything(&other.sys), &before, "other floppy refused");

    // The same floppy loads cleanly.
    let mut same = start(1);
    assert!(decode(&mut same).is_ok());
    assert_same(
        &everything(&same.sys),
        &everything(&source.sys),
        "same floppy",
    );

    // Also confirm rewind across a run on the same machine loads cleanly.
    let mut slot = Slot::new(&source, source.sys.scalars());
    top_state::save(&mut source, &mut slot).unwrap();
    // Runtime floppy swap is not implemented yet in top-machine-marty, so
    // check directly that top_state::load checks validate_attachments and not
    // admits_file: a same-kind slot loads even when the floppy tag differs.
    assert_eq!(top_state::load(&mut other, &mut slot), Ok(()));
    assert_eq!(top_state::load(&mut source, &mut slot), Ok(()));
}

#[test]
fn a_restored_write_is_the_same_write() {
    let end = writing().time() + 3000 * MICROSECOND;
    check_slots(writing, end, 1 << 18);
}

#[test]
fn a_file_from_inside_a_write_goes_on_in_another_machine() {
    let mut source = synced(writing());
    let written = source.sys.disk().unwrap().writes();
    let mut scratch = Scratch::new(source.sys.scalars());
    let params = source.sys.params.detached();
    let (bytes, chunks) = params
        .with_file_identity(|id| file::buffer_requirements(&source, id, &mut scratch))
        .unwrap();
    let mut buffer = vec![0; bytes];
    let length = params
        .with_file_identity(|id| file::encode(&source, id, &mut buffer, &mut scratch))
        .unwrap();
    // The floppy has bytes of 7 only: none of its sectors is in the file.
    assert!(!buffer[..length].windows(64).any(|bytes| bytes == [7; 64]));

    let mut start = writing_launch();
    let mut other = synced(Machine::new(start).unwrap());
    let mut directory = Directory::new(chunks);
    let mut load = |into: &mut Synced<Machine>| {
        params.with_file_identity(|id| {
            let (input, policy) = (&buffer[..length], MediaPolicy::Require);
            file::decode(into, id, input, &mut scratch, &mut directory, policy).map(|_| ())
        })
    };
    load(&mut other).unwrap();
    assert_eq!(other.sys.disk().unwrap().writes(), written);
    check_read(&mut other.sys);
    check_read(&mut source.sys);
    assert_same(&everything(&other.sys), &everything(&source.sys), "the end");

    // An empty drive refuses it and stays as it was.
    start = writing_launch();
    start.floppy = None;
    let mut empty = synced(Machine::new(start).unwrap());
    let before = everything(&empty.sys);
    assert!(load(&mut empty).is_err());
    assert_same(&everything(&empty.sys), &before, "refused");
}

fn synced(machine: Machine) -> Synced<Machine> {
    let (identity, cut) = (machine.identity(), Time::marty(machine.time()));
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(cut);
    synced
}

fn run_synced(machine: &mut Synced<Machine>, target: u64, log: &mut Log) {
    run(&mut machine.sys, target, log);
    machine.set_cut(Time::marty(target));
}

/// Run a machine to `end` with cuts. At each one, save, run ahead, and load.
fn check_slots(start: fn() -> Machine, end: u64, largest: u64) {
    let (mut whole, mut expected) = (start(), Log::default());
    run(&mut whole, end, &mut expected);

    let (mut machine, mut log) = (synced(start()), Log::default());
    let mut slot = Slot::new(&machine, machine.sys.scalars());
    let (mut random, mut target) = (1_u64, machine.sys.time());
    let mut open = 0;
    while target < end {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        target = end.min(target + 1 + (random >> 33) % largest);
        run_synced(&mut machine, target, &mut log);
        let wake = machine.sys.board.wake();
        let before = machine.sys.scalars();
        open += u32::from(machine.sys.steps.boundary().is_none());
        top_state::save(&mut machine, &mut slot).unwrap();
        run_synced(&mut machine, target + largest, &mut Log::default());
        top_state::load(&mut machine, &mut slot).unwrap();
        assert_eq!(machine.sys.time(), target);
        assert!(machine.sys.board.wake() >= target.min(wake));
        let after = machine.sys.scalars();
        assert!(hashes(&before) == hashes(&after), "cut at {target}");
    }
    assert!(open > 10, "{open}");
    assert_same(&everything(&machine.sys), &everything(&whole), "the state");
    assert_same(&log, &expected, "picture and sound");
}

fn hashes(s: &Scalars) -> Vec<u64> {
    let mut hashes = Vec::new();
    Machine::scalar_instances(s, |_, _, hash| hashes.push(hash));
    hashes
}

#[test]
fn a_restored_run_is_the_same_run() {
    check_slots(show, FIELD + FIELD / 5, 1 << 23);
}

#[test]
fn a_restored_transfer_is_the_same_transfer() {
    /// The board starts at a tick that its devices have seen already. The first
    /// run puts it at its place.
    fn start<const MODE: u8>() -> Machine {
        let mut machine = copies(MODE);
        let next = machine.time() + 1;
        run(&mut machine, next, &mut Log::default());
        machine
    }
    let end = start::<SINGLE>().time() + 1500 * MICROSECOND;
    let starts: [fn() -> Machine; 2] = [start::<SINGLE>, start::<DEMAND>];
    for start in starts {
        check_slots(start, end, 1 << 18);
    }
}

#[test]
fn a_state_file_opens_in_another_machine() {
    let mut source = synced(show());
    let mut log = Log::default();
    let mut target = FIELD / 2;
    run_synced(&mut source, target, &mut log);
    // The next handler has a step that is open at one of these cuts.
    while source.sys.steps.boundary().is_some() {
        assert!(target < FIELD, "no step is open");
        target += 5 * CPU + 1;
        run_synced(&mut source, target, &mut log);
    }
    let params = Parameters::new(&launch(&[]));
    // The programs are equal, so are the identities.
    let same = |s: &Synced<Machine>| s.sys.params.fingerprint;
    // The battery of the other console kept other things.
    let mut start = show_launch();
    start.battery.settings = vec![0x11; 0x2000].try_into().ok();
    start.battery.backup = vec![0x22; 0x6000].try_into().ok();
    start.clock = top_marty::rtc::Start::Kept {
        chip: top_marty::rtc::Kept {
            digits: [1; 13],
            divider: 999,
            armed: true,
        },
        away: 0,
    };
    let mut other = synced(Machine::new(start).unwrap());
    assert_eq!(same(&source), same(&other));
    assert_ne!(same(&source), params.fingerprint);

    let mut scratch = Scratch::new(source.sys.scalars());
    let (bytes, chunks) = source
        .sys
        .params
        .with_file_identity(|id| file::buffer_requirements(&source, id, &mut scratch))
        .unwrap();
    let mut buffer = vec![0; bytes];
    let length = source
        .sys
        .params
        .with_file_identity(|id| file::encode(&source, id, &mut buffer, &mut scratch))
        .unwrap();

    run_synced(&mut other, 2 * FIELD, &mut Log::default());
    let mut directory = Directory::new(chunks);
    let mut load = |into: &mut Synced<Machine>, params: &Parameters| {
        params.with_file_identity(|id| {
            let input = &buffer[..length];
            let policy = MediaPolicy::Require;
            file::decode(into, id, input, &mut scratch, &mut directory, policy).map(|_| ())
        })
    };
    let own = Parameters { ..show().params };
    load(&mut other, &own).unwrap();
    assert_eq!(other.cut(), Time::marty(target));
    assert_same(&everything(&other.sys), &everything(&source.sys), "loaded");
    let battery = |s: &Synced<Machine>| {
        let kept = s.sys.memory().battery_backed();
        (kept.map(|block| block.bytes().to_vec()), *s.sys.clock())
    };
    assert_same(&battery(&other), &battery(&source), "battery");
    let end = 2 * FIELD;
    let mut other_log = Log::default();
    run_synced(&mut other, end, &mut other_log);
    log = Log::default();
    run_synced(&mut source, end, &mut log);
    assert_same(&everything(&other.sys), &everything(&source.sys), "the run");
    assert_same(&other_log, &log, "picture and sound");

    // A console with another program refuses it.
    let mut stranger = synced(Machine::new(launch(&[])).unwrap());
    let params = Parameters::new(&launch(&[]));
    assert!(load(&mut stranger, &params).is_err());
}

#[test]
fn enhancements_act_individually_and_bind_machine_and_file_identity() {
    use crate::{CdSpeed, CpuClock};

    // 1. Sprite limit off: program enables 300 sprites (first = 724).
    // On stock hardware 300 entries take > 1 field so busy stays set at 2 * FIELD - 1;
    // with sprite_limit_off = true, all 300 complete well before 2 * FIELD - 1.
    let mut sprite_code = Code::default();
    let [low, high] = (1024u16 - 300).to_le_bytes();
    sprite_code
        .start()
        .out(0x0450, 0)
        .out(0x0452, low)
        .out(0x0450, 1)
        .out(0x0452, 0x80 | high)
        .wait_for_ever();
    let run_sprites = |sprite_limit_off: bool| {
        let mut input = launch(&[(0, &sprite_code)]);
        input.enhancements.sprite_limit_off = sprite_limit_off;
        let mut machine = Machine::new(input).unwrap();
        run(&mut machine, 2 * FIELD - 1, &mut Log::default());
        machine.peek_port(0x044c) & 2 != 0
    };
    assert!(run_sprites(false), "stock 300 sprites must exceed 1 field");
    assert!(
        !run_sprites(true),
        "sprite_limit_off must finish 300 sprites within 1 field"
    );

    // 2. Faster CD: program issues a SEEK command (00h with answer+irq) and polls
    // 04C0h/04C2h for SEEK_FINISHED (04h), recording free-running counter µs at [0500h].
    let mut cd_code = Code::default();
    cd_code.start();
    // Send 8 zero parameters, then command 60h (SEEK | WITH_ANSWER | WITH_INTERRUPT).
    for _ in 0..8 {
        cd_code.out(0x04c4, 0);
    }
    cd_code.out(0x04c2, 0x60);
    // Poll until a packet arrives whose first byte is 04h (SEEK_FINISHED):
    // L: IN AL, 04C0h; TEST AL, 2; JZ L
    //    IN AL, 04C2h; MOV BL, AL; read remaining 3 bytes of packet
    //    CMP BL, 4; JNE L
    //    IN AX, 0026h; MOV [0500h], AX; HLT
    cd_code.bytes(&[
        0xba, 0xc0, 0x04, 0xec, 0xa8, 0x02, 0x74, 0xfb, // poll ANSWER bit
        0xba, 0xc2, 0x04, 0xec, 0x88, 0xc3, // BL = pkt[0]
        0xec, 0xec, 0xec, // drain pkt[1..4]
        0x80, 0xfb, 0x04, 0x75, 0xea, // CMP BL, 4; JNE back to poll
        0xba, 0x26, 0x00, 0xed, // IN AX, 0026h (free-running µs)
        0xa3, 0x00, 0x05, // MOV [0500h], AX
        0xfa, 0xf4, 0xeb, 0xfd, // CLI; HLT; JMP HLT
    ]);
    let seek_micros = |cd_speed: CdSpeed| {
        let mut input = launch(&[(0, &cd_code)]);
        input.enhancements.cd_speed = cd_speed;
        let mut machine = Machine::new(input).unwrap();
        run(&mut machine, 40_000 * MICROSECOND, &mut Log::default());
        peek(machine.memory(), 0x500)
    };
    let s1 = seek_micros(CdSpeed::X1);
    let s2 = seek_micros(CdSpeed::X2);
    let s4 = seek_micros(CdSpeed::X4);
    let s8 = seek_micros(CdSpeed::X8);
    assert!(s1 > s2 && s2 > s4 && s4 > s8, "{s1} {s2} {s4} {s8}");
    assert!(s8 > 0);

    // 3. Higher processor clock: counting loop executes proportionally more iterations
    // in a fixed board-time window while 006Ch pause stays anchored to 1 µs.
    let mut cpu_code = Code::default();
    cpu_code
        .start()
        .store(0x500, 0)
        // L: INC WORD [0500h]; JMP L
        .increment(0x500)
        .bytes(&[0xeb, 0xfa]);
    let count_at = |cpu_clock: CpuClock| {
        let mut input = launch(&[(0, &cpu_code)]);
        input.enhancements.cpu_clock = cpu_clock;
        let mut machine = Machine::new(input).unwrap();
        run(&mut machine, 500 * MICROSECOND, &mut Log::default());
        peek(machine.memory(), 0x500)
    };
    let c1 = count_at(CpuClock::X1);
    let c5_4 = count_at(CpuClock::X5_4);
    let c3_2 = count_at(CpuClock::X3_2);
    let c2 = count_at(CpuClock::X2);
    let c3 = count_at(CpuClock::X3);
    let c4 = count_at(CpuClock::X4);
    assert!(
        c1 > 0 && c1 < c5_4 && c5_4 < c3_2 && c3_2 < c2 && c2 < c3 && c3 < c4,
        "{c1} {c5_4} {c3_2} {c2} {c3} {c4}"
    );
    assert!(c2 >= c1.saturating_mul(2).saturating_sub(2));

    // Wait port 006Ch still takes ~1 µs per write even at 4× CPU clock.
    let mut wait_code = Code::default();
    wait_code
        .start()
        .pause(50)
        .bytes(&[0xba, 0x26, 0x00, 0xed, 0xa3, 0x00, 0x05])
        .wait_for_ever();
    let wait_us = |cpu_clock: CpuClock| {
        let mut input = launch(&[(0, &wait_code)]);
        input.enhancements.cpu_clock = cpu_clock;
        let mut machine = Machine::new(input).unwrap();
        run(&mut machine, 200 * MICROSECOND, &mut Log::default());
        peek(machine.memory(), 0x500)
    };
    let w1 = wait_us(CpuClock::X1);
    let w4 = wait_us(CpuClock::X4);
    assert!((50..=100).contains(&w1), "stock 50 µs pause took {w1} µs");
    assert!((50..=80).contains(&w4), "4× 50 µs pause took {w4} µs");

    // 4. Identity separation, atomic cross-config refusal (slots & files),
    // odd-clock savestate validation, and power-cycle preservation.
    let configs = [
        Enhancements::STOCK,
        Enhancements {
            sprite_limit_off: true,
            ..Enhancements::STOCK
        },
        Enhancements {
            cd_speed: CdSpeed::X4,
            ..Enhancements::STOCK
        },
        Enhancements {
            cpu_clock: CpuClock::X2,
            ..Enhancements::STOCK
        },
        Enhancements {
            sprite_limit_off: true,
            cd_speed: CdSpeed::X8,
            cpu_clock: CpuClock::X3_2,
        },
    ];
    let boot_cfg = |enhancements: Enhancements| {
        let mut input = launch(&[(0, &cpu_code)]);
        input.enhancements = enhancements;
        synced(Machine::new(input).unwrap())
    };
    for (i, &cfg) in configs.iter().enumerate() {
        let mut src = boot_cfg(cfg);
        // Land on an odd CPU clock tick / mid-step cut to exercise fits_clock.
        let cut = 200 * MICROSECOND + cfg.cpu_clock.period() + 1;
        run_synced(&mut src, cut, &mut Log::default());
        let mut slot = Slot::new(&src, src.sys.scalars());
        top_state::save(&mut src, &mut slot).unwrap();

        // Same config restores cleanly and continues bit-identically.
        let mut same = boot_cfg(cfg);
        restore_file(&src, &mut same).unwrap();
        assert_same(&everything(&same.sys), &everything(&src.sys), "file");
        let end = 400 * MICROSECOND;
        run_synced(&mut src, end, &mut Log::default());
        run_synced(&mut same, end, &mut Log::default());
        assert_same(&everything(&same.sys), &everything(&src.sys), "after run");
        // Power cycle preserves enhancements.
        assert_eq!(same.sys.power_cycle().unwrap().enhancements, cfg);

        // Every other config has a distinct fingerprint and refuses atomically.
        for (j, &other_cfg) in configs.iter().enumerate() {
            if i == j {
                continue;
            }
            let mut wrong = boot_cfg(other_cfg);
            run_synced(&mut wrong, 50 * MICROSECOND, &mut Log::default());
            assert_ne!(src.sys.params.fingerprint, wrong.sys.params.fingerprint);
            let before = everything(&wrong.sys);
            assert_eq!(
                top_state::load(&mut wrong, &mut slot),
                Err(StateError::Identity)
            );
            assert!(matches!(
                restore_file(&src, &mut wrong),
                Err(file::Error::Identity(_))
            ));
            assert_same(&everything(&wrong.sys), &before, "atomic refusal");
        }
    }
}
