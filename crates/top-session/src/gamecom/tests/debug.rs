// SPDX-License-Identifier: MPL-2.0
//! Passive debugger probe and family-extension tests using synthetic programs.

use top_core::gamecom::{
    EXTERNAL_ROM_LEN, INTERNAL_RAM_LEN, INTERNAL_ROM_LEN, VIDEO_RAM_LEN,
    mcu::{
        clock::RESET_WARM_UP_PERIODS,
        uart::{FRAMING, OVERRUN, RECEIVE_FULL, TRANSMIT_EMPTY},
    },
};
use top_host_api::{
    AddressSpace, DebugError, GAMECOM_BUS, GAMECOM_CPU, GAMECOM_EXT_RAM, GAMECOM_INTERNAL_ROM,
    GAMECOM_RAM, GAMECOM_SLOT1_ROM, GAMECOM_SLOT2_ROM, GAMECOM_SYSTEM_ROM, GAMECOM_VRAM,
    GamecomMmuTarget, GamecomModel, GamecomStandby, GamecomSystemClock, GamecomView, Probe, Rule,
    RuleSelector, SourceId, StepUnit,
};

use super::*;

fn check_regfile(probe: &dyn Probe, view: &GamecomView) {
    let mut regfile = [0u8; 0x80];
    probe.peek(GAMECOM_BUS, 0, &mut regfile).unwrap();
    assert_eq!(regfile[..16], view.cpu.registers);
    assert_eq!(regfile[0x10..0x12], view.interrupts.ie);
    assert_eq!(regfile[0x12..0x14], view.interrupts.ir);
    assert_eq!(regfile[0x14..0x18], view.ports.data);
    assert_eq!(regfile[0x19], view.cpu.sys);
    assert_eq!(regfile[0x1a], view.clock.register);
    assert_eq!(regfile[0x1c], view.cpu.sph);
    assert_eq!(regfile[0x1d], view.cpu.spl);
    assert_eq!(regfile[0x1e], view.cpu.ps0);
    assert_eq!(regfile[0x1f], view.cpu.ps1);
    assert_eq!(regfile[0x20..0x24], view.ports.control);
    assert_eq!(regfile[0x24..0x29], view.mmu.registers);
    assert_eq!(regfile[0x2b], view.uart.transmit_latch);
    assert_eq!(regfile[0x2c], view.uart.received);
    assert_eq!(regfile[0x2d], view.uart.status);
    assert_eq!(regfile[0x2e], view.uart.control);
    assert_eq!(regfile[0x30], view.lcd.control);
    assert_eq!(regfile[0x31], view.lcd.horizontal);
    assert_eq!(regfile[0x32], view.lcd.vertical);
    assert_eq!(regfile[0x34], view.dma.control);
    assert_eq!(regfile[0x40], view.sound.control);
    assert_eq!(regfile[0x4e], view.sound.dac);
    assert_eq!(regfile[0x50], view.timers.timer0.control);
    assert_eq!(regfile[0x51], view.timers.timer0.count);
    assert_eq!(regfile[0x52], view.timers.timer1.control);
    assert_eq!(regfile[0x53], view.timers.timer1.count);
    assert_eq!(regfile[0x54], view.timers.clock_timer.register);
    assert_eq!(regfile[0x5e], view.timers.watchdog.count);
    assert_eq!(regfile[0x5f], view.timers.watchdog.control);
}

fn inspect(session: &mut GamecomSession) -> GamecomView {
    let before_hash = session.state_hash().unwrap();
    let before_file = file(session);
    let before_same = session.save_bytes(StateContext::SameInstance).unwrap();
    let cut = session.cut();
    let probe = session.probe().unwrap();
    let view = probe.gamecom_ext().unwrap().gamecom_view();
    assert_eq!(probe.gamecom_ext_mut().unwrap().gamecom_view(), view);
    assert_eq!(view.at, cut);
    assert_eq!(probe.beam(), Some(view.lcd.beam));
    assert_eq!(probe.pause(), Ok(cut));
    check_regfile(probe, &view);

    let registers = probe.registers(GAMECOM_CPU).unwrap();
    assert_eq!(registers.len(), 23);
    assert_eq!(registers[0].value, u64::from(view.cpu.pc));
    assert_eq!(registers[1].value, u64::from(view.cpu.sp));
    assert_eq!(registers[4].value, u64::from(view.cpu.ps0));
    assert_eq!(registers[5].value, u64::from(view.cpu.ps1));
    assert_eq!(registers[6].value, u64::from(view.cpu.sys));
    for (index, &value) in view.cpu.registers.iter().enumerate() {
        assert_eq!(registers[7 + index].value, u64::from(value));
    }

    let loc = probe.location(GAMECOM_CPU).unwrap();
    assert_eq!(loc.pc, u32::from(view.cpu.pc));
    assert!(loc.complete && !loc.bytes.is_empty());
    assert!(!probe.listing(GAMECOM_CPU, loc.pc, 8).unwrap().is_empty());

    let mut scratch = [0u8; 16];
    for &(space, _) in probe.address_spaces() {
        if probe.memory_len(space).is_some() {
            probe.peek(space, 0, &mut scratch).unwrap();
        }
    }

    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), before_hash);
    assert_eq!(file(session), before_file);
    assert_eq!(
        session.save_bytes(StateContext::SameInstance).unwrap(),
        before_same
    );
    view
}

fn marked_cartridge(len: usize, entry: u16, id: u16, title: [u8; 9], fill: u8) -> Cartridge {
    let mut rom = vec![fill; len];
    let offset = if len == 0x1c_0000 { 0 } else { 0x4_0000 % len };
    rom[offset] = 0x08;
    rom[offset + 1] = 0x20;
    rom[offset + 2..offset + 4].copy_from_slice(&entry.to_be_bytes());
    rom[offset + 4] = 0x03;
    rom[offset + 5..offset + 14].copy_from_slice(b"TigerDMGC");
    rom[offset + 14] = 1;
    rom[offset + 15] = 8;
    rom[offset + 16] = 16;
    rom[offset + 17..offset + 26].copy_from_slice(&title);
    rom[offset + 26..offset + 28].copy_from_slice(&id.to_be_bytes());
    Cartridge::new(rom.into()).unwrap()
}

fn program_with_iret(bytes: &[u8]) -> Media {
    let mut media = program(bytes);
    // Point all 16 interrupt vectors to an IRET stub at 10F0h.
    for entry in 0..16 {
        media.internal_rom[2 * entry] = 0x10;
        media.internal_rom[2 * entry + 1] = 0xf0;
    }
    media.internal_rom[0xf0] = 0xf9;
    media
}

fn advance_to(session: &mut GamecomSession, tick: u64) {
    let cut = Time::gamecom(tick);
    assert_eq!(
        session
            .system
            .run_until(&mut top_core::Play, cut, &mut session.recovery),
        top_core::RunOutcome::Reached(cut)
    );
}

fn assert_refused_mutations(probe: &mut dyn Probe, at: Time) {
    let mut bytes = [0xa5; 2];
    for &(space, _) in probe.address_spaces() {
        let addresses = match probe.memory_len(space) {
            Some(len) => [len - 1, u64::MAX],
            None => [0, u64::MAX],
        };
        for at in addresses {
            bytes = [0xa5; 2];
            assert_eq!(
                probe.peek(space, at, &mut bytes),
                Err(DebugError::InvalidTarget)
            );
            assert_eq!(bytes, [0xa5; 2]);
        }
    }
    assert_eq!(
        probe.peek(AddressSpace(99), 0, &mut bytes),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(bytes, [0xa5; 2]);
    assert_eq!(
        probe.registers(SourceId(99)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.location(SourceId(99)), Err(DebugError::InvalidTarget));
    assert_eq!(
        probe.listing(SourceId(99), 0x1020, 1),
        Err(DebugError::InvalidTarget)
    );
    assert!(probe.disassemble(SourceId(99), 0x1020, &[0xf1]).is_none());
    assert_eq!(
        probe.write(GAMECOM_BUS, 0x0080, 1, 0xff, at),
        Err(DebugError::Unsupported)
    );
    assert_eq!(probe.step(StepUnit::Field), Err(DebugError::Unsupported));
    let rule = Rule {
        source: GAMECOM_CPU,
        selector: RuleSelector::Instruction { pc: 0x1020 },
    };
    assert_eq!(probe.set_rule(rule), Err(DebugError::Unsupported));
    assert_eq!(probe.clear_rule(1), Err(DebugError::UnknownRule));
    assert_eq!(
        probe.last_writer(GAMECOM_RAM, 0),
        Err(DebugError::Unsupported)
    );
}

#[test]
fn gamecom_probe_maps_both_models_and_refuses_mutations_atomically() {
    for (model, expected_model, expected_slots, expected_spaces) in [
        (Model::Original, GamecomModel::Original, 2, 8),
        (Model::PocketPro, GamecomModel::PocketPro, 1, 7),
    ] {
        let mut media = program(&[0xf1, 0xd8, 0xfd]);
        media.cartridges[0] = Some(marked_cartridge(
            0x8000,
            0x4020,
            0x1234,
            *b"SYNTHONE ",
            0x33,
        ));
        let mut live =
            GamecomSession::boot_media(model, media, GamecomPalette::Grey, NonZeroU64::MIN)
                .unwrap();
        assert!(live.caps().probe);
        let view = inspect(&mut live);
        assert_eq!(view.cartridges.model, expected_model);
        assert_eq!(view.cartridges.slot_count, expected_slots);
        assert_eq!(view.cartridges.selected_slot, None);
        assert!(!view.cartridges.active_cartridge);
        assert_eq!(view.cartridges.slots[0].unwrap().rom_len, 0x8000);
        assert!(view.cartridges.slots[1].is_none());
        assert_eq!(view.cpu.pc, 0x1020);
        assert_eq!(view.cpu.sp, 0);
        assert_eq!(view.cpu.standby, GamecomStandby::Running);
        assert_eq!(
            view.clock.system_clock,
            GamecomSystemClock::Main { divider: 32 }
        );
        assert_eq!(view.clock.warm_up_periods, RESET_WARM_UP_PERIODS);
        assert_eq!(view.uart.status, TRANSMIT_EMPTY);
        assert_eq!(view.uart.transmit_latch, 0xff);
        assert!(view.uart.tx_pin && view.uart.rx_pin && !view.uart.busy);
        assert!(!view.mmu.external_boot && !view.mmu.boot_prefetch);
        assert_eq!(view.mmu.windows[0].target, GamecomMmuTarget::InternalRom);
        assert_eq!(
            view.mmu.windows[1].target,
            GamecomMmuTarget::SystemRom { offset: 0 }
        );

        let before = live.state_hash().unwrap();
        let probe = live.probe().unwrap();
        assert_eq!(probe.sources(), &[(GAMECOM_CPU, "SM8521")]);
        assert_eq!(probe.cpus()[0].ram_start, 0x0080);
        assert_eq!(probe.address_spaces().len(), expected_spaces);
        assert_eq!(probe.register_flags(GAMECOM_CPU, "PS1").len(), 8);
        assert_eq!(probe.register_flags(GAMECOM_CPU, "SYS").len(), 1);
        assert!(probe.register_flags(GAMECOM_CPU, "PC").is_empty());
        assert!(probe.register_flags(SourceId(9), "PS1").is_empty());
        assert_eq!(probe.memory_len(GAMECOM_BUS), Some(0x1_0000));
        assert_eq!(probe.memory_len(GAMECOM_RAM), Some(INTERNAL_RAM_LEN as u64));
        assert_eq!(probe.memory_len(GAMECOM_VRAM), Some(VIDEO_RAM_LEN as u64));
        assert_eq!(
            probe.memory_len(GAMECOM_EXT_RAM),
            Some(EXTENDED_RAM_LEN as u64)
        );
        assert_eq!(
            probe.memory_len(GAMECOM_INTERNAL_ROM),
            Some(INTERNAL_ROM_LEN as u64)
        );
        assert_eq!(
            probe.memory_len(GAMECOM_SYSTEM_ROM),
            Some(EXTERNAL_ROM_LEN as u64)
        );
        assert_eq!(probe.memory_len(GAMECOM_SLOT1_ROM), Some(0x8000));
        assert_eq!(probe.memory_len(GAMECOM_SLOT2_ROM), None);
        assert!(probe.editable_spaces().is_empty());
        let searchable = probe.searchable_spaces();
        assert!(searchable.contains(&GAMECOM_SLOT1_ROM));
        assert!(!searchable.contains(&GAMECOM_SLOT2_ROM));
        assert!(!probe.steps_fields() && !probe.armed());
        assert_refused_mutations(probe, view.at);
        assert_eq!(live.state_hash().unwrap(), before);
    }
}

#[test]
fn gamecom_probe_exposes_register_window_16bit_sp_mmu_and_hidden_vram() {
    let code = [
        &[0x2e, 0x12][..],         // MOV PS0, #12h (RP = 2 -> base 0010h, IM = 2)
        &[0xc0, 0x11],             // MOV R0, #11h
        &[0xc1, 0xa5],             // MOV R1, #A5h
        &[0xc2, 0x33],             // MOV R2, #33h
        &set(0x19, 0x40),          // SYS = 40h (16-bit SP)
        &set(0x1c, 0x03),          // SPH = 03h
        &set(0x1d, 0xf0),          // SPL = F0h
        &[0x39, 0x88, 0xa0, 0x00], // MOV A000h, R1 (write A5h to VRAM)
        &set(0x23, 0x80),          // P37..P36 outputs
        &set(0x17, 0x40),          // P3 = 40h (select physical slot index 0 / slot 1)
        &set(0x25, 0x00),          // MMU1 = 00h (system ROM offset 0)
        &set(0x26, 0x20),          // MMU2 = 20h (cartridge 40000h)
        &[0xf1, 0xd8, 0xfd],       // HALT loop
    ]
    .concat();
    let mut media = program(&code);
    media.cartridges[0] = Some(marked_cartridge(
        0x8000,
        0x4080,
        0x55aa,
        *b"TESTGAME1",
        0x77,
    ));
    let mut live = session(media);
    run(&mut live, 3);
    let view = inspect(&mut live);

    assert_eq!(view.cpu.ps0, 0x12);
    assert_eq!(view.cpu.register_window_base, 0x0010);
    assert_eq!(view.cpu.registers[..3], [0x11, 0xa5, 0x33]);
    assert_eq!(view.cpu.sys, 0x40);
    assert_eq!(view.cpu.sp, 0x03f0);
    assert_eq!(view.interrupts.level_mask, 2);
    assert_eq!(view.interrupts.recognised_levels, 12);
    assert_eq!(view.cpu.standby, GamecomStandby::Halted);
    assert_eq!(view.cartridges.select_bits, 1);
    assert_eq!(view.cartridges.selected_slot, Some(0));
    assert!(view.cartridges.active_cartridge);
    let header = view.cartridges.slots[0].unwrap().header.unwrap();
    assert_eq!(
        (header.entry, header.id, header.title),
        (0x4080, 0x55aa, *b"TESTGAME1")
    );
    assert_eq!(
        view.mmu.windows[1].target,
        GamecomMmuTarget::SystemRom { offset: 0 }
    );
    assert_eq!(
        view.mmu.windows[2].target,
        GamecomMmuTarget::Cartridge {
            slot: 0,
            offset: 0x4_0000,
        }
    );

    let probe = live.probe().unwrap();
    let mut byte = [0u8; 1];
    probe.peek(GAMECOM_BUS, 0xa000, &mut byte).unwrap();
    assert_eq!(byte, [0x00]);
    probe.peek(GAMECOM_VRAM, 0, &mut byte).unwrap();
    assert_eq!(byte, [0xa5]);
    let mut hidden = [0u8; 3];
    probe.peek(GAMECOM_RAM, 0x10, &mut hidden).unwrap();
    assert_eq!(hidden, [0x11, 0xa5, 0x33]);
    let mut mark = [0u8; 9];
    probe.peek(GAMECOM_BUS, 0x4005, &mut mark).unwrap();
    assert_eq!(&mark, b"TigerDMGC");
    let mut raw_mark = [0u8; 9];
    probe.peek(GAMECOM_SLOT1_ROM, 5, &mut raw_mark).unwrap();
    assert_eq!(&raw_mark, b"TigerDMGC");
}

#[test]
fn gamecom_probe_distinguishes_second_slot_dac_dma_and_stop_standby() {
    // Select slot index 1 (P3[7:6] = 10b), map MMU2 to 40000h, configure DMA registers
    // without starting a copy, switch sound to direct SGDA mode, and enter STOP.
    let code = [
        set(0x23, 0x80).as_slice(), // P37..P36 outputs
        &set(0x17, 0x80),           // P3 = 80h (P3[7:6] = 10b -> slot index 1)
        &set(0x26, 0x20),           // MMU2 = 20h (external 40000h)
        &set(0x35, 0x10),           // DMX1
        &set(0x36, 0x20),           // DMY1
        &set(0x37, 0x07),           // DMDX
        &set(0x38, 0x03),           // DMDY
        &set(0x39, 0x04),           // DMX2
        &set(0x3a, 0x05),           // DMY2
        &set(0x3b, 0xe4),           // DMPL
        &set(0x3c, 0x12),           // DMBR
        &set(0x3d, 0x02),           // DMVP
        &set(0x34, 0x1b),           // DMC mode 1 (ROM->VRAM), rows up, pixels left, overwrite
        &set(0x4e, 0x55),           // SGDA = 55h
        &set(0x40, 0x88),           // SGC master + direct D/A mode
        &[0xf0],                    // STOP (CKC bit 7 clear -> stopped standby)
    ]
    .concat();

    for model in [Model::Original, Model::PocketPro] {
        let mut media = program(&code);
        if model == Model::Original {
            media.cartridges[1] = Some(marked_cartridge(
                0x8000,
                0x4090,
                0x7788,
                *b"SLOT2CART",
                0x44,
            ));
        }
        let mut live =
            GamecomSession::boot_media(model, media, GamecomPalette::Grey, NonZeroU64::MIN)
                .unwrap();
        run(&mut live, 3);
        let view = inspect(&mut live);
        assert_eq!(view.cpu.standby, GamecomStandby::Stopped);
        assert_eq!(view.cartridges.select_bits, 2);
        assert_eq!((view.dma.control, view.dma.mode), (0x1b, 1));
        assert_eq!(view.dma.source, [0x10, 0x20]);
        assert_eq!(view.dma.size, [0x07, 0x03]);
        assert_eq!(view.dma.destination, [0x04, 0x05]);
        assert_eq!(
            (view.dma.palette, view.dma.bank, view.dma.pages),
            (0xe4, 0x12, 0x02)
        );
        assert_eq!(
            (view.sound.control, view.sound.latched_control),
            (0x88, 0x88)
        );
        assert_eq!(
            (view.sound.dac, view.sound.latched_dac, view.sound.output),
            (0x55, 0x55, 2 * 0x55)
        );

        let probe = live.probe().unwrap();
        let mut mark = [0u8; 9];
        probe.peek(GAMECOM_BUS, 0x4005, &mut mark).unwrap();
        if model == Model::Original {
            assert_eq!(view.cartridges.selected_slot, Some(1));
            assert!(view.cartridges.active_cartridge);
            assert_eq!(
                view.mmu.windows[2].target,
                GamecomMmuTarget::Cartridge {
                    slot: 1,
                    offset: 0x4_0000,
                }
            );
            assert_eq!(&mark, b"TigerDMGC");
            let mut raw = [0u8; 9];
            probe.peek(GAMECOM_SLOT2_ROM, 5, &mut raw).unwrap();
            assert_eq!(&raw, b"TigerDMGC");
        } else {
            assert_eq!(view.cartridges.selected_slot, None);
            assert!(!view.cartridges.active_cartridge);
            assert_eq!(
                view.mmu.windows[2].target,
                GamecomMmuTarget::OpenExternal { offset: 0x4_0000 }
            );
            assert_eq!(mark, [0xff; 9]);
        }
    }
}

#[test]
fn gamecom_probe_preserves_uart_status_flags_and_boot_prefetch() {
    let uart_code = [
        set(0x51, 0x01).as_slice(), // TM0D limit = 1
        &set(0x50, 0x80),           // TM0C run, prescale 2
        &set(0x2e, 0x18),           // URTC tx + rx enabled, even parity, 1 stop
        &set(0x2b, 0x5a),           // URTT send 5Ah
        &[0xf1, 0xd8, 0xfd],        // HALT loop
    ]
    .concat();
    let mut uart_live = session(program(&uart_code));
    run(&mut uart_live, 2);
    uart_live.system.gamecom_set_serial_rx(Some(false)).unwrap();
    run(&mut uart_live, 1);
    let first = inspect(&mut uart_live);
    let second = inspect(&mut uart_live);
    assert_eq!(first, second);
    assert_eq!(first.uart.transmit_latch, 0x5a);
    assert!(!first.uart.rx_pin);
    assert_eq!(
        first.uart.status & (RECEIVE_FULL | FRAMING | OVERRUN),
        RECEIVE_FULL | FRAMING | OVERRUN
    );
    assert_eq!(first.interrupts.ir[0] & 0x48, 0x48);

    // MMU0 one-byte internal-ROM boot_prefetch stays armed across passive inspection.
    let mut media = program(&[0x58, 0x01, 0x24, 0xfc]);
    media.system_rom[0x3023] = 0xff;
    media.system_rom[0x3024] = 0xff;
    let mut mmu_live = session(media);
    advance_to(&mut mmu_live, WARM_UP);
    advance_to(&mut mmu_live, WARM_UP + 1);
    let before_hash = mmu_live.state_hash().unwrap();
    let armed = inspect(&mut mmu_live);
    assert_eq!(armed.cpu.pc, 0x1023);
    assert!(armed.machine_tick > armed.at.edge);
    assert!(armed.mmu.external_boot && armed.mmu.boot_prefetch);
    assert_eq!(
        armed.mmu.windows[0].target,
        GamecomMmuTarget::SystemRom { offset: 0x3000 }
    );
    {
        let probe = mmu_live.probe().unwrap();
        let mut bus_byte = [0u8; 1];
        let mut rom_byte = [0u8; 1];
        probe.peek(GAMECOM_BUS, 0x1023, &mut bus_byte).unwrap();
        probe
            .peek(GAMECOM_INTERNAL_ROM, 0x0023, &mut rom_byte)
            .unwrap();
        assert_eq!((bus_byte, rom_byte), ([0xff], [0xfc]));
        let loc = probe.location(GAMECOM_CPU).unwrap();
        assert_eq!((loc.pc, loc.bytes.as_slice()), (0x1023, &[0xfc][..]));
        let rows = probe.listing(GAMECOM_CPU, 0x1023, 2).unwrap();
        assert_eq!(
            (rows[0].text.as_str(), rows[1].text.as_str()),
            ("SETC", "NOP")
        );
    }
    assert_eq!(mmu_live.state_hash().unwrap(), before_hash);
    assert!(inspect(&mut mmu_live).mmu.boot_prefetch);

    let next_tick = mmu_live.system.machine().now().edge + 1;
    advance_to(&mut mmu_live, next_tick);
    let after = inspect(&mut mmu_live);
    assert!(!after.mmu.boot_prefetch);
    assert_eq!(after.cpu.ps1 & 0x80, 0x80);
}

#[test]
fn gamecom_probe_disassembles_sm85_instructions_and_handles_edge_cases() {
    let code = [
        0x58, 0x81, 0x30, // MOV 30h, #81h
        0x38, 0x88, 0x60, 0x1b, // MOV R1, 601Bh
        0x78, 0x12, 0x34, // MOVW RR0, #1234h
        0xf1, // HALT
        0xd8, 0xfd, // BR T, 102Ah
        0x2d, // Open / unestablished -> DB 2Dh
        0x59, // Illegal -> DB 59h
    ];
    let mut live = session(program(&code));
    let probe = live.probe().unwrap();
    let rows = probe.listing(GAMECOM_CPU, 0x1020, 7).unwrap();
    assert_eq!(rows.len(), 7);
    let expected_rows: [(&str, &[u8]); 7] = [
        ("MOV 30h, #81h", &[0x58, 0x81, 0x30]),
        ("MOV R1, 601Bh", &[0x38, 0x88, 0x60, 0x1b]),
        ("MOVW RR0, #1234h", &[0x78, 0x12, 0x34]),
        ("HALT", &[0xf1]),
        ("BR T, 102Ah", &[0xd8, 0xfd]),
        ("DB 2Dh", &[0x2d]),
        ("DB 59h", &[0x59]),
    ];
    for (row, (text, bytes)) in rows.iter().zip(expected_rows) {
        assert_eq!(row.text, text);
        assert_eq!(row.bytes, bytes);
    }

    for (pc, bytes, expected) in [
        (0x1020, &[0xf1][..], "HALT"),
        (0x1020, &[0x58, 0x81, 0x30], "MOV 30h, #81h"),
        (0x1020, &[0x38, 0x88, 0x60, 0x1b], "MOV R1, 601Bh"),
        (0x1020, &[0x78, 0x12, 0x34], "MOVW RR0, #1234h"),
    ] {
        assert_eq!(
            probe.disassemble(GAMECOM_CPU, pc, bytes).as_deref(),
            Some(expected)
        );
        assert!(
            probe
                .disassemble(GAMECOM_CPU, pc, &bytes[..bytes.len() - 1])
                .is_none()
        );
    }
    for (pc, bytes) in [
        (0x1020, &[][..]),
        (0x1020, &[0x2d, 0]),
        (0x1020, &[0x59]),
        (0x1020, &[0x10, 0xc0]),
        (0x1_0000, &[0xf1]),
    ] {
        assert!(probe.disassemble(GAMECOM_CPU, pc, bytes).is_none());
    }

    let end = probe.listing(GAMECOM_CPU, 0xffff, 3).unwrap();
    assert_eq!(end.len(), 1);
    assert_eq!(end[0].pc, 0xffff);
    assert_eq!(
        probe.listing(GAMECOM_CPU, 0x1_0000, 1),
        Err(DebugError::InvalidTarget)
    );
}

fn parity_media(model: Model) -> Media {
    let code = [
        &[0x2e, 0x20][..], // MOV PS0, #20h (RP = 4 -> base 0020h)
        &set(0x19, 0x40),  // SYS 16-bit SP
        &set(0x1c, 0x03),  // SPH = 03h
        &set(0x1d, 0xfe),  // SPL = FEh
        &set(0x10, 0x41),  // IE0 = Timer0 + LCD
        &set(0x22, 0x80),  // P27..P26 outputs (key select line)
        &set(0x16, 0x7f),  // P27 low -> select main key group
        &set(0x23, 0x80),  // P37..P36 outputs
        &set(0x17, 0x40),  // P3 = 40h -> physical slot index 0 (slot 1)
        &set(0x26, 0x20),  // MMU2 = 20h (cartridge)
        &set(0x31, 0x07),  // LCH
        &set(0x32, 0x27),  // LCV (200 lines, 7 blank lines)
        &set(0x30, 0x81),  // LCC display on, normally black
        &set(0x37, 0x07),  // DMDX = 7
        &set(0x38, 0x07),  // DMDY = 7
        &set(0x3b, 0x03),  // DMPL map color 0 -> 3
        &set(0x34, 0x81),  // DMC start VRAM->VRAM overwrite
        &set(0x51, 0x10),  // TM0D limit = 16
        &set(0x50, 0x81),  // TM0C run
        &set(0x53, 0x20),  // TM1D limit = 32
        &set(0x52, 0x82),  // TM1C run
        &set(0x54, 0x80),  // CLKT run (seconds)
        &set(0x5f, 0xc7),  // WDTC run, interrupt mode, slow sub clock
        &set(0x2e, 0x18),  // URTC tx + rx enabled
        &set(0x2b, 0xa5),  // URTT transmit A5h
        &set(0x60, 0x10),  // Wave 0 samples
        &set(0x61, 0x52),
        &set(0x47, 0xc8),          // SG0TL = 200
        &set(0x42, 0x1f),          // SG0L = 31
        &set(0x40, 0x81),          // SGC master + wave 0
        &[0xfd, 0xf1, 0xd8, 0xfd], // EI; HALT; BR T back to HALT
    ]
    .concat();
    let mut media = program_with_iret(&code);
    media.cartridges[0] = Some(marked_cartridge(
        0x8000,
        0x4040,
        0x0042,
        *b"PARITY01 ",
        0x19,
    ));
    if model == Model::Original {
        media.cartridges[1] = Some(marked_cartridge(
            0x8000,
            0x4060,
            0x0043,
            *b"PARITY02 ",
            0x2a,
        ));
    }
    media
}

fn assert_parity(
    live: &mut GamecomSession,
    control: &mut GamecomSession,
    watched: &Pcm,
    plain: &Pcm,
) {
    assert_eq!(live.state_hash().unwrap(), control.state_hash().unwrap());
    assert_eq!(file(live), file(control));
    assert_eq!(
        live.retained_picture().pixels,
        control.retained_picture().pixels
    );
    assert_eq!(watched.first, plain.first);
    assert_eq!(watched.frames, plain.frames);
}

#[test]
fn gamecom_inspected_and_unobserved_runs_produce_identical_state_picture_and_audio() {
    for model in [Model::Original, Model::PocketPro] {
        let mut live = GamecomSession::boot_media(
            model,
            parity_media(model),
            GamecomPalette::Grey,
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut control = GamecomSession::boot_media(
            model,
            parity_media(model),
            GamecomPalette::Grey,
            NonZeroU64::MIN,
        )
        .unwrap();
        for machine in [&mut live, &mut control] {
            push(
                machine,
                HostEventKind::Pad {
                    port: 0,
                    buttons: 1 << 6 | 1 << 8,
                },
            )
            .unwrap();
            push(machine, stylus(48, 32, true)).unwrap();
        }

        inspect(&mut live);
        for index in 0..8 {
            if index == 4 {
                for machine in [&mut live, &mut control] {
                    push(
                        machine,
                        HostEventKind::Option {
                            key: GAMECOM_PALETTE_KEY.into(),
                            value: "lcd".into(),
                        },
                    )
                    .unwrap();
                }
            }
            let mut watched_pcm = Pcm::default();
            let mut plain_pcm = Pcm::default();
            assert_eq!(frame(&mut live, &mut watched_pcm), RunOutcome::FrameDone);
            assert_eq!(frame(&mut control, &mut plain_pcm), RunOutcome::FrameDone);

            let view = inspect(&mut live);
            assert_eq!(view.at.edge, (index + 1) * GAMECOM_FIELD_TICKS);
            assert_eq!(view.input.keys, Key::Left.mask() | Key::A.mask());
            assert!(view.input.stylus_down);
            assert_eq!(view.input.touch_zone, Some((3, 2)));
            if index >= 2 {
                assert!(view.lcd.display_on);
                assert!(view.timers.timer0.running && view.timers.timer1.running);
                assert!(view.timers.clock_timer.running);
                assert!(view.timers.watchdog.running && view.timers.watchdog.interrupt_mode);
                assert!(view.sound.waves[0].running);
                assert_eq!(view.uart.transmit_latch, 0xa5);
                assert_eq!(view.cartridges.selected_slot, Some(0));
                assert!(view.cartridges.active_cartridge);
                assert_eq!(
                    view.lcd.rgb[0],
                    if index >= 4 { 0x00c6_d0b0 } else { 0x00ff_ffff }
                );
            }
            assert_parity(&mut live, &mut control, &watched_pcm, &plain_pcm);
        }

        // Reload both sessions from the same saved file so the host high-pass
        // filter re-seeds identically, then verify inspection still perturbs nothing.
        let saved = file(&live);
        live.load_bytes(StateContext::File, &saved).unwrap();
        control.load_bytes(StateContext::File, &saved).unwrap();
        inspect(&mut live);
        let watched_after = run(&mut live, 2);
        let plain_after = run(&mut control, 2);
        assert_parity(&mut live, &mut control, &watched_after, &plain_after);
    }
}
