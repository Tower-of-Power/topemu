// SPDX-License-Identifier: MPL-2.0
//! Synthetic 8048 programs for the single-source (MAME) board contract in
//! `top-odyssey2`, plus notes 1–6. No external media.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_i8244::{collision, status};
use top_state::{Stateful, file::Directory};
use top_time::Time;

use crate::{
    Cartridge, CharacterRom, ConsoleModel, Firmware, Machine, Model, Odyssey2, Odyssey2Ext,
    PlusKey, PlusModel, Sink, VideoStandard, ef934x,
    run::Discard,
    run_tests::{hash, run_to, save_file},
};

const MODELS: [PlusModel; 2] = [PlusModel::VideopacG7400, PlusModel::Jopac];

/// Finish in a two-cycle loop.
fn firmware(program: &[u8]) -> Box<Firmware> {
    let mut image = Box::new([0; 1024]);
    image[..program.len()].copy_from_slice(program);
    let pc = u8::try_from(program.len()).unwrap();
    image[program.len()..][..2].copy_from_slice(&[0x04, pc]);
    image
}

fn console(model: PlusModel, program: &[u8], high: bool) -> Machine {
    let cart = Cartridge::from_dump(vec![0; 2048])
        .unwrap()
        .with_pin_b(high);
    Machine::new_plus(
        model,
        firmware(program),
        CharacterRom([0; 512]),
        ef934x::CharacterRom::EMPTY,
        Some(cart),
    )
}

#[test]
fn videopac_plus_clocks_remain_independent_at_machine_cuts() {
    for (model, pixels) in MODELS.into_iter().zip([7_093_600, 7_125_000]) {
        let mut machine = console(model, &[], false);
        assert_eq!(machine.model(), ConsoleModel::Plus(model));
        assert_eq!(machine.model().video_standard(), VideoStandard::Pal);
        let grid = machine.timebase();
        assert_eq!(grid.rate(), (grid.oscillator() * 5_911_000, 1));
        assert_eq!(grid.rate(), (grid.half_dot() * pixels, 1));
        assert_eq!(grid.field(), grid.half_dot() * 456 * 313);
        assert_ne!(grid.machine_cycle() % grid.half_dot(), 0);
        for at in [1, grid.line() + 1, grid.field(), 3 * grid.field()] {
            machine.run_until(at, &mut Discard);
            let cut = machine.now();
            let dots = cut.div_ceil(grid.half_dot());
            assert_eq!(machine.console.next_half_dot, dots * grid.half_dot());
            assert_eq!(u64::from(machine.video().registers().half_dot), dots % 456);
            assert_eq!(
                u64::from(machine.video().registers().line),
                dots / 456 % 313
            );
            assert_eq!(
                u64::from(machine.ef934x().unwrap().registers().blink_prescaler),
                dots / (456 * 313)
            );
            Machine::validate_cut(&machine.scalars(), machine.config(), Time::odyssey2(cut))
                .unwrap();
        }
    }
}

#[test]
fn videopac_plus_movx_direction_comes_from_a2_even_in_copy_mode() {
    let program = [
        0x23, 0xaf, 0x39, // select RAM
        0xb8, 0, 0x23, 0x5a, 0x90, // RAM[0] = $5A
        0xb8, 4, 0x23, 0x0f, 0x90, // RAM[4] = $0F
        0x23, 0xcf, 0x39, // RAM + EF, copy mode
        0xb8, 0, 0x80, // CPU read writes the RAM byte to TA
        0xb8, 4, 0x80, 0xaa, // R2 = RAM[4] AND TA
        0x23, 0xdf, 0x39, // EF only
        0xb8, 0xfc, 0x80, 0xab, // R3 = TA via mirror
        0xb8, 1, 0x23, 0xc3, 0x90, // transfer pair, advance cursor
        0xb8, 2, 0x23, 0x20, 0x90, // read with increment
        0xb8, 3, 0x23, 0x80, 0x90, // load M
        0xb8, 5, 0x90, // CPU write triggers data B read
        0x23, 0xff, 0x39, // deselect EF
        0xb8, 1, 0x90, // ignored
    ];
    let mut machine = console(PlusModel::Jopac, &program, false);
    machine.run_until(100 * machine.timebase().machine_cycle(), &mut Discard);
    assert_eq!(&machine.cpu().registers().ram[2..4], &[0x0a, 0x5a]);
    let chip = machine.ef934x().unwrap().registers();
    assert_eq!((chip.ram_a[0], chip.ram_b[0]), (0x5a, 0xc3));
    assert_eq!((chip.x, chip.ta, chip.tb), (2, 0, 0));

    let mut base = Machine::new(
        Model::VideopacG7000,
        firmware(&program),
        CharacterRom([0; 512]),
        None,
    );
    base.run_until(100 * base.timebase().machine_cycle(), &mut Discard);
    assert_eq!(&base.cpu().registers().ram[2..4], &[0x0f, 0xff]);
    assert!(base.ef934x().is_none());
}

#[test]
fn videopac_plus_expander_and_extra_contacts_share_port_two() {
    let program = [
        0x23, 0x05, 0x8c, // ORLD P4,A from internal zero
        0x23, 0x0e, 0x3d, // MOVD P5,A
        0x23, 0x03, 0x9d, // ANLD P5,A
        0x0d, 0xaa, // MOVD A,P5 then MOV R2,A
        0x23, 0xfb, 0x39, // enable keyboard
        0x23, 0xfe, 0x3a, 0x0a, 0xab, // row 6 to R3
        0x23, 0xff, 0x3a, 0x0a, 0xac, // row 7 to R4
    ];
    let mut machine = console(PlusModel::VideopacG7400, &program, false);
    for key in [PlusKey::Lock, PlusKey::Escape, PlusKey::Shift] {
        machine.set_plus_key(key, true);
    }
    machine.run_until(60 * machine.timebase().machine_cycle(), &mut Discard);
    let board = machine.plus_board().unwrap();
    assert_eq!((board.latch(4), board.latch(5)), (5, 2));
    assert_eq!(&machine.cpu().registers().ram[2..5], &[15, 0xce, 0x0f]);
    machine.set_plus_key(PlusKey::Escape, false);
    assert_eq!(machine.port2_pins(), 0xef);
    machine.reset();
    assert_eq!(machine.port2_pins(), 0xff);
    assert_eq!(machine.plus_board().unwrap().latch(5), 2);
}

fn write(program: &mut Vec<u8>, address: u8, value: u8) {
    // MOV R0,#address / MOV A,#value / MOVX @R0,A
    program.extend([0xb8, address, 0x23, value, 0x90]);
}

fn picture_program() -> Vec<u8> {
    let mut code = vec![0x23, 0xdf, 0x39];
    for (address, value) in [
        (2, 0x41),
        (3, 0xa0), // enable display in 50 Hz mode
        (2, 0x40),
        (3, 0x80), // write without increment
        (0, 2),
        (1, 0xa0), // green glyph at the first regular cell
        (2, 0x80),
        (3, 0x80), // write slices
        (0, 0x81),
        (1, 0), // leftmost and rightmost pixels of slice 0
    ] {
        write(&mut code, address, value);
    }
    code.extend([0x23, 0xb7, 0x39]); // 8245
    write(&mut code, 0xa3, 0x20); // red
    code
}

#[derive(Default)]
struct Lines(Vec<(u64, u16, u16, Option<u8>)>);

impl Sink for Lines {
    fn half_dot(&mut self, tick: u64, line: u16, x: u16, colour: Option<u8>) {
        self.0.push((tick, line, x, colour));
    }
}

impl Lines {
    fn colour(&self, line: u16, x: u16) -> Option<u8> {
        self.0
            .iter()
            .find(|dot| (dot.1, dot.2) == (line, x))
            .unwrap()
            .3
    }
}

#[test]
fn videopac_plus_mixes_the_extended_glyph_at_the_raster_offsets() {
    let mut code = picture_program();
    code.extend([0x23, 0x0b, 0x3d, 0x23, 0x0d, 0x3f]); // bright EF green, transparent red
    let mut machine = console(PlusModel::VideopacG7400, &code, false);
    let mut lines = Lines::default();
    machine.run_until(17 * machine.timebase().line(), &mut lines);
    for x in 14..=23 {
        let expected = if x == 15 || x == 22 { 10 } else { 0 };
        assert_eq!(lines.colour(15, x), Some(expected));
    }
    assert_eq!(lines.colour(16, 15), Some(0));
    assert_eq!(lines.colour(15, 366), None);
    assert_eq!(machine.ef934x().unwrap().registers().m, 0x81);
}

#[test]
fn videopac_plus_pin_b_gates_the_8245_only_where_incrustation_is_low() {
    for high in [false, true] {
        let mut machine = console(PlusModel::Jopac, &picture_program(), high);
        let mut lines = Lines::default();
        machine.run_until(16 * machine.timebase().line(), &mut lines);
        let border = Some(u8::from(!high));
        assert_eq!(lines.colour(4, 15), border);
        assert_eq!(lines.colour(5, 14), border);
        assert_eq!(lines.colour(5, 15), Some(1));
        assert_eq!(lines.colour(5, 334), Some(1));
        assert_eq!(lines.colour(5, 335), border);
        assert_eq!(lines.colour(15, 15), Some(1));
    }
}

#[test]
fn videopac_plus_hidden_ef_pixel_reaches_the_8245_collision_input() {
    let mut code = picture_program();
    for (address, value) in [
        (0, 15),
        (1, 6),
        (0x80, 1), // sprite 0 covers half dots 22 and 23
        (0xa2, 0x41),
        (0xa0, 0x30), // test CX and sprite, enable external IRQ
    ] {
        write(&mut code, address, value);
    }
    code.extend([0x23, 0x0b, 0x3d]); // green asserts CX, 8245 remains opaque
    let mut machine = console(PlusModel::Jopac, &code, false);
    let mut lines = Lines::default();
    machine.run_until(16 * machine.timebase().line(), &mut lines);
    assert_eq!(lines.colour(15, 22), Some(8));
    let video = machine.video();
    assert_eq!(video.peek(0xa2), collision::SPRITE0 | collision::EXTERNAL);
    assert_ne!(video.peek(0xa1) & status::EXTERNAL_OVERLAP, 0);
    assert!(video.signals().int_low);
}

#[test]
fn videopac_plus_file_restores_the_latched_line_and_next_pixel_phase() {
    for model in MODELS {
        let mut code = picture_program();
        code.extend([0x23, 0, 0x3f]); // show EF
        let boot = |high, rom| {
            let cart = Cartridge::from_dump(vec![0; 2048])
                .unwrap()
                .with_pin_b(high);
            Odyssey2::power_on_plus(
                model,
                firmware(&code),
                CharacterRom([0; 512]),
                rom,
                Some(cart),
                NonZeroU64::MIN,
            )
            .unwrap()
        };
        let mut first = boot(false, ef934x::CharacterRom::EMPTY);
        first.odyssey2_set_plus_key(PlusKey::Break, true).unwrap();
        let grid = first.machine().timebase();
        let cut = run_to(&mut first, 15 * grid.line());
        assert_ne!(cut % grid.half_dot(), 0);
        let (file, entries) = save_file(&first);
        let mut scratch = first.state_scratch();
        let mut restored = boot(false, ef934x::CharacterRom::EMPTY);
        restored
            .odyssey2_load_file(&file, &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(hash(&mut restored), hash(&mut first));
        for mut other in [
            boot(true, ef934x::CharacterRom::EMPTY),
            boot(false, ef934x::CharacterRom([1; ef934x::CHARACTER_ROM_LEN])),
        ] {
            let before = hash(&mut other);
            assert!(
                other
                    .odyssey2_load_file(&file, &mut scratch, &mut Directory::new(entries))
                    .is_err()
            );
            assert_eq!(hash(&mut other), before);
        }
        let end = 2 * grid.field();
        run_to(&mut first, end);
        run_to(&mut restored, cut + grid.half_dot());
        run_to(&mut restored, end);
        assert_eq!(hash(&mut restored), hash(&mut first));
        assert_eq!(save_file(&restored), save_file(&first));
    }
}

#[test]
fn videopac_plus_mask_change_takes_effect_after_the_expander_strobe() {
    // At P1.7 low the 8245 background is bright black. Removing its
    // priority selects the unlit EF output, unaffected by that pin.
    let program = [0x23, 0x7f, 0x39, 0x23, 0x0e, 0x3f];
    for model in MODELS {
        let mut machine = console(model, &program, false);
        let grid = machine.timebase();
        let strobe = 7 * grid.machine_cycle() + 6 * grid.oscillator();
        let mut lines = Lines::default();
        machine.run_until(9 * grid.machine_cycle(), &mut lines);
        let boundary = lines.0.partition_point(|dot| dot.0 <= strobe);
        assert_eq!(lines.0[boundary - 1].3, Some(8));
        assert_eq!(lines.0[boundary].3, Some(0));
    }
}
