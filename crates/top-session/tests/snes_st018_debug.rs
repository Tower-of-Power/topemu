// SPDX-License-Identifier: MPL-2.0
//! ST018 register, memory, disassembly, and execution controls through the SNES debugger.

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{
        Board, BootMode, IplRequest, ST018_CART_ROM_BYTES, ST018_DATA_ROM_BYTES,
        ST018_PROGRAM_ROM_BYTES, SnesExt, St018FirmwareInput, St018FirmwareSpec, St018RomDigests,
        board::PowerOnPolicy,
    },
};
use top_host_api::{
    Probe, Rule, RuleSelector, StepUnit, StopDetail,
    snes::{ST018, ST018_DATA_ROM, ST018_LOGICAL, ST018_PROG_ROM, ST018_RAM},
};
use top_session::SnesDebugSession;

#[test]
fn st018_register_view_arm_listing_breakpoint_and_single_step() {
    const MOV: u32 = 0xe3a0_0011;
    const ADD: u32 = 0xe280_0022;
    const LOOP: u32 = 0xeaff_fffe;

    let mut cart = vec![0; ST018_CART_ROM_BYTES];
    cart[0] = 0xdb;
    cart[0x7ffc..0x7ffe].copy_from_slice(&0x8000_u16.to_le_bytes());
    let mut program = vec![0; ST018_PROGRAM_ROM_BYTES];
    for (bytes, word) in program.chunks_exact_mut(4).zip([MOV, ADD, LOOP]) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    let mut data = vec![0; ST018_DATA_ROM_BYTES];
    data[0] = 0x5a;
    let spec = St018FirmwareSpec {
        program: St018RomDigests::compute(&program),
        data: St018RomDigests::compute(&data),
    };
    let system = System::snes_boot_with_st018_spec(
        Board::default(),
        cart.into_boxed_slice(),
        &spec,
        St018FirmwareInput::Split {
            program: &[&program],
            data: &[&data],
        },
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap();
    let mut session = SnesDebugSession::new(system);

    assert!(
        session
            .cpus()
            .iter()
            .any(|cpu| cpu.source == ST018 && cpu.address_digits == 8)
    );
    assert!(session.sources().iter().any(|&(source, _)| source == ST018));
    for space in [ST018_LOGICAL, ST018_PROG_ROM, ST018_DATA_ROM, ST018_RAM] {
        assert!(session.address_spaces().iter().any(|&(id, _)| id == space));
    }
    let listing = session.listing(ST018, 0, 3).unwrap();
    assert_eq!(listing[0].text, "mov r0, #0x11");
    assert_eq!(listing[1].text, "add r0, r0, #0x22");
    assert_eq!(listing[2].text, "b 0x00000008");
    let mut data_byte = [0];
    session.peek(ST018_DATA_ROM, 0, &mut data_byte).unwrap();
    assert_eq!(data_byte, [0x5a]);
    session
        .peek(ST018_LOGICAL, 0xa000_8000, &mut data_byte)
        .unwrap();
    assert_eq!(data_byte, [0x5a]);

    let bp = session
        .set_rule(Rule {
            source: ST018,
            selector: RuleSelector::Instruction { pc: 4 },
        })
        .unwrap();
    let limit = Time::snes_master(300);
    let stopped = session.run_until(limit).unwrap().unwrap();
    assert!(stopped.stops.iter().any(|hit| {
        hit.source == ST018 && hit.rule_id == bp && hit.detail == StopDetail::Instruction { pc: 4 }
    }));
    assert_eq!(session.location(ST018).unwrap().bytes, ADD.to_le_bytes());
    let regs = session.registers(ST018).unwrap();
    let value = |name| regs.iter().find(|r| r.name == name).map(|r| r.value);
    assert_eq!(value("PC"), Some(4));
    assert_eq!(value("R0"), Some(0x11));
    assert_eq!(value("CPSR"), Some(0xd3));

    // The pending breakpoint is suppressed once, even though its rule stays installed.
    let step = session
        .step(StepUnit::Instruction { master: ST018 })
        .unwrap();
    let stopped = session.run_until(limit).unwrap().unwrap();
    assert!(
        stopped
            .stops
            .iter()
            .any(|hit| hit.source == ST018 && hit.rule_id == step)
    );
    assert_eq!(session.location(ST018).unwrap().pc, 8);
    assert!(
        session
            .registers(ST018)
            .unwrap()
            .iter()
            .any(|r| r.name == "R0" && r.value == 0x33)
    );
}
