// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use top_aga::copper::Instruction;
use top_aga::slot::{BLTEN, BLTPRI, BPLEN, COPEN, DMAEN, SPREN};
use top_bus::DevicePath;
use top_cd32::pad::Buttons;
use top_m68020::ea::Size;
use top_state::Stateful;

use super::*;
use crate::testing::{
    console, finish, launch, open_write, read_register, steps, store, write, write_register,
};
use crate::{Device, Held, Standard};

const LINE: u32 = 227;
const LIST: usize = 0x1000;
const SPRITE: usize = 0x2000;
const PICTURE: usize = 0x3000;
const FROM: usize = 0x4000;
const TO: usize = 0x5000;

/// A Copper list that changes a colour in line 60 and starts a blit of 4 lines
/// of 8 words there, under a picture of one plane with a sprite.
fn busy(standard: Standard) -> Machine {
    let mut machine = console(standard);
    let copy: Vec<u16> = (0..32).map(|word| 0x0101 * word + 1).collect();
    store(&mut machine, FROM, &copy);
    store(&mut machine, TO, &[0; 33]);
    store(&mut machine, PICTURE, &[0xF0F0; 1024]);
    store(&mut machine, SPRITE, &[0x3C40, 0x3E00, 1, 2, 3, 4, 0, 0]);
    let mut list = Vec::new();
    for (reg, value) in [
        (Reg::sprite_pointer_high(0), 0),
        (Reg::sprite_pointer_low(0), 0x2000),
        (Reg::bitplane_pointer_high(0), 0),
        (Reg::bitplane_pointer_low(0), 0x3000),
        (Reg::BLTCON0, 0x09F0),
        (Reg::BLTCON1, 0),
        (Reg::BLTAFWM, 0xFFFF),
        (Reg::BLTALWM, 0xFFFF),
        (Reg::BLTAMOD, 0),
        (Reg::BLTDMOD, 0),
        (Reg::BLTAPTH, 0),
        (Reg::BLTAPTL, 0x4000),
        (Reg::BLTDPTH, 0),
        (Reg::BLTDPTL, 0x5000),
    ] {
        list.extend([reg.offset(), value]);
    }
    list.extend([0x3C01, 0xFFFE]);
    list.extend([Reg::color(1).offset(), 0x0F00]);
    list.extend([Reg::BLTSIZE.offset(), 4 << 6 | 8]);
    let (first, second) = Instruction::END;
    list.extend([first, second]);
    store(&mut machine, LIST, &list);
    for (reg, value) in [
        (Reg::COP1LCH, 0),
        (Reg::COP1LCL, 0x1000),
        (Reg::DIWSTRT, 0x2C81),
        (Reg::DIWSTOP, 0x2CC1),
        (Reg::DDFSTRT, 0x38),
        (Reg::DDFSTOP, 0xD0),
        (Reg::BPLCON0, 0x1200),
        (Reg::INTENA, 0xC060),
        (Reg::DMACON, 0x8000 | DMAEN | COPEN | BLTEN | BPLEN | SPREN),
        // The danger bit: the list writes registers of the Blitter.
        (Reg::COPCON, 2),
        // The list runs in this field already.
        (Reg::COPJMP1, 0),
    ] {
        write_register(&mut machine, reg, value);
    }
    machine
}

fn position(machine: &Machine) -> (u16, u8) {
    (machine.alice.counter.line, machine.alice.counter.clock)
}

/// Runs to a step after which the condition holds.
fn until(machine: &mut Machine, mut done: impl FnMut(&Machine, Owner) -> bool) {
    for _ in 0..3 * 313 * LINE {
        let owner = step(machine);
        if done(machine, owner) {
            return;
        }
    }
    panic!("the condition does not come");
}

/// The Copper wakes in line 60, writes a colour and starts the Blitter; both
/// have only the slots that the allocator names.
#[test]
fn a_copper_list_and_a_blit_run_in_their_slots() {
    for standard in [Standard::Pal, Standard::Ntsc] {
        let machine = &mut busy(standard);
        until(machine, |machine, _| position(machine) == (59, 0x80));
        assert_eq!(machine.lisa.palette.rgb(1), 0);
        assert_eq!(machine.alice.blitter.pointer[0], 0x4000);

        until(machine, |machine, owner| {
            let changed = machine.lisa.palette.rgb(1) != 0;
            assert!(!changed || owner == Owner::Copper);
            changed
        });
        assert_eq!(machine.lisa.palette.rgb(1), 0x00FF_0000);
        assert_eq!(machine.alice.counter.line, 60);

        let request = |machine: &Machine| machine.paula.intreq & INT_BLIT != 0;
        assert!(!request(machine));
        let mut accesses = 0;
        until(machine, |machine, owner| {
            accesses += u32::from(owner == Owner::Blitter);
            request(machine)
        });
        // The last word is written after the request.
        until(machine, |machine, owner| {
            accesses += u32::from(owner == Owner::Blitter);
            !machine.alice.blitter.active()
        });
        assert_eq!(accesses, 64);
        let memory = machine.chip_ram();
        assert_eq!(memory[FROM..FROM + 64], memory[TO..TO + 64]);
        assert_eq!(memory[TO + 64..TO + 66], [0, 0]);
        assert_eq!(machine.interrupt_level(), 3);
    }
}

#[test]
fn planes_and_sprites_reach_lisa() {
    let machine = &mut busy(Standard::Pal);
    let mut seen = Vec::new();
    until(machine, |machine, owner| {
        let line = machine.alice.counter.line;
        if line == 61 {
            seen.push(owner);
        }
        line == 62
    });
    let count = |wanted| seen.iter().filter(|&&owner| owner == wanted).count();
    assert_eq!(count(Owner::Plane(0)), 20);
    assert_eq!(count(Owner::Refresh), 4);
    let sprite = [Owner::Sprite(0, false), Owner::Sprite(0, true)].map(count);
    assert_eq!(sprite, [1, 1]);
    assert_eq!(machine.lisa.shifters.data[0] >> 48, 0xF0F0);
    // The image of the second line.
    assert_eq!(machine.lisa.sprites.data_a[0] >> 48, 3);
    assert_eq!(machine.lisa.sprites.data_b[0] >> 48, 4);
}

/// A processor that asks while the Blitter keeps the bus waits for its end.
#[test]
fn the_processor_waits_for_a_greedy_blitter() {
    let machine = &mut console(Standard::Pal);
    write_register(machine, Reg::DMACON, 0x8000 | DMAEN | BLTEN | BLTPRI);
    write_register(machine, Reg::BLTCON0, 0x09F0);
    write_register(machine, Reg::BLTSIZE, 1 << 6 | 32);
    // Past the idle clocks at the start.
    steps(machine, 8);
    let waited = write(machine, 0x0010_0000, Size::Word, 1);
    assert!((50..70).contains(&waited), "{waited}");
    // The clock before the last write of the blit is the first free one.
    assert_eq!(machine.alice.blitter.rows, 0);

    // Without the bit it comes in between.
    write_register(machine, Reg::DMACON, BLTPRI);
    write_register(machine, Reg::BLTSIZE, 1 << 6 | 32);
    steps(machine, 8);
    let waited = write(machine, 0x0010_0000, Size::Word, 1);
    assert!(waited < 12, "{waited}");
}

#[test]
fn a_field_and_its_lines_count() {
    for (standard, lines) in [(Standard::Pal, 312), (Standard::Ntsc, 262)] {
        let machine = &mut console(standard);
        write_register(machine, Reg::INTENA, 0xC020);
        assert_eq!(machine.interrupt_level(), 0);
        until(machine, |machine, _| machine.interrupt_level() == 3);
        assert_eq!(position(machine), (0, 2));
        write_register(machine, Reg::INTREQ, 0x0020);
        let count = machine.cias[CIA_B].tod;
        let start = machine.board.next;
        until(machine, |machine, _| machine.interrupt_level() == 3);
        assert_eq!(machine.cias[CIA_B].tod - count, lines);
        assert_eq!(position(machine), (0, 2));
        let half_steps = (machine.board.next - start) / (machine.time().colour_clock() / 2);
        // The write above took two steps or more.
        let field = match standard {
            Standard::Pal => 2 * 312 * 227,
            Standard::Ntsc => 262 * 455,
        };
        assert!((field - 12..field).contains(&half_steps));
    }
}

/// Crate note 7.
#[test]
fn akiko_counts_313_lines_for_cia_a() {
    let machine = &mut Machine::new(launch(Standard::Pal)).unwrap();
    steps(machine, 312 * LINE);
    assert_eq!(machine.cias[CIA_B].tod, 312);
    assert_eq!(machine.cias[CIA_A].tod, 0);
    steps(machine, LINE);
    assert_eq!(machine.cias[CIA_A].tod, 1);
}

#[test]
fn a_joystick_reaches_its_registers() {
    let machine = &mut console(Standard::Pal);
    let port = DevicePath::port(1);
    machine.plug(port, Some(Device::Joystick)).unwrap();
    let fire = |machine: &mut Machine| crate::testing::read(machine, 0x00BF_E001, Size::Byte);
    assert_eq!(fire(machine), 0xFF);
    let idle = read_register(machine, Reg::JOY1DAT);
    let held = Held {
        directions: crate::direction::RIGHT,
        buttons: Buttons(Buttons::RED),
    };
    machine.set_held(port, held).unwrap();
    assert_eq!(fire(machine), 0x7F);
    // Right is bit 1, and bit 0 is its exclusive or with down.
    let changed = read_register(machine, Reg::JOY1DAT) ^ idle;
    assert_eq!(changed & 0x0303, 3);
    assert!(machine.set_held(DevicePath::port(0), held).is_err());
    assert!(machine.plug(DevicePath::port(2), None).is_err());
}

#[test]
fn reset_keeps_memory_and_the_ports() {
    let machine = &mut busy(Standard::Pal);
    machine
        .plug(DevicePath::port(0), Some(Device::Pad))
        .unwrap();
    write(machine, 0x00BF_E201, Size::Byte, 3);
    steps(machine, 1003);
    open_write(machine, 0x00BF_E301, Size::Byte, 0xFF);
    let (next, phase) = (machine.board.next, machine.board.e_phase);
    machine.reset();
    assert!(machine.board.overlay);
    assert_eq!((machine.board.next, machine.board.e_phase), (next, phase));
    assert_eq!(machine.alice.dmacon, 0);
    assert_eq!(machine.interrupt_level(), 0);
    assert_eq!(machine.device(DevicePath::port(0)), Some(Device::Pad));
    assert_eq!(machine.chip_ram()[FROM..FROM + 2], [0, 1]);
    assert_eq!(
        Machine::validate(&machine.scalars(), &machine.params),
        Ok(())
    );
    steps(machine, 20);
    assert_eq!(machine.cpu.bus.pipe.words[0], 0x4E71);
    assert_eq!(finish(machine), 0);
}
