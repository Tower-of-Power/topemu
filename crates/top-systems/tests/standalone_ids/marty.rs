// SPDX-License-Identifier: MPL-2.0
use top_state::{
    Stateful,
    file::{Directory, FillProfile, PowerOn},
    xxh64,
};
use top_systems::{
    Play, RunOutcome, Time,
    marty::{
        BEHAVIOUR_EPOCH, Battery, Buttons, CAR_BEHAVIOUR_EPOCH, CdSpeed, CpuClock, Enhancements,
        Kept, Launch, MACHINE_TAG, Machine, Marty, MartyExt, Model, Part, RamSize, Roms, Start,
        Unit, blank_serial_rom,
    },
};

use super::common::INSTANCE;

/// Turn the sound gates and the picture on, then count into memory and into a
/// colour, forever.
const PROGRAM: [u8; 34] = [
    0x31, 0xc0, 0x8e, 0xd8, // XOR AX, AX; MOV DS, AX
    0xba, 0xd5, 0x04, 0xb0, 0x03, 0xee, // MOV DX, 04D5h; MOV AL, 3; OUT DX, AL
    0xba, 0xa0, 0xfd, 0xb0, 0x0f, 0xee, // MOV DX, FDA0h; MOV AL, 0Fh; OUT DX, AL
    0xba, 0x92, 0xfd, // MOV DX, FD92h
    0x40, 0xee, // INC AX; OUT DX, AL
    0xa3, 0x00, 0x05, // MOV [0500h], AX
    0xff, 0x06, 0x02, 0x05, // INC WORD [0502h]
    0xeb, 0xf5, // JMP to INC AX
    0x90, 0x90, 0x90, 0x90,
];

fn launch(power: PowerOn) -> Launch {
    launch_model(power, Model::Console)
}

fn launch_model(power: PowerOn, model: Model) -> Launch {
    let mut system = vec![0; Part::System.size()];
    system[0x3_8000..][..PROGRAM.len()].copy_from_slice(&PROGRAM);
    // JMP F800:0000
    system[0x3_fff0..][..5].copy_from_slice(&[0xea, 0, 0, 0x00, 0xf8]);
    let empty = vec![0; Part::Os.size()];
    let roms = Roms::for_model(model, |part| match part {
        Part::System => Some(&system[..]),
        part => Some(&empty[..part.size()]),
    });
    Launch {
        ram: RamSize::default(),
        roms: roms.unwrap_or_else(|part| panic!("{part:?}")),
        serial_rom: blank_serial_rom(),
        battery: Battery::default(),
        clock: Start::Kept {
            chip: Kept {
                digits: [0; 13],
                divider: 12,
                armed: true,
            },
            away: 0,
        },
        floppy: None,
        units: [Unit::Console(Buttons::NONE), Unit::Empty],
        power,
        enhancements: Enhancements::STOCK,
    }
}

#[test]
fn marty_car_identity_adds_a_model_and_omits_the_drive() {
    assert_eq!(CAR_BEHAVIOUR_EPOCH, 3);
    let boot = |model| Marty::power_on(launch_model(PowerOn::default(), model), INSTANCE).unwrap();
    let car = boot(Model::Car);
    let mut home = boot(Model::Console);
    assert_eq!(car.behaviour_epoch(), 3);
    assert_eq!(home.behaviour_epoch(), 2);
    assert_ne!(
        car.machine().identity().fingerprint,
        home.machine().identity().fingerprint
    );
    car.machine().config().with_file_identity(|id| {
        let field = id.fields.last().unwrap();
        assert_eq!(field.name, "board model");
        assert_eq!(field.bytes, b"car");
        assert_eq!(id.manifest.len(), 9);
    });
    let mut scratch = car.state_scratch();
    let (bytes, entries) = car.marty_file_requirements(&mut scratch).unwrap();
    let (_, home_entries) = home.marty_file_requirements(&mut scratch).unwrap();
    assert_eq!(entries + 3, home_entries);
    let mut file = vec![0; bytes];
    let length = car.marty_save_file(&mut file, &mut scratch, &[]).unwrap();
    let mut directory = Directory::new(home_entries);
    assert!(
        home.marty_load_file(&file[..length], &mut scratch, &mut directory)
            .is_err()
    );
    let mut same = boot(Model::Car);
    same.marty_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    let mut again = vec![0; bytes];
    let written = same.marty_save_file(&mut again, &mut scratch, &[]).unwrap();
    assert_eq!(
        (written, xxh64(0, &again[..written])),
        (length, xxh64(0, &file[..length]))
    );
}

#[test]
fn marty_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"MRTY");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"MTBD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 2);
    let ids = [FillProfile::Seeded, FillProfile::Zeros].map(|profile| {
        let boot = || Marty::power_on(launch(PowerOn { seed: 0, profile }), INSTANCE).unwrap();
        let mut system = boot();
        let mut recovery = system.slot();
        // A little more than one field.
        let at = Time::marty(600_000_000);
        assert_eq!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(at)
        );
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.marty_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system
            .marty_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        boot()
            .marty_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        let mut expanded = launch(PowerOn { seed: 0, profile });
        expanded.ram = RamSize::Expanded;
        let mut expanded = Marty::power_on(expanded, INSTANCE).unwrap();
        assert_ne!(
            expanded.machine().identity().fingerprint,
            system.machine().identity().fingerprint
        );
        assert!(matches!(
            expanded.marty_load_file(&file[..length], &mut scratch, &mut Directory::new(entries)),
            Err(top_state::file::Error::Identity("composition"))
        ));
        (
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        Machine::resource_table().fingerprint(),
        0x2cbc_a4cc_c1ca_0f6e
    );
    assert_eq!(
        ids,
        [
            (
                0x5a79_2e31_7ebd_fbae_20ab_c51c_7cbe_11df,
                0x5e34_e955_d019_90d8
            ),
            (
                0x479e_d695_1638_a3fb_4c5a_4f85_3710_22c6,
                0x648d_2f93_f982_8ece
            ),
        ]
    );
}

#[test]
fn marty_enhancements_bind_identity_and_refuse_cross_config_loads() {
    let boot = |enhancements: Enhancements| {
        let mut input = launch(PowerOn::default());
        input.enhancements = enhancements;
        Marty::power_on(input, INSTANCE).unwrap()
    };
    let mut stock = boot(Enhancements::STOCK);
    let variants = [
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
    let mut stock_scratch = stock.state_scratch();
    let (stock_bytes, stock_entries) = stock.marty_file_requirements(&mut stock_scratch).unwrap();
    let mut stock_file = vec![0; stock_bytes];
    let stock_len = stock
        .marty_save_file(&mut stock_file, &mut stock_scratch, &[])
        .unwrap();

    let mut seen_fingerprints = vec![stock.machine().identity().fingerprint];
    for enhancements in variants {
        let mut enhanced = boot(enhancements);
        let fp = enhanced.machine().identity().fingerprint;
        assert!(!seen_fingerprints.contains(&fp));
        seen_fingerprints.push(fp);
        enhanced.machine().config().with_file_identity(|id| {
            let field = id.fields.last().unwrap();
            assert_eq!(field.name, "enhancements");
            assert_eq!(field.bytes, enhancements.identity_bytes());
        });
        let mut recovery = enhanced.slot();
        let at = Time::marty(600_000_000);
        assert_eq!(
            enhanced.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(at)
        );
        let mut scratch = enhanced.state_scratch();
        let (bytes, entries) = enhanced.marty_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let len = enhanced
            .marty_save_file(&mut file, &mut scratch, &[])
            .unwrap();

        // Cross-config loads in both directions are refused atomically.
        assert!(matches!(
            stock.marty_load_file(
                &file[..len],
                &mut scratch,
                &mut Directory::new(stock_entries)
            ),
            Err(top_state::file::Error::Identity(
                "configuration field count"
            ))
        ));
        assert!(matches!(
            enhanced.marty_load_file(
                &stock_file[..stock_len],
                &mut scratch,
                &mut Directory::new(entries)
            ),
            Err(top_state::file::Error::Identity(
                "configuration field count"
            ))
        ));
        assert_eq!(enhanced.cut(), at);

        // Matching enhanced config restores and re-saves deterministically.
        let mut same = boot(enhancements);
        same.marty_load_file(&file[..len], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        let mut again = vec![0; bytes];
        let written = same.marty_save_file(&mut again, &mut scratch, &[]).unwrap();
        assert_eq!(
            (written, xxh64(0, &again[..written])),
            (len, xxh64(0, &file[..len]))
        );
    }
}
