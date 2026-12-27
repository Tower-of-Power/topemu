// SPDX-License-Identifier: MPL-2.0
//! Synthetic SH-4 programs drive the chip through its normal bus. Inspection
//! goes through the same trait objects a host receives from the session.

use top_host_api::{
    AddressSpace, DC_AICA_SLOTS, DC_ARM, DC_ARM_BUS, DC_SH4, DC_SH4_BUS, DC_WAVE_RAM,
    DcSampleFormat, DebugError, SourceId, StepUnit,
};

use super::*;

const AICA: u32 = 0xA070_0000;
const WAVE: u32 = 0xA080_0000;
const LAST: u32 = AICA + 63 * 0x80;
const STOP: u32 = 0xEAFF_FFFE; // b .

fn sound_session(writes: &[(u32, u32)]) -> DcSession {
    let mut stores: Vec<_> = OFFSETS
        .map(|offset| REGS + offset)
        .into_iter()
        .zip(VGA)
        .collect();
    stores.extend_from_slice(writes);
    let profile = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    let mut session =
        DcSession::boot(setup(profile, program(&stores)), NonZeroU64::MIN, &Serial).unwrap();
    after(&mut session, 3);
    session
}

fn peek(probe: &dyn Probe, space: AddressSpace, address: u64) -> [u8; 4] {
    let mut bytes = [0; 4];
    probe.peek(space, address, &mut bytes).unwrap();
    bytes
}

#[test]
fn reset_exposes_passive_sound_inspection_without_execution_controls() {
    let mut session = vga();
    let cut = session.cut();
    let hash = session.state_hash().unwrap();
    assert!(session.caps().probe);
    let probe = session.probe().unwrap();
    assert_eq!(probe.pause(), Ok(cut));
    assert_eq!(probe.cpus().len(), 2);
    let main = probe.cpus()[0];
    assert_eq!((main.source, main.space), (DC_SH4, DC_SH4_BUS));
    let cpu = probe.cpus()[1];
    assert_eq!((cpu.source, cpu.space), (DC_ARM, DC_ARM_BUS));
    assert_eq!(probe.sources(), &[(DC_SH4, main.name), (DC_ARM, cpu.name)]);
    assert_eq!(cpu.address_mask(), u64::from(u32::MAX));
    assert_eq!(probe.memory_len(DC_ARM_BUS), Some(1 << 32));
    assert_eq!(probe.memory_len(DC_WAVE_RAM), Some(0x20_0000));
    assert!(probe.editable_spaces().is_empty());
    assert!(!probe.steps_fields());
    assert!(!probe.armed());
    let arm = probe.dc_ext().unwrap().dc_arm();
    assert!(arm.reset);
    assert_eq!(arm.cpsr, 0xD3);
    assert_eq!((arm.pc, arm.opcode), (None, None));
    assert_eq!(probe.registers(DC_ARM).unwrap()[15].value, 0);
    assert_eq!(probe.dc_ext_mut().unwrap().dc_arm(), arm);
    assert_eq!(probe.location(DC_ARM), Err(DebugError::Unavailable));
    let other = SourceId(0);
    assert_eq!(probe.registers(other), Err(DebugError::InvalidTarget));
    assert_eq!(probe.location(other), Err(DebugError::InvalidTarget));
    assert_eq!(probe.listing(other, 0, 1), Err(DebugError::InvalidTarget));
    assert!(probe.disassemble(other, 0, &[0; 4]).is_none());
    assert!(probe.disassemble(DC_ARM, 0, &[0; 3]).is_none());
    assert_eq!(
        probe.step(StepUnit::Instruction { master: DC_ARM }),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        probe.write(DC_WAVE_RAM, 0, 1, 0xFF, cut),
        Err(DebugError::Unsupported)
    );
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn released_arm_shows_the_reset_vector_before_the_first_refill() {
    let rom = program(&[(WAVE, STOP), (AICA + 0x2C00, 0)]);
    let setup = setup(ConsoleProfile::default(), rom);
    let mut session = DcSession::boot(setup, NonZeroU64::MIN, &Serial).unwrap();
    // Both stores are complete, but the first sample (and ARM run) is due
    // only after more than 4,500 SH-4 clocks.
    let cut = Time::dc(1_000 * DcTimebase::CORE_CLOCK);
    let outcome = session
        .system
        .run_dc_with_output(&mut Play, cut, &mut session.recovery, &mut ());
    assert_eq!(outcome, top_core::RunOutcome::Reached(cut));
    let probe = session.probe().unwrap();
    let arm = probe.dc_ext().unwrap().dc_arm();
    assert!(!arm.reset);
    assert_eq!((arm.pc, arm.opcode), (Some(0), None));
    let location = probe.location(DC_ARM).unwrap();
    assert_eq!(location.pc, 0);
    assert_eq!(location.bytes, STOP.to_le_bytes());
    assert_eq!(probe.dc_ext().unwrap().dc_arm(), arm);
    assert_eq!(probe.pause(), Ok(cut));
}

#[test]
fn fiq_exposes_live_and_inactive_banks_and_the_prefetched_instruction() {
    let mut session = sound_session(&[
        (WAVE, 0xE3A0_8035),      // mov r8,#0x35
        (WAVE + 4, 0xE3A0_D046),  // mov sp,#0x46
        (WAVE + 8, 0xE10F_0000),  // mrs r0,cpsr
        (WAVE + 12, 0xE3C0_0040), // bic r0,r0,#0x40
        (WAVE + 16, 0xE129_F000), // msr cpsr,r0
        (WAVE + 20, STOP),
        (WAVE + 0x1C, 0xE3A0_8073), // mov r8,#0x73 in FIQ
        (WAVE + 0x20, 0xE3A0_D082), // mov sp,#0x82
        (WAVE + 0x24, STOP),
        (AICA + 0x28A8, 0x20), // software request at level 1
        (AICA + 0x289C, 0x20),
        (AICA + 0x28A0, 0x20),
        (AICA + 0x2C00, 0), // release the ARM
    ]);
    let probe = session.probe().unwrap();
    let arm = probe.dc_ext().unwrap().dc_arm();
    assert!(!arm.reset);
    assert_eq!(arm.fiq_level, 1);
    assert_eq!(peek(probe, DC_ARM_BUS, 0x80_2D00), [1, 0, 0, 0]);
    assert_eq!(arm.cpsr & 0x1F, 0x11);
    assert_eq!(arm.spsr[0] & 0xFF, 0x93);
    assert_eq!((arm.r[8], arm.r[13]), (0x73, 0x82));
    assert_eq!((arm.r8_r12[0][0], arm.r8_r12[1][0]), (0x35, 0x73));
    assert_eq!(arm.sp_lr[3], [0x46, 0]);
    assert_eq!(arm.sp_lr[1], [0x82, arm.r[14]]);
    assert_ne!(arm.r[14], 0);
    assert_eq!(
        (arm.pc, arm.r[15], arm.opcode),
        (Some(0x24), 0x2C, Some(STOP))
    );
    let location = probe.location(DC_ARM).unwrap();
    assert_eq!(location.pc, 0x24);
    assert_eq!(location.bytes, STOP.to_le_bytes());
    assert!(location.complete);
    let registers = probe.registers(DC_ARM).unwrap();
    assert_eq!(registers.len(), 17);
    assert_eq!(registers[15].name, "r15");
    let mut visible = arm.r;
    visible[15] = location.pc;
    for (reg, expected) in registers.iter().zip(visible.into_iter().chain([arm.cpsr])) {
        assert_eq!((reg.value, reg.bits), (u64::from(expected), 32));
    }
    let listing = probe.listing(DC_ARM, 0x21, 2).unwrap();
    assert_eq!(listing[0].pc, 0x20);
    assert_eq!(listing[0].text, "mov sp, #0x82");
    assert_eq!(listing[1].bytes, location.bytes);
    assert_eq!(listing[1].text, "b 0x00000024");
    assert_eq!(
        probe
            .disassemble(DC_ARM, location.pc, &location.bytes)
            .as_deref(),
        Some("b 0x00000024")
    );
    assert_eq!(probe.listing(DC_ARM, u32::MAX, 2).unwrap().len(), 1);
}

#[test]
fn logical_arm_and_physical_wave_reads_respect_lanes_inhibits_and_bounds() {
    let writes = [
        (WAVE, 0x4433_2211),
        (WAVE + 0x1F_FFFC, 0x8877_6655),
        (AICA + 4, 0x1234),
        (AICA + 0x2880, 4), // close RAM to the ARM
    ];
    let mut session = sound_session(&writes[..3]);
    let probe = session.probe().unwrap();
    assert_eq!(
        peek(probe, DC_ARM_BUS, 0x011F_FFFE),
        [0x77, 0x88, 0x11, 0x22]
    );
    assert_eq!(peek(probe, DC_ARM_BUS, 0x80_0004), [0x34, 0x12, 0, 0]);
    assert_eq!(peek(probe, DC_ARM_BUS, 0x80_2C00), [0; 4]);
    assert_eq!(peek(probe, DC_ARM_BUS, 0x80_8000), [0; 4]);
    assert_eq!(peek(probe, DC_ARM_BUS, 0xFFFF_FFFC), [0; 4]);
    assert_eq!(
        peek(probe, DC_WAVE_RAM, 0x1F_FFFC),
        [0x55, 0x66, 0x77, 0x88]
    );
    for (space, address) in [
        (DC_ARM_BUS, 0xFFFF_FFFD),
        (DC_ARM_BUS, u64::MAX),
        (DC_WAVE_RAM, 0x1F_FFFD),
        (DC_WAVE_RAM, u64::MAX),
        (AddressSpace(0), 0),
    ] {
        let mut bytes = [0xAA; 4];
        assert_eq!(
            probe.peek(space, address, &mut bytes),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(bytes, [0xAA; 4]);
    }
    drop(session);
    let mut closed = sound_session(&writes);
    let probe = closed.probe().unwrap();
    assert_eq!(peek(probe, DC_ARM_BUS, 0), [0; 4]);
    assert_eq!(peek(probe, DC_WAVE_RAM, 0), [0x11, 0x22, 0x33, 0x44]);
}

fn playing() -> DcSession {
    sound_session(&[
        (WAVE + 0x1_1000, 0x4000_4000),
        (WAVE + 0x1_1004, 0xC000_C000),
        (WAVE + 0x1_1008, 0x4000_4000),
        (AICA + 0x2800, 15),
        (AICA + 0x280C, 63 << 8), // monitor the last slot
        (LAST + 4, 0x1000),
        (LAST + 0x0C, 4),
        (LAST + 0x10, 31),
        (LAST + 0x14, (15 << 10) | (31 << 5)),
        (LAST + 0x18, (14 << 11) | 0x100),
        (LAST + 0x20, 0xA3),
        (LAST + 0x24, 0x0F02),
        (LAST + 0x28, 0x0124),
        (LAST + 0x2C, 0x1234),
        (LAST + 0x44, 0x1F02),
        (LAST, 0xC201), // execute, key on, looping PCM16
        (AICA, 0x4180), // slot 0 armed for ADPCM streaming, no execute
        (AICA + 0x80, 0x80),
        (AICA + 0x100, 0x100),
    ])
}

#[test]
fn slot_views_distinguish_programmed_keys_from_playback_without_acknowledging_loops() {
    let mut session = playing();
    let hash = session.state_hash().unwrap();
    let cut = session.cut();
    let probe = session.probe().unwrap();
    let dc = probe.dc_ext().unwrap();
    for index in 0..DC_AICA_SLOTS {
        let slot = dc.dc_aica_slot(index).unwrap();
        assert_eq!(slot.active, index == 63);
    }
    for index in [DC_AICA_SLOTS, usize::MAX] {
        assert_eq!(dc.dc_aica_slot(index), Err(DebugError::InvalidTarget));
    }
    let armed = dc.dc_aica_slot(0).unwrap();
    assert!(armed.source.key_on);
    assert_eq!(armed.source.format, DcSampleFormat::AdpcmStream);
    assert_eq!(
        dc.dc_aica_slot(1).unwrap().source.format,
        DcSampleFormat::Pcm8
    );
    assert_eq!(
        dc.dc_aica_slot(2).unwrap().source.format,
        DcSampleFormat::Adpcm
    );
    let slot = dc.dc_aica_slot(63).unwrap();
    assert_eq!((slot.raw[0], slot.raw[17]), (0x4201, 0x1F02));
    assert_eq!(slot.source.format, DcSampleFormat::Pcm16);
    assert!(slot.source.key_on && slot.source.looping);
    assert_eq!(slot.source.address, 0x1_1000);
    assert_eq!((slot.source.loop_start, slot.source.loop_end), (0, 4));
    assert_eq!((slot.octave, slot.frequency_number), (-2, 0x100));
    assert_eq!((slot.direct_level, slot.pan, slot.total_level), (15, 2, 1));
    assert_eq!((slot.dsp_input, slot.dsp_level), (3, 10));
    assert!(slot.loop_end_seen && slot.filter_bypassed);
    assert!((1..=4).contains(&slot.position));
    assert_eq!((slot.amplitude.stage, slot.amplitude.level), (1, 0));
    assert_eq!((slot.filter.stage, slot.filter.level), (0, 0x1234));
    for _ in 0..2 {
        assert_eq!(peek(probe, DC_ARM_BUS, 0x80_2810), [0, 0xA0, 0, 0]);
        assert_eq!(peek(probe, DC_SH4_BUS, 0xA070_2810), [0, 0xA0, 0, 0]);
        assert_eq!(
            u32::from_le_bytes(peek(probe, DC_ARM_BUS, 0x80_2814)),
            slot.position
        );
        assert_eq!(dc.dc_aica_slot(63).unwrap(), slot);
    }
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn inspection_and_restore_preserve_sound_and_the_next_field() {
    let mut session = playing();
    let saved = session.save_bytes(StateContext::File).unwrap();
    run(&mut session);
    let expected = session.digests().unwrap();
    let samples = session.pcm.frames.clone();
    assert!(samples.iter().any(|frame| *frame != [0, 0]));
    let hash = session.state_hash().unwrap();

    session.reset(ResetKind::PowerOn).unwrap();
    let slot = session
        .probe()
        .unwrap()
        .dc_ext()
        .unwrap()
        .dc_aica_slot(63)
        .unwrap();
    assert!(!slot.active && !slot.loop_end_seen);
    session.load_bytes(StateContext::File, &saved).unwrap();
    let probe = session.probe().unwrap();
    let dc = probe.dc_ext().unwrap();
    assert!(dc.dc_arm().reset);
    assert!(dc.dc_aica_slot(63).unwrap().loop_end_seen);
    assert_eq!(peek(probe, DC_ARM_BUS, 0x80_2810), [0, 0xA0, 0, 0]);
    run(&mut session);
    assert_eq!(session.pcm.frames, samples);
    assert_eq!(session.digests(), Some(expected));
    assert_eq!(session.state_hash().unwrap(), hash);
}
