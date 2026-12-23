// SPDX-License-Identifier: MPL-2.0
//! Synthetic ST018 CPU, bridge, firmware and continuation fixtures.

use crate::snes::{WithMachine, assert_play_matches_reference};
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_state::file::Directory;
use top_time::Time;

use super::{
    Board, BootError, BootMode, DebugRequest, IplRequest, ST018_CART_ROM_BYTES,
    ST018_DATA_ROM_BYTES, ST018_PROGRAM_ROM_BYTES, ST018_SRAM_BYTES, Snes, SnesDebugExt, SnesExt,
    SnesRunExt, SnesStateExt, St018FirmwareError, St018FirmwareInput, St018FirmwareRole,
    St018FirmwareSpec, St018RomDigests, StopOutcome, board::PowerOnPolicy, cart::Mapper,
};
use crate::System;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// Poll CPU_TO_ARM, read the latch, XOR with $5A, retain the reply in RAM, and signal.
const MAILBOX: &[u32] = &[
    0xe3a0_0101, // mov r0, #$40000000
    0xe3a0_320e, // mov r3, #$e0000000
    0xe5d0_1020, // ldrb r1, [r0, #$20]
    0xe311_0008, // tst r1, #8
    0x0aff_fffc, // beq $08
    0xe5d0_2010, // ldrb r2, [r0, #$10]
    0xe222_205a, // eor r2, r2, #$5a
    0xe5c0_2000, // strb r2, [r0]
    0xe5c3_2000, // strb r2, [r3]
    0xe5c0_2010, // strb r2, [r0, #$10]
    0xeaff_fff6, // b $08
];

fn cart(code: &[u8]) -> Vec<u8> {
    let mut rom = vec![0; ST018_CART_ROM_BYTES];
    rom[..code.len()].copy_from_slice(code);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000_u16.to_le_bytes());
    rom
}

fn images(code: &[u32], data_word: u32) -> (Vec<u8>, St018FirmwareSpec) {
    let mut image = vec![0; ST018_PROGRAM_ROM_BYTES + ST018_DATA_ROM_BYTES];
    let (program, data) = image.split_at_mut(ST018_PROGRAM_ROM_BYTES);
    for (word, bytes) in code.iter().zip(program.chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    data[..4].copy_from_slice(&data_word.to_le_bytes());
    let spec = St018FirmwareSpec {
        program: St018RomDigests::compute(program),
        data: St018RomDigests::compute(data),
    };
    (image, spec)
}

fn boot(cpu: &[u8], arm: &[u32], data_word: u32) -> System<Snes> {
    let (image, spec) = images(arm, data_word);
    System::snes_boot_with_st018_spec(
        Board::default(),
        cart(cpu).into_boxed_slice(),
        &spec,
        St018FirmwareInput::Combined(&image),
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap()
}

fn run(system: &mut System<Snes>, cut: Time) {
    assert_eq!(
        system.run_snes(cut, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(cut)
    );
}

fn run_to(system: &mut System<Snes>, cycle: u64) {
    run(system, Time::snes_master(cycle));
}

fn split<'a>(program: &'a [&'a [u8]], data: &'a [&'a [u8]]) -> St018FirmwareInput<'a> {
    St018FirmwareInput::Split { program, data }
}

#[test]
fn firmware_roles_verify_independently_and_reject_bad_inputs() {
    use St018FirmwareError as E;
    use St018FirmwareRole::{Combined, Data, Program};

    let (image, spec) = images(MAILBOX, 0x1234_5678);
    let (program, data) = image.split_at(ST018_PROGRAM_ROM_BYTES);
    let verify = |input: St018FirmwareInput<'_>| {
        top_cart::snes::verify_st018_firmware(&spec, input).map(|verified| verified.into_parts().2)
    };

    assert_eq!(verify(split(&[program], &[data])), Ok(spec));
    assert_eq!(verify(St018FirmwareInput::Combined(&image)), Ok(spec));
    assert_eq!(verify(split(&[], &[data])), Err(E::MissingRole(Program)));
    assert_eq!(verify(split(&[program], &[])), Err(E::MissingRole(Data)));
    assert_eq!(
        verify(split(&[program, program], &[data])),
        Err(E::AmbiguousRole {
            role: Program,
            candidates: 2
        })
    );
    assert_eq!(
        verify(split(&[data], &[program])),
        Err(E::InvalidSize {
            role: Program,
            actual: ST018_DATA_ROM_BYTES
        })
    );
    assert_eq!(
        verify(split(&[program], &[&data[..data.len() - 1]])),
        Err(E::InvalidSize {
            role: Data,
            actual: ST018_DATA_ROM_BYTES - 1
        })
    );
    assert_eq!(
        verify(St018FirmwareInput::Combined(&image[..image.len() - 1])),
        Err(E::InvalidSize {
            role: Combined,
            actual: image.len() - 1
        })
    );

    let mut corrupt = image.clone();
    corrupt[0] ^= 1;
    assert_eq!(
        verify(St018FirmwareInput::Combined(&corrupt)),
        Err(E::InvalidDigest(Program))
    );
    corrupt[0] ^= 1;
    corrupt[ST018_PROGRAM_ROM_BYTES] ^= 1;
    assert_eq!(
        verify(St018FirmwareInput::Combined(&corrupt)),
        Err(E::InvalidDigest(Data))
    );

    assert!(matches!(
        System::<Snes>::snes_boot(
            Board::default(),
            Mapper::St018,
            cart(&[0xdb]).into_boxed_slice(),
            ST018_SRAM_BYTES,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        ),
        Err(BootError::St018Firmware(E::MissingRole(Program)))
    ));
}

#[test]
fn st018_header_resolution_and_cartridge_decode() {
    use top_cart::snes::{SramKind, resolve_header_fallback};

    let mut rom = cart(&[0x78]);
    rom[0x7fbf] = 2;
    rom[0x7fd5..=0x7fd8].copy_from_slice(&[0x30, 0xf5, 9, 3]);
    let (profile, _) = resolve_header_fallback(&rom).unwrap();
    assert_eq!(profile.mapper, Mapper::St018);
    assert_eq!(profile.sram, SramKind::Battery(ST018_SRAM_BYTES));
    assert!(profile.fast_rom);
    rom[0x7fbf] = 1;
    assert!(resolve_header_fallback(&rom).is_err());

    let mut system = boot(&[0xdb], MAILBOX, 0);
    system.with_machine(|m| {
        assert_eq!(m.peek(0x40_0000), 0xdb);
        assert_eq!(m.peek(0xc0_8000), 0xdb);
        m.write(0x70_a000, 0x6a, 0, false);
        assert_eq!(m.peek(0xff_0000), 0x6a);
    });
    assert_eq!(system.snes_st018_ram().unwrap()[0], 0);
}

#[test]
fn mailbox_mirrors_open_bus_and_reset_preserve_latches() {
    let mut system = boot(&[0xdb], MAILBOX, 0);
    run_to(&mut system, 100);
    for value in 0..16 {
        let start = 100 + u64::from(value) * 100;
        system.with_machine(|m| {
            m.write(0x00_3802, 0xfe, start, false);
            m.write(0x80_3883, value, start, false);
            assert_eq!(m.peek(0xbf_38fd), 0x88);
        });
        run_to(&mut system, start + 80);
        system.with_machine(|m| {
            for mirror in [0x00_3800, 0x00_3801, 0x3f_38f8, 0x80_3800, 0xbf_3801] {
                assert_eq!(m.peek(mirror), value ^ 0x5a);
            }
            let now = m.state.master;
            m.write(0x00_3805, 0xff, now, false);
            assert_eq!(m.peek(0x3804), 0x05);
            assert_eq!(m.peek(0x3806), 0xff);
            assert_eq!(m.read(0x3801), value ^ 0x5a);
            assert_eq!(m.peek(0x3804), 0x04);
            assert_eq!(m.read(0x3882), value ^ 0x5a); // current S-CPU MDR
            assert_eq!(m.peek(0x3804), 0);
            assert_eq!(m.read(0x3800), value ^ 0x5a); // empty reads retain the latch
            m.write(0x3804, 0, now, false);
            assert_eq!(m.peek(0x3804), 0x80);
        });
        assert_eq!(system.snes_st018_pc(), Some(0));
        assert_eq!(system.snes_st018_registers().unwrap().cpsr, 0xd3);
        run_to(&mut system, start + 100);
    }
}

#[test]
fn arm_reads_data_rom_aligns_word_store_and_executes_from_ram() {
    let program = [
        0xe3a0_020a, // mov r0, #$a0000000
        0xe3a0_120e, // mov r1, #$e0000000
        0xe590_2000, // ldr r2, [r0]
        0xe581_2002, // str r2, [r1, #2] -> aligned
        0xe591_3001, // ldr r3, [r1, #1] -> ROR 8
        0xe580_3000, // str r3, [r0] -> ignored in data ROM
        0xe585_3000, // str r3, [r5] -> ignored in program ROM
        0xe5d0_4003, // ldrb r4, [r0, #3]
        0xe1a0_f001, // mov pc, r1
    ];
    let mut system = boot(&[0xdb], &program, 0xeaff_fffe); // b to self in work RAM
    run_to(&mut system, 100);
    let regs = system.snes_st018_registers().unwrap();
    assert_eq!(regs.r[2], 0xeaff_fffe);
    assert_eq!(regs.r[3], 0xfeea_ffff);
    assert_eq!(regs.r[4], 0xea);
    assert_eq!(system.snes_st018_pc(), Some(0xe000_0000));
    assert_eq!(system.snes_st018_peek(0xa000_8000), Some(0xfe));
    assert_eq!(system.snes_st018_peek(0xe000_4003), Some(0xea));
    assert_eq!(system.snes_st018_peek(0x0002_0000), Some(0x0a));
    for unmapped in [
        0x1000_0000,
        0x2000_0000,
        0x6000_0000,
        0x8000_0000,
        0xc000_0000,
    ] {
        assert_eq!(system.snes_st018_peek(unmapped), Some(0));
    }
    system.with_machine(|m| m.write(0x3804, 0x80, 100, false));
    run_to(&mut system, 400);
    assert_eq!(system.snes_st018_registers(), Some(regs));
    system.with_machine(|m| m.write(0x3804, 0, 400, false));
    assert_eq!(system.snes_st018_pc(), Some(0));
    assert_eq!(system.snes_st018_peek(0xe000_0000), Some(0xfe));
    assert!(system.snes_reset_at(Time::snes_master(500)));
    run_to(&mut system, 600);
    assert_eq!(system.snes_st018_pc(), Some(0xe000_0000));
    assert_eq!(system.snes_st018_peek(0xe000_0000), Some(0xfe));
}

#[test]
fn armv4_encodings_trap_and_armv3_multiply_uses_booth_timing() {
    for opcode in [0xe12f_ff10, 0xe1d0_10b0, 0xe081_0293, 0xee00_0010] {
        let mut system = boot(&[0xdb], &[opcode, 0xeaff_fffe], 0);
        run_to(&mut system, 50);
        assert_eq!(system.snes_st018_pc(), Some(4));
        assert_eq!(system.snes_st018_registers().unwrap().cpsr, 0xdb);
    }

    // MSR CPSR_c with the System/Thumb bits set, then with SVC26 selected.
    let mut system = boot(&[0xdb], &[0xe321_f0ff, 0xe321_f0c3, 0xeaff_fffe], 0);
    run_to(&mut system, 30);
    assert_eq!(system.snes_st018_registers().unwrap().cpsr, 0xd3);

    let program = [0xe3a0_10ff, 0xe3a0_2002, 0xe003_0192, 0xeaff_fffe];
    let mut system = boot(&[0xdb], &program, 0);
    run_to(&mut system, 4);
    let before = system.machine().state.st018.unwrap().next_cycle;
    assert_eq!(before, 4); // two refill cycles plus the two MOVs
    run_to(&mut system, 5);
    let after = system.machine().state.st018.unwrap().next_cycle;
    assert_eq!(after - before, 6); // 1S + 5I for multiplier $ff
    assert_eq!(system.snes_st018_registers().unwrap().r[3], 510);
}

#[test]
fn real_host_bus_and_irregular_positional_and_file_cuts_agree() {
    // LDA #$21; STA $3883; poll $3804 for a reply; LDA $3801;
    // STA $0000; LDA $3802 to acknowledge; STP.
    let cpu = [
        0xa9, 0x21, 0x8d, 0x83, 0x38, 0xad, 0x04, 0x38, 0x29, 0x05, 0xc9, 0x05, 0xd0, 0xf7, 0xad,
        0x01, 0x38, 0x8d, 0x00, 0x00, 0xad, 0x02, 0x38, 0xdb,
    ];
    let mut straight = boot(&cpu, MAILBOX, 0);
    let end = Time::snes_master(8000);
    run(&mut straight, end);
    assert_eq!(straight.snes_peek(0x7e_0000), Some(0x7b));
    assert_eq!(straight.snes_peek(0x3804), Some(0x80));

    let mut resumed = boot(&cpu, MAILBOX, 0);
    run(&mut resumed, Time::snes_apu(17));
    run_to(&mut resumed, 101);
    let mut scratch = resumed.state_scratch();
    let mut positional = vec![0; resumed.snes_positional_len()];
    resumed
        .save_snes_positional(&mut positional, &mut scratch)
        .unwrap();
    let mut restored = boot(&cpu, MAILBOX, 0);
    restored
        .load_snes_positional(&positional, &mut scratch)
        .unwrap();
    let stop = restored.run_snes(
        Time::snes_master(937),
        DebugRequest {
            st018_pcs: &[0x24],
            ..DebugRequest::default()
        },
        &mut (),
    );
    assert!(matches!(stop, StopOutcome::Stopped(stop) if stop.reasons.st018_pc == Some(0x24)));
    assert_eq!(restored.snes_peek(0x3804), Some(0x81));
    let before_file = restored.snes_st018_registers();
    let (size, entries) = restored.snes_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let used = restored.save_snes_file(&mut file, &mut scratch).unwrap();
    resumed
        .load_snes_file(&file[..used], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(resumed.snes_st018_registers(), before_file);
    assert_eq!(resumed.snes_st018_peek(0xe000_0000), Some(0x7b));
    run(&mut resumed, Time::snes_apu(1301));
    run(&mut resumed, end);
    resumed
        .save_snes_positional(&mut positional, &mut scratch)
        .unwrap();
    let mut expected = vec![0; straight.snes_positional_len()];
    straight
        .save_snes_positional(&mut expected, &mut scratch)
        .unwrap();
    assert!(
        positional == expected,
        "all scalar and memory blocks should match"
    );
}

#[test]
fn play_fast_path_matches_the_reference_loop() {
    // Hold and release the ARM, then exchange a new byte in every pass.
    let cpu = [
        0xa9, 0x01, 0x8d, 0x04, 0x38, // LDA #1; STA $3804
        0xa9, 0x00, 0x8d, 0x04, 0x38, // LDA #0; STA $3804
        0xee, 0x11, 0x00, // next: INC $0011
        0xad, 0x11, 0x00, // LDA $0011
        0x8d, 0x02, 0x38, // STA $3802
        0xad, 0x04, 0x38, // poll: LDA $3804
        0x29, 0x01, // AND #1
        0xf0, 0xf9, // BEQ poll
        0xad, 0x00, 0x38, // LDA $3800
        0x8d, 0x10, 0x00, // STA $0010
        0x80, 0xe8, // BRA next
    ];
    for reset_at in [None, Some(25_001), Some(39_375)] {
        assert_play_matches_reference(|| boot(&cpu, MAILBOX, 0), reset_at);
    }
    let mut system = boot(&cpu, MAILBOX, 0);
    run_to(&mut system, 160_000);
    assert!(system.snes_peek(0x11).unwrap() > 1, "the mailbox answers");
}
