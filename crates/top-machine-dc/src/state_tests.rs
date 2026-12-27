// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};

use top_dc::{Cable, ConsoleRegion};
use top_disc::DiscSet;
use top_state::file::FillProfile;
use top_time::civil::CivilTime;

use super::*;
use crate::Setup;
use crate::schedule::SAMPLE;

fn machine(profile: ConsoleProfile, first: u8, seed: u64) -> Machine {
    let mut boot = vec![0; 0x20_0000];
    boot[0] = first;
    Machine::new(Setup {
        profile,
        boot: boot.into(),
        flash: None,
        discs: DiscSet::default(),
        date: CivilTime::new(0).unwrap(),
        power: PowerOn {
            seed,
            profile: FillProfile::Zeros,
        },
    })
    .unwrap()
}

fn stock() -> Machine {
    machine(ConsoleProfile::default(), 0, 0)
}

#[test]
fn every_unit_is_registered_in_path_order() {
    struct Witness(Vec<([u8; 4], [u8; 4], u16, u64)>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            self.0
                .push((path, schema.tag, schema.version, file::layout::<T>()));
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
    Machine::visit(&mut stock().scalars(), &mut seen).unwrap();
    assert!(seen.0.windows(2).all(|pair| pair[0].0 < pair[1].0));
    let missing: Vec<_> = seen
        .0
        .iter()
        .filter(|&&(_, tag, version, digest)| file::locked_layout(tag, version) != Some(digest))
        .map(|&(_, tag, version, digest)| {
            alloc::format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag))
        })
        .collect();
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let fingerprint = |machine: Machine| machine.identity().fingerprint;
    let stock = fingerprint(stock());
    assert_eq!(stock, fingerprint(self::stock()));
    let vga = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    let others = [
        fingerprint(machine(vga, 0, 0)),
        fingerprint(machine(ConsoleProfile::retail(ConsoleRegion::Europe), 0, 0)),
        fingerprint(machine(ConsoleProfile::default(), 1, 0)),
        fingerprint(machine(ConsoleProfile::default(), 0, 1)),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(stock, *other);
        assert!(!others[..index].contains(other));
    }
    assert!(Machine::resource_table().closed(1));
}

#[test]
fn holly_restores_the_latch_live_beam_and_maple_grant() {
    use top_holly::core_regs::SPG_TRIGGER_POS;
    use top_holly::maple::{BASE, SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR};

    // Let the processor sleep while Maple gives port 3 the sensor line.
    let mut dc = machine(ConsoleProfile::default(), 0x1B, 0);
    let console = &mut dc.console;
    let table = 0x0C00_0000;
    for (address, value) in [
        (table, 0x8003_0200),
        (BASE + SB_MDAPRO, 0x6155_4040), // Allow the MiB containing the table.
        (BASE + SB_MDSTAR, table),
        (BASE + SB_MDEN, 1),
        (BASE + SB_MDST, 1),
    ] {
        console
            .board
            .write32(address, value, &mut console.memory.lend());
    }
    console.arm(&mut dc.chip);
    dc.due = console.due(&dc.chip);
    let pixel = console.pixel();
    let line = u64::from(top_holly::spg::line_clocks(&console.board.core));
    let advance = |dc: &mut Machine, clocks: u64| {
        let cut = Time::dc(Machine::normalize(clocks * pixel + 1));
        dc.run_until(cut).unwrap();
        dc.console.settle(cut.edge - 1);
        cut
    };
    advance(&mut dc, line + 400);
    assert_eq!(dc.board().maple.light_gun(), Some(3));
    dc.console.board.light_gun_pulse(3);
    assert_eq!(dc.board().core.read(SPG_TRIGGER_POS), 0x0001_0190);
    let cut = advance(&mut dc, 2 * line + 500);
    let saved = dc.scalars();
    Machine::validate_cut(&saved, dc.config(), cut).unwrap();

    dc.console
        .board
        .reset(GdRom::new(DriveIdentity::RETAIL, None));
    assert_eq!(dc.board().core.read(SPG_TRIGGER_POS), 0);
    assert_eq!(dc.board().maple.light_gun(), None);
    dc.load_scalars(&saved);
    assert_eq!(dc.board().maple.light_gun(), Some(3));
    assert_eq!(dc.board().core.read(SPG_TRIGGER_POS), 0x0001_0190);
    assert_eq!(dc.board().spg.line(), 2);
    assert_eq!(dc.board().spg.clock(), 500);
    dc.console.board.light_gun_pulse(3);
    assert_eq!(dc.board().core.read(SPG_TRIGGER_POS), 0x0002_01F4);
}

#[test]
fn aica_filter_history_survives_save_and_restore() {
    use top_aica::LowPass;

    // Sleep while AICA slot 0 filters a looping square wave with sweeping cutoff.
    let mut dc = machine(ConsoleProfile::default(), 0x1B, 0);
    let console = &mut dc.console;
    let aica = 0x0070_0000;
    let sound_ram = 0x0080_0000;
    for (address, value) in [
        (sound_ram, 0x4000_4000_u32),
        (sound_ram + 4, 0xC000_C000),
        (sound_ram + 8, 0x4000_4000),
        (aica + 0x2800, 0x000F),
        (aica + 0x0008, 0),
        (aica + 0x000C, 4),
        (aica + 0x0010, 31),
        (aica + 0x0014, (0xF << 10) | (0x1F << 5) | 0x1F),
        (aica + 0x0018, 0xE << 11),
        (aica + 0x0024, 0x0F00),
        (aica + 0x0028, 24), // Active resonant filter, Q = 24.
        (aica + 0x002C, 0x0800),
        (aica + 0x0030, 0x1C00),
        (aica + 0x0034, 0x1000),
        (aica + 0x0038, 0x1400),
        (aica + 0x003C, 0x0200),
        (aica + 0x0040, 0x1C1C),
        (aica + 0x0044, 0x1C1C),
        (aica, (1 << 15) | (1 << 14) | (1 << 9)),
    ] {
        console
            .board
            .write32(address, value, &mut console.memory.lend());
    }
    console.arm(&mut dc.chip);
    dc.due = console.due(&dc.chip);

    let cut = Time::dc(Machine::normalize(40 * SAMPLE));
    dc.run_until(cut).unwrap();
    let voice = dc.board().sound.chip().voices()[0];
    assert_ne!(voice.low_pass, LowPass::RESET);
    assert_ne!(voice.low_pass.y1(), 0);
    assert_ne!(voice.low_pass.y2(), 0);
    assert_ne!(voice.low_pass.carry(), 0);
    assert!(voice.filter.level() > 0x0800);

    let saved = dc.scalars();
    Machine::validate_cut(&saved, dc.config(), cut).unwrap();

    // Advance the live machine 20 more samples and record the resulting voice.
    let after = Time::dc(Machine::normalize(60 * SAMPLE));
    dc.run_until(after).unwrap();
    let expected_voice = dc.board().sound.chip().voices()[0];

    // Reset, restore at `cut` and run to `after`: filter state must match exactly.
    dc.console
        .board
        .reset(GdRom::new(DriveIdentity::RETAIL, None));
    assert_eq!(dc.board().sound.chip().voices()[0].low_pass, LowPass::RESET);
    dc.load_scalars(&saved);
    assert_eq!(dc.board().sound.chip().voices()[0], voice);
    dc.run_until(after).unwrap();
    assert_eq!(dc.board().sound.chip().voices()[0], expected_voice);
}

#[test]
fn vmu_scalars_and_validation_survive_save_and_restore() {
    use top_bus::DevicePath;
    use top_bus::av::AuxPart;
    use top_maple::VmuButtons;

    use crate::VmuMount;

    let mut dc = machine(ConsoleProfile::default(), 0x1B, 0);
    let unit_a = [0xAA; 32];
    let unit_b = [0xBB; 32];
    dc.set_controller(0, Some(top_maple::ControllerCondition::idle()));
    dc.insert_vmu(0, 0, unit_a, VmuMount::Formatted).unwrap();
    assert!(dc.set_vmu_buttons(0, 0, VmuButtons(!(VmuButtons::A | VmuButtons::UP))));

    let cut = Time::dc(Machine::normalize(20 * SAMPLE));
    dc.run_until(cut).unwrap();
    let path = DevicePath {
        port: 0,
        sockets: [1, 0, 0],
    };
    let expected_screen = dc.vmu(0, 0).unwrap().screen(path).digest().unwrap();
    let saved = dc.scalars();
    Machine::validate_cut(&saved, dc.config(), cut).unwrap();

    // A VMU scalar whose `at` disagrees with the cut must be refused.
    let mut wrong_cut = saved;
    wrong_cut.vmu_1_1 = Some(VmuScalars {
        vmu: VmuState::power_on(0, CivilTime::Y2000),
        unit: unit_a,
    });
    assert!(Machine::validate_cut(&wrong_cut, dc.config(), cut).is_err());

    // ADR-0070 T2–T3: `admits_file` enforces matching unit tags across all sockets.
    assert_eq!(dc.admits_file(&saved), Ok(()));
    dc.insert_vmu(0, 0, unit_b, VmuMount::Formatted).unwrap();
    assert_eq!(
        dc.admits_file(&saved),
        Err(StateError::IncompatibleOption(OTHER_VMU))
    );
    dc.set_vmu(0, 0, VmuMount::Empty).unwrap();
    assert_eq!(
        dc.admits_file(&saved),
        Err(StateError::IncompatibleOption(OTHER_VMU))
    );

    // Hot-plugging into a restored empty configuration with `next > cut` anchors to `cut`.
    let mut empty_machine = machine(ConsoleProfile::default(), 0x1B, 0);
    empty_machine.run_until(cut).unwrap();
    empty_machine.next = cut.edge + 2 * CORE;
    let empty_saved = empty_machine.scalars();
    Machine::validate_cut(&empty_saved, empty_machine.config(), cut).unwrap();
    let mut restored_empty = machine(ConsoleProfile::default(), 0x1B, 0);
    restored_empty.load_scalars(&empty_saved);
    restored_empty.set_vmu(0, 0, VmuMount::Formatted).unwrap();
    assert_eq!(restored_empty.vmu(0, 0).unwrap().state().at(), cut.edge);
    Machine::validate_cut(&restored_empty.scalars(), restored_empty.config(), cut).unwrap();

    // Restore scalars and verify VMU, buttons, unit tag and screen return identically.
    dc.load_scalars(&saved);
    assert_eq!(dc.vmu_unit(0, 0), Some(unit_a));
    assert!(dc.vmu(0, 1).is_none());
    let restored = dc.vmu(0, 0).unwrap();
    assert_eq!(
        restored.buttons(),
        VmuButtons(!(VmuButtons::A | VmuButtons::UP) | 0xC0)
    );
    assert_eq!(restored.screen(path).digest(), Some(expected_screen));
}

#[test]
fn an_impossible_state_is_refused() {
    let machine = stock();
    let check = |cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, Time::dc(cut))
    };
    assert_eq!(check(0, |_| {}), Ok(()));
    let refused: [fn(&mut Scalars); 14] = [
        |s| s.board.model[0] += 1,
        |s| s.board.next = 1,
        |s| s.board.next = LONGEST_STEP * CORE,
        |s| s.board.step = CORE,
        |s| {
            s.board.step = CORE;
            s.board.next = CORE;
        },
        |s| s.board.schedule.sample = SAMPLE - 1,
        |s| s.board.schedule.sample = 2 * SAMPLE,
        |s| s.board.schedule.raster = 1,
        |s| s.board.schedule.render = u64::MAX,
        |s| s.board.schedule.on_chip[2] = 1,
        |s| s.board.schedule.crystal = 1,
        |s| s.board.schedule.maple = Some(1),
        |s| s.board.schedule.sort = Some(u64::MAX),
        |s| s.disc.put_in(0),
    ];
    for (n, change) in refused.into_iter().enumerate() {
        assert!(check(0, change).is_err(), "change {n}");
    }
    assert_eq!(check(0, |s| s.board.next = CORE), Ok(()));
    // The machine is never behind its cut, and a cut is a core clock.
    assert!(check(CORE, |_| {}).is_err());
    assert!(check(1, |s| s.board.next = CORE).is_err());
    let other = Time::md(0);
    assert!(Machine::validate_cut(&machine.scalars(), &machine.params, other).is_err());
}
