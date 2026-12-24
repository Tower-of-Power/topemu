// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_state::{
    Scratch, Synced,
    file::{Directory, MediaPolicy},
    xxh64,
};
use top_v810::Event;

use super::*;
use crate::bus::PAK_RAM;

fn machine(fill: u8, ram_bytes: Option<usize>) -> Machine {
    let rom = vec![fill; 0x400].into_boxed_slice();
    Machine::new(Pak::new(rom, ram_bytes, PAK_RAM).unwrap())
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

    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine(0, None).scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"VBBD"),
            ([1, 0, 0, 0], *b"V810"),
            ([1, 1, 0, 0], *b"VBSR"),
            ([2, 0, 0, 0], *b"VBVI"),
            ([3, 0, 0, 0], *b"VBSU"),
            ([5, 0, 0, 0], *b"VBTM"),
            ([6, 0, 0, 0], *b"VBPD"),
            ([7, 0, 0, 0], *b"VBLK"),
            ([8, 0, 0, 0], *b"VBAV"),
        ]
    );
}

#[test]
fn one_second_is_twenty_million_clocks_and_fifty_frames() {
    assert_eq!(CLOCK, 1_323);
    assert_eq!(20_000_000 * CLOCK, PcfxTimebase::RATE);
    assert_eq!(50 * FRAME_CLOCKS, 20_000_000);
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |machine: Machine| machine.identity().fingerprint;
    let stock = fingerprint(machine(0, None));
    assert_eq!(stock, fingerprint(machine(0, None)));
    let other_rom = fingerprint(machine(1, None));
    let no_ram = fingerprint(machine(0, Some(0)));
    assert!(stock != other_rom && stock != no_ram && other_rom != no_ram);
    assert!(Machine::resource_table().closed(1));
}

/// A machine at a clock, and its cut.
fn at(clock: u64) -> (Machine, Time) {
    let mut machine = machine(0, None);
    while machine.clock() < clock {
        machine.step(&mut ());
    }
    (machine, Time::pcfx(clock * CLOCK))
}

#[test]
fn an_impossible_state_is_refused() {
    let (machine, cut) = at(1_000);
    let check = |scalars: &Scalars| Machine::validate_cut(scalars, &machine.params, cut);
    let changes: [fn(&mut Scalars); 7] = [
        |s| s.board.clock += 1,
        |s| s.video.phase += 1,
        |s| s.sound.sample_phase ^= 1,
        // A column that does not belong to the time.
        |s| s.video.column = 0,
        |s| s.video.column = 5,
        |s| s.pad.held = button::SIGNATURE,
        // More sound than the open frame has time for.
        |s| s.output = Sound::with_area(u32::MAX),
    ];
    assert_eq!(check(&machine.scalars()), Ok(()));
    for (index, change) in changes.iter().enumerate() {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        assert!(check(&scalars).is_err(), "change {index}");
    }
    for foreign in [Time::md(cut.edge), Time::pcfx(cut.edge + 1)] {
        let scalars = machine.scalars();
        assert!(Machine::validate_cut(&scalars, &machine.params, foreign).is_err());
    }
}

#[test]
fn a_state_with_an_open_beat_is_refused() {
    let (mut machine, _) = at(1_000);
    let check = |machine: &Machine| {
        let cut = Time::pcfx(machine.clock() * CLOCK);
        Machine::validate_cut(&machine.scalars(), &machine.params, cut)
    };
    while !matches!(machine.step(&mut ()), Event::Request(_)) {}
    assert!(machine.cpu.bus_state().is_some());
    assert!(check(&machine).is_err());
    while !matches!(machine.step(&mut ()), Event::Clock) {}
    assert_eq!(check(&machine), Ok(()));
}

#[test]
fn registers_29_and_31_survive_a_restore() {
    let (mut machine, _) = at(0);
    assert!(machine.cpu.set_system_register(29, 0x1234_5678));
    assert!(machine.cpu.set_system_register(31, 0xffff_ffff));
    let scalars = machine.scalars();
    let (mut other, _) = at(0);
    other.load_scalars(&scalars);
    assert_eq!(other.cpu.system_register(29), 0x1234_5678);
    assert_eq!(other.cpu.system_register(31), 1);
}

/// A state file with one chunk cut out and the `END ` count lowered to match.
fn without(image: &[u8], key: file::Key) -> Vec<u8> {
    const HEADER: usize = 23;
    const END: usize = HEADER + 4 + 8;

    let mut frame = [0; 9];
    frame[..4].copy_from_slice(&key.tag);
    frame[4..8].copy_from_slice(&key.path);
    frame[8] = key.kind;
    let start = image
        .windows(frame.len())
        .position(|at| at == frame)
        .unwrap();
    let len = u32::from_be_bytes(image[start + 19..start + HEADER].try_into().unwrap());
    let next = start + HEADER + len as usize + 8;

    let mut cut = [&image[..start], &image[next..]].concat();
    let end = cut.len() - END;
    let (frame, sum) = cut[end..].split_at_mut(HEADER + 4);
    assert_eq!(&frame[..4], b"END ");
    let count = u32::from_be_bytes(frame[HEADER..].try_into().unwrap());
    frame[HEADER..].copy_from_slice(&(count - 1).to_be_bytes());
    sum.copy_from_slice(&xxh64(0, frame).to_be_bytes());
    cut
}

/// The first merged layout had no output path. Its files have no field for
/// the sound projection and no chunk on `[8, 0, 0, 0]`.
#[test]
fn a_file_without_the_output_path_is_refused() {
    let (machine, cut) = at(1_000);
    let params = machine.params.clone();
    let identity = machine.identity();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(cut);
    let mut scratch = Scratch::new(synced.sys.scalars());
    let mut directory = Directory::new(64);
    let key = file::Key {
        tag: *b"VBAV",
        path: OUTPUT_PATH,
        kind: 1,
    };
    let encode = |id: &Identity<'_>, scratch: &mut Scratch<Machine>| {
        let mut image = vec![0; file::buffer_requirements(&synced, id, scratch).unwrap().0];
        let length = file::encode(&synced, id, &mut image, scratch).unwrap();
        image.truncate(length);
        image
    };
    let (image, old) = params.with_file_identity(|id| {
        let first = Identity {
            fields: &id.fields[..3],
            ..*id
        };
        (encode(id, &mut scratch), encode(&first, &mut scratch))
    });
    let mut decode = |image: &[u8]| {
        params.with_file_identity(|id| {
            file::decode(
                &mut synced,
                id,
                image,
                &mut scratch,
                &mut directory,
                MediaPolicy::Require,
            )
        })
    };
    for old in [without(&old, key), old] {
        let refused = decode(&old);
        assert!(matches!(
            refused,
            Err(file::Error::Identity("configuration field count"))
        ));
    }
    // The chunk alone is missing.
    let refused = decode(&without(&image, key));
    assert!(matches!(refused, Err(file::Error::Missing(missing)) if missing == key));
    decode(&image).unwrap();
}
