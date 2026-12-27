// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use top_aga::copper::Instruction;
use top_aga::lisa::{BPAGEM, BPL32, SPAGEM, SPR32};
use top_aga::slot::{AUD0EN, BLTEN, BLTPRI, BPLEN, COPEN, DMAEN, DSKEN, SPREN};
use top_bus::DevicePath;
use top_cd32::pad::Buttons;
use top_m68020::ea::Size;
use top_paula::{INT_BLIT, INT_COPER, INT_DSKBLK, INT_INTEN, SET_CLR};
use top_state::Stateful;

use super::*;
use crate::testing::{
    console, finish, launch, open_write, program, read_register, steps, store, write,
    write_register,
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

/// Single-source half-clock delay (crate note 13). Two matching samples
/// wake STOP exactly at the end of the Copper MOVE slot.
#[test]
fn copper_request_reaches_the_stopped_cpu_in_the_second_half_slot() {
    let mut image = launch(Standard::Pal);
    program(&mut image, 0x100, &[0x4E72, 0x2000]);
    let machine = &mut Machine::new(image).unwrap();
    steps(machine, 20);
    assert!(machine.cpu.registers.stopped);
    let (end, mask) = Instruction::END;
    store(
        machine,
        LIST,
        &[Reg::INTREQ.offset(), SET_CLR | INT_COPER, end, mask],
    );
    write_register(machine, Reg::INTENA, SET_CLR | INT_INTEN | INT_COPER);
    write_register(machine, Reg::COP1LCL, 0x1000);
    write_register(machine, Reg::DMACON, SET_CLR | DMAEN | COPEN);
    write_register(machine, Reg::COPJMP1, 0);
    until(machine, |machine, owner| {
        if machine.interrupt_level() == 0 {
            assert!(machine.cpu.registers.stopped);
            return false;
        }
        assert_eq!(owner, Owner::Copper);
        true
    });
    assert_eq!(machine.cpu.pending.ipl, 3);
    assert!(!machine.cpu.registers.stopped);
    assert_eq!(
        machine.cpu.pending.exception_step,
        top_m68020::pending::EXCEPTION_ACK
    );
    assert!(machine.cpu.bus.transfer.is_none());
    step(machine);
    assert_eq!(machine.cpu.pending.vector, 27);
    assert_eq!(machine.paula.intreq & INT_COPER, INT_COPER);
}

/// Channel 0 plays four words over and over, each from its slot.
#[test]
fn sound_words_reach_paula_from_their_slots() {
    let machine = &mut console(Standard::Pal);
    store(machine, FROM, &[0x0102, 0x0304, 0x0506, 0x0708]);
    for (reg, value) in [
        (Reg::AUD0LCH, 0),
        (Reg::AUD0LCL, 0x4000),
        (Reg::AUD0LEN, 4),
        (Reg::AUD0PER, 300),
        (Reg::AUD0VOL, 64),
        (Reg::DMACON, 0x8000 | DMAEN | AUD0EN),
    ] {
        write_register(machine, reg, value);
    }
    let mut played = Vec::new();
    let mut pointers = Vec::new();
    for _ in 0..12 * LINE {
        if step(machine) == Owner::Audio(0) {
            assert_eq!(machine.alice.counter.clock, 0x0D + 3);
            pointers.push(machine.alice.dma.audio_pointer[0]);
        }
        let sample = machine.paula.output()[0];
        if sample != 0 && played.last() != Some(&sample) {
            played.push(sample);
        }
    }
    // Discard the first fetch, play four words, then prefetch the first
    // word of the next block while the last pair of samples plays.
    assert_eq!(pointers, [0x4000, 0x4002, 0x4004, 0x4006, 0x4000, 0x4002]);
    assert_eq!(played, [64, 128, 192, 256, 320, 384, 448, 512]);
}

/// Without a drive a read stores zeros and ends with its interrupt.
#[test]
fn a_disk_read_clears_its_words() {
    let machine = &mut console(Standard::Pal);
    store(machine, TO, &[0xFFFF; 12]);
    for (reg, value) in [
        (Reg::DSKPTH, 0),
        (Reg::DSKPTL, 0x5000),
        (Reg::DSKSYNC, 0),
        (Reg::ADKCON, 0x8100),
        (Reg::DMACON, 0x8000 | DMAEN | DSKEN),
        (Reg::DSKLEN, 0x800A),
        (Reg::DSKLEN, 0x800A),
    ] {
        write_register(machine, reg, value);
    }
    let mut words = 0;
    until(machine, |machine, owner| {
        words += u32::from(owner == Owner::Disk);
        machine.paula.intreq & INT_DSKBLK != 0
    });
    assert_eq!(words, 10);
    assert_eq!(machine.alice.dma.disk_pointer, 0x5014);
    let memory = machine.chip_ram();
    assert_eq!(memory[TO..TO + 20], [0; 20]);
    assert_eq!(memory[TO + 20..TO + 24], [0xFF; 4]);
}

/// A disk write with no drive consumes the last word in Chip RAM and
/// wraps to zero. The CPU overlay has no bearing on the DMA address.
#[test]
fn disk_output_consumes_words_across_the_chip_ram_wrap() {
    let machine = &mut console(Standard::Ntsc);
    store(machine, CHIP_RAM_BYTES - 2, &[0x1234]);
    store(machine, 0, &[0x5678]);
    for (reg, value) in [
        (Reg::DSKPTH, 0x1F),
        (Reg::DSKPTL, 0xFFFE),
        (Reg::DMACON, SET_CLR | DMAEN | DSKEN),
        (Reg::DSKLEN, 0xC002),
        (Reg::DSKLEN, 0xC002),
    ] {
        write_register(machine, reg, value);
    }
    let mut addresses = Vec::new();
    until(machine, |machine, owner| {
        if owner == Owner::Disk {
            addresses.push(machine.alice.dma.disk_pointer);
        }
        machine.paula.intreq & INT_DSKBLK != 0
    });
    assert_eq!(addresses, [0, 2]);
    assert_eq!(&machine.chip_ram()[CHIP_RAM_BYTES - 2..], &[0x12, 0x34]);
    assert_eq!(&machine.chip_ram()[..2], &[0x56, 0x78]);
}

/// Crate note 11.
#[test]
fn the_fire_button_of_port_two_freezes_the_beam_position() {
    let machine = &mut console(Standard::Pal);
    let port = DevicePath::port(1);
    machine.plug(port, Some(Device::Joystick)).unwrap();
    until(machine, |machine, _| position(machine) == (100, 50));
    write_register(machine, Reg::BPLCON0, 8);
    let held = Held {
        directions: 0,
        buttons: Buttons(Buttons::RED),
    };
    let first = read_register(machine, Reg::VHPOSR);
    assert_ne!(first, read_register(machine, Reg::VHPOSR));
    machine.set_held(port, held).unwrap();
    let frozen = read_register(machine, Reg::VHPOSR);
    steps(machine, 300);
    assert_eq!(read_register(machine, Reg::VHPOSR), frozen);
}

/// Runs one active PAL display line (line `$81`) for plane 0 and returns the
/// 64-bit data values Lisa received together with the post-line pointer.
fn run_plane_line(fmode: u16, ddfstop: u16, start_ptr: u16, modulo: u16) -> (Vec<u64>, u32) {
    let machine = &mut console(Standard::Pal);
    store(
        machine,
        PICTURE,
        &[
            0x1111, 0x2222, 0x3333, 0x4444, 0x5555, 0x6666, 0x7777, 0x8888, 0x9999, 0xAAAA, 0xBBBB,
            0xCCCC,
        ],
    );
    for (reg, value) in [
        (Reg::DIWSTRT, 0x8181),
        (Reg::DIWSTOP, 0x82C1),
        (Reg::DDFSTRT, 0x38),
        (Reg::DDFSTOP, ddfstop),
        (Reg::BPLCON0, 0x1000),
        (Reg::FMODE, fmode),
        (Reg::bitplane_pointer_high(0), 0),
        (Reg::bitplane_pointer_low(0), start_ptr),
        (Reg::BPL1MOD, modulo),
        (Reg::DMACON, SET_CLR | DMAEN | BPLEN),
    ] {
        write_register(machine, reg, value);
    }
    let mut fetched = Vec::new();
    let mut pending_samples: Vec<u8> = Vec::new();
    until(machine, |machine, owner| {
        for remaining in &mut pending_samples {
            *remaining -= 1;
            if *remaining == 0 {
                fetched.push(machine.lisa.shifters.data[0]);
            }
        }
        pending_samples.retain(|&remaining| remaining > 0);
        if owner == Owner::Plane(0) {
            // BPL1DAT lands in Lisa's shifters after DELAY_BPL_DATA = 16 SHRES
            // pixels (two colour clocks).
            pending_samples.push(2);
        }
        position(machine) == (0x82, 0x10)
    });
    (fetched, machine.alice.planes.pointer[0])
}

#[test]
fn wide_bitplane_fetches_deliver_aligned_and_unaligned_words_to_lisa() {
    // FMODE = BPL32: 2 fetches of 32 bits (DDFSTRT=$38, DDFSTOP=$48).
    let (aligned, ptr) = run_plane_line(BPL32, 0x48, 0x3000, 4);
    assert_eq!(aligned, [0x1111_2222_0000_0000, 0x3333_4444_0000_0000]);
    assert_eq!(ptr, 0x300C);

    // Unaligned +2 duplicates the low word of each long word and suppresses carry on modulo +2.
    let (unaligned, ptr) = run_plane_line(BPL32, 0x48, 0x3002, 2);
    assert_eq!(unaligned, [0x2222_2222_0000_0000, 0x4444_4444_0000_0000]);
    assert_eq!(ptr, 0x3008);

    // FMODE = BPAGEM (mode 2): duplicates the selected 16-bit word at every alignment.
    let (mode2, ptr) = run_plane_line(BPAGEM, 0x48, 0x3000, 0);
    assert_eq!(mode2, [0x1111_1111_0000_0000, 0x3333_3333_0000_0000]);
    assert_eq!(ptr, 0x3008);

    // FMODE = BPL32 | BPAGEM (64-bit): 2 fetches of 64 bits (DDFSTRT=$38, DDFSTOP=$58).
    let wide = BPL32 | BPAGEM;
    let (aligned64, ptr) = run_plane_line(wide, 0x58, 0x3000, 0);
    assert_eq!(aligned64, [0x1111_2222_3333_4444, 0x5555_6666_7777_8888]);
    assert_eq!(ptr, 0x3010);

    // Unaligned +4 repeats the upper long word twice per 64-bit fetch.
    let (unaligned4, ptr) = run_plane_line(wide, 0x58, 0x3004, 0xFFFC);
    assert_eq!(unaligned4, [0x3333_4444_3333_4444, 0x7777_8888_7777_8888]);
    // Second fetch at 0x300C + 8 - 4 drops the carry out of bits 2-0 -> 0x3008.
    assert_eq!(ptr, 0x3008);

    // Unaligned +6 duplicates the upper long word's low word across all 4 words.
    let (unaligned6, ptr) = run_plane_line(wide, 0x58, 0x3006, 2);
    assert_eq!(unaligned6, [0x4444_4444_4444_4444, 0x8888_8888_8888_8888]);
    // Second fetch at 0x300E + 8 + 2 drops the carry out of bits 2-0 -> 0x3010.
    assert_eq!(ptr, 0x3010);
}

#[test]
fn wide_sprite_fetches_load_32_and_64_pixel_sprites_and_control_words() {
    // 32-pixel sprite (SPR32): 8-byte header, 2 image lines, 8-byte terminator.
    let machine = &mut console(Standard::Pal);
    store(
        machine,
        SPRITE,
        &[
            0x3C40, 0xDEAD, 0x3E00, 0xBEEF, // POS + pad, CTL + pad
            0x1111, 0x2222, 0x3333, 0x4444, // line $3C DATA, DATB
            0x5555, 0x6666, 0x7777, 0x8888, // line $3D DATA, DATB
            0x0000, 0xCAFE, 0x0000, 0xF00D, // line $3E terminator
        ],
    );
    for (reg, value) in [
        (Reg::FMODE, SPR32),
        (Reg::sprite_pointer_high(0), 0),
        (Reg::sprite_pointer_low(0), 0x2000),
        (Reg::DMACON, SET_CLR | DMAEN | SPREN),
    ] {
        write_register(machine, reg, value);
    }
    until(machine, |machine, _| position(machine) == (0x3C, 0x50));
    assert_eq!(machine.alice.sprites.position[0], 0x3C40);
    assert_eq!(machine.alice.sprites.control[0], 0x3E00);
    assert_eq!(machine.lisa.sprites.data_a[0], 0x1111_2222_0000_0000);
    assert_eq!(machine.lisa.sprites.data_b[0], 0x3333_4444_0000_0000);
    assert_eq!(machine.lisa.sprites.armed, 1);

    until(machine, |machine, _| position(machine) == (0x3E, 0x50));
    assert_eq!(machine.lisa.sprites.data_a[0], 0x5555_6666_0000_0000);
    assert_eq!(machine.lisa.sprites.data_b[0], 0x7777_8888_0000_0000);
    assert_eq!(machine.lisa.sprites.armed, 0);
    assert_eq!(machine.alice.sprites.pointer[0], 0x2020);
}

#[test]
fn sixty_four_pixel_and_double_cas_sprites_follow_fmode_alignment() {
    // 64-pixel sprite (SPR32 | SPAGEM), aligned at 0x2000 and unaligned (+4) at 0x2104.
    let machine = &mut console(Standard::Pal);
    store(
        machine,
        SPRITE,
        &[
            0x3C40, 0xAAAA, 0xBBBB, 0xCCCC, // POS + 3 pad words
            0x3D00, 0xDDDD, 0xEEEE, 0xFFFF, // CTL + 3 pad words
            0x0123, 0x4567, 0x89AB, 0xCDEF, // line $3C DATA (64 bits)
            0xFEDC, 0xBA98, 0x7654, 0x3210, // line $3C DATB (64 bits)
            0x0000, 0x1111, 0x2222, 0x3333, // terminator POS
            0x0000, 0x4444, 0x5555, 0x6666, // terminator CTL
        ],
    );
    store(
        machine,
        0x2104,
        &[
            0x3C50, 0x1010, 0x2020, 0x3030, // POS at +4
            0x3D00, 0x4040, 0x5050, 0x6060, // CTL at +C
            0xA1A2, 0xB1B2, 0xC1C2, 0xD1D2, // DATA at +14 (upper long word repeats)
            0xE1E2, 0xF1F2, 0x0102, 0x0304, // DATB at +1C (upper long word repeats)
            0x0000, 0x0000, 0x0000, 0x0000, // terminator POS
            0x0000, 0x0000, 0x0000, 0x0000, // terminator CTL
        ],
    );
    for (reg, value) in [
        (Reg::FMODE, SPR32 | SPAGEM),
        (Reg::sprite_pointer_high(0), 0),
        (Reg::sprite_pointer_low(0), 0x2000),
        (Reg::sprite_pointer_high(1), 0),
        (Reg::sprite_pointer_low(1), 0x2104),
        (Reg::DMACON, SET_CLR | DMAEN | SPREN),
    ] {
        write_register(machine, reg, value);
    }
    until(machine, |machine, _| position(machine) == (0x3C, 0x50));
    assert_eq!(machine.lisa.sprites.data_a[0], 0x0123_4567_89AB_CDEF);
    assert_eq!(machine.lisa.sprites.data_b[0], 0xFEDC_BA98_7654_3210);
    assert_eq!(machine.lisa.sprites.data_a[1], 0xA1A2_B1B2_A1A2_B1B2);
    assert_eq!(machine.lisa.sprites.data_b[1], 0xE1E2_F1F2_E1E2_F1F2);
    assert_eq!(machine.lisa.sprites.armed, 0b11);
    until(machine, |machine, _| position(machine) == (0x3D, 0x50));
    assert_eq!(machine.lisa.sprites.armed, 0);
    assert_eq!(machine.alice.sprites.pointer[0], 0x2030);
    assert_eq!(machine.alice.sprites.pointer[1], 0x2134);

    // SPAGEM (mode 2): duplicates the selected word of each long word.
    let machine = &mut console(Standard::Pal);
    store(
        machine,
        SPRITE,
        &[
            0x3C40, 0x9999, 0x3D00, 0x8888, // POS, CTL
            0x1357, 0x2468, 0xACE0, 0xBDF1, // line $3C DATA, DATB
            0x0000, 0x0000, 0x0000, 0x0000,
        ],
    );
    for (reg, value) in [
        (Reg::FMODE, SPAGEM),
        (Reg::sprite_pointer_high(0), 0),
        (Reg::sprite_pointer_low(0), 0x2000),
        (Reg::DMACON, SET_CLR | DMAEN | SPREN),
    ] {
        write_register(machine, reg, value);
    }
    until(machine, |machine, _| position(machine) == (0x3C, 0x50));
    assert_eq!(machine.lisa.sprites.data_a[0], 0x1357_1357_0000_0000);
    assert_eq!(machine.lisa.sprites.data_b[0], 0xACE0_ACE0_0000_0000);
}

/// Copper mid-line colour and control writes render at exact R-5 pixel delays
/// on both PAL (227 clocks) and NTSC (alternating 227/228 clocks), while Lisa's
/// horizontal counter stays locked to `2c - 6` low-resolution pixels.
#[test]
fn copper_midline_color_and_control_writes_land_at_r5_pixel_boundaries() {
    use top_aga::lisa::pipeline::{
        DELAY_BPLAM, DELAY_COLOR, DELAY_EHB, DELAY_SPRITE_BANK, WriteKind,
    };
    use top_aga::lisa::{BPLCON3_RESET, KILLEHB, LOCT};

    for standard in [Standard::Pal, Standard::Ntsc] {
        let machine = &mut console(standard);
        // Active line $50: wait for H=$46, change COLOR00 high+low, BPLCON4, BPLCON2.
        let (end_hi, end_lo) = Instruction::END;
        let list = [
            0x5047,
            0xFFFE, // WAIT V=$50, H=$46
            Reg::color(0).offset(),
            0x0F00, // COLOR00 high -> 0x00FF_0000
            Reg::BPLCON3.offset(),
            BPLCON3_RESET | LOCT,
            Reg::color(0).offset(),
            0x0123, // COLOR00 low -> 0x00F1_0203
            Reg::BPLCON4.offset(),
            0x4021, // ESPRM=2 at +6, BPLAM=0x40 at +14
            Reg::BPLCON2.offset(),
            KILLEHB, // control[2] at +16, EHB kill at +18
            end_hi,
            end_lo,
        ];
        store(machine, LIST, &list);
        for (reg, value) in [
            (Reg::COP1LCH, 0),
            (Reg::COP1LCL, 0x1000),
            (Reg::BPLCON0, 0x6000),
            (Reg::DMACON, SET_CLR | DMAEN | COPEN),
            (Reg::COPJMP1, 0),
        ] {
            write_register(machine, reg, value);
        }

        // Advance to line $50 slot $03 (counter == 6) and check counter alignment.
        until(machine, |machine, _| position(machine) == (0x50, 0x06));
        assert_eq!(machine.lisa.counter, 8);

        // Record every pixel of the active middle of line $50 together with the
        // exact start-of-slot Lisa counter of each Copper write.
        let mut line_pixels = Vec::new();
        let mut writes = Vec::new();
        let mut bplcon4_bank_at = None;
        let mut bplcon4_bplam_at = None;
        let mut ehb_killed_at = None;
        let start_h = machine.lisa.counter;

        for _ in 0..120 {
            let h_before = machine.lisa.counter;
            let (owner, pixels) = step_with_pixels(machine);
            if let Some(last) = (owner == Owner::Copper)
                .then(|| machine.lisa.pipeline.active().last())
                .flatten()
                .filter(|entry| entry.elapsed == 8)
            {
                writes.push((last.kind, h_before));
            }
            line_pixels.extend_from_slice(&pixels);
            if bplcon4_bank_at.is_none() && (machine.lisa.control[4] & 0x00FF) == 0x0021 {
                bplcon4_bank_at = Some(h_before);
            }
            if bplcon4_bplam_at.is_none() && (machine.lisa.control[4] & 0xFF00) == 0x4000 {
                bplcon4_bplam_at = Some(h_before);
            }
            if ehb_killed_at.is_none() && !machine.lisa.ehb() {
                ehb_killed_at = Some(h_before);
            }
        }

        // Five Copper writes: COLOR00 hi, BPLCON3, COLOR00 lo, BPLCON4, BPLCON2.
        assert_eq!(
            writes.iter().map(|&(kind, _)| kind).collect::<Vec<_>>(),
            [
                WriteKind::Color,
                WriteKind::BplCon3,
                WriteKind::Color,
                WriteKind::BplCon4,
                WriteKind::BplCon2,
            ]
        );
        let idx = |h: u16| usize::from(h - start_h);
        let c0_hi = idx(writes[0].1) + usize::from(DELAY_COLOR);
        let c0_lo = idx(writes[2].1) + usize::from(DELAY_COLOR);
        assert_eq!(line_pixels[c0_hi - 1], 0x0000_0000);
        assert_eq!(line_pixels[c0_hi], 0x00FF_0000);
        assert_eq!(line_pixels[c0_lo - 1], 0x00FF_0000);
        assert_eq!(line_pixels[c0_lo], 0x00F1_0203);

        // BPLCON4 sprite bank (delay 6) lands in the write's own colour clock,
        // BPLAM (delay 14) one slot later, and KILLEHB (delay 18) two slots later.
        let slot_of = |delay: u8| u16::from(delay / 8) * 8;
        assert_eq!(
            bplcon4_bank_at,
            Some(writes[3].1 + slot_of(DELAY_SPRITE_BANK))
        );
        assert_eq!(bplcon4_bplam_at, Some(writes[3].1 + slot_of(DELAY_BPLAM)));
        assert_eq!(ehb_killed_at, Some(writes[4].1 + slot_of(DELAY_EHB)));

        // Verify horizontal counter wraps cleanly across subsequent lines (including
        // NTSC alternating 227- and 228-clock lines).
        until(machine, |machine, _| position(machine) == (0x52, 0x06));
        assert_eq!(machine.lisa.counter, 8);
        until(machine, |machine, _| position(machine) == (0x53, 0x06));
        assert_eq!(machine.lisa.counter, 8);
    }
}
