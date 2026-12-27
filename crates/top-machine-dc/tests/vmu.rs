// SPDX-License-Identifier: MPL-2.0
//! End-to-end Dreamcast Maple expansion sockets and protocol-level VMU
//! integration tests (`MPL-05`, `MPL-06`, `MPL-07`, `ADR-0069`, `ADR-0070`,
//! `ADR-0078`).
mod common;

use core::num::NonZeroU64;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use common::{CORE, MAPLE, NOP, Program, RAM, SECOND, SLEEP, run, word};
use top_bus::DevicePath;
use top_bus::av::{
    AuxAudioBatch, AuxAudioBuffer, AuxPart, AuxScreenRef, AuxSink, FrameSink, PcmBatch, PixelCode,
    Span,
};
use top_core::{Play, RunOutcome, System};
use top_dc::ConsoleProfile;
use top_disc::{CdMedia, DiscSet, Frame, FrameSource, MediaFault, open_gdi};
use top_holly::sb::{SB_SFRES, SFRES_KEY, normal};
use top_machine_dc::{
    ControllerCondition, Dc, DcExt, HostError, Machine, OTHER_VMU, Setup, VMU_FLASH_LEN, Vmu,
    VmuButtons, VmuError, VmuMount,
};
use top_maple::frame::{Address, Command, Header};
use top_maple::function::FunctionSet;
use top_maple::vmu::{AUDIO_RATE, BLOCK_BYTES, ERR_PHASE, ICON_FLASH, LCD_BYTES, PHASE_BYTES};
use top_state::StateError;
use top_state::file::{self, Directory};
use top_time::civil::{Civil, CivilTime};
use top_time::{DcTimebase, Time};

const VMU_PATH_0_1: DevicePath = DevicePath {
    port: 0,
    sockets: [1, 0, 0],
};
const VMU_PATH_0_2: DevicePath = DevicePath {
    port: 0,
    sockets: [2, 0, 0],
};
const UNIT_A: [u8; 32] = [0x11; 32];
const UNIT_B: [u8; 32] = [0x22; 32];
const DRIVE: u32 = 0xA05F_7000;
const SB_BASE: u32 = 0xA05F_6800;

fn header_word(command: Command, recipient: Address, sender: Address, words: u8) -> u32 {
    Header {
        command: command.to_byte(),
        recipient,
        sender,
        words,
    }
    .to_word()
}

fn location(partition: u8, phase: u8, block: u16) -> u32 {
    let [hi, lo] = block.to_be_bytes();
    u32::from_le_bytes([partition, phase, hi, lo])
}

fn append_copy_and_maple(program: &mut Program, rom_offset: u32, ram_phys: u32, words: usize) {
    program
        .set(1, 0xA000_0000 + rom_offset)
        .set(2, 0xA000_0000 + ram_phys)
        .set(3, u32::try_from(words).unwrap())
        // mov.l @r1+,r0; mov.l r0,@r2; add #4,r2; dt r3; bf -6
        .code(&[0x6016, 0x2202, 0x7204, 0x4310, 0x8BFA])
        .store(&[
            (MAPLE + 0x8C, 0x6155_007F),
            (MAPLE + 0x04, ram_phys),
            (MAPLE + 0x14, 1),
            (MAPLE + 0x18, 1),
        ]);
}

/// Builds a boot ROM that copies `table` from ROM offset `0x1000` into main RAM
/// at `0x0C00_0100`, triggers a Maple DMA transfer, and sleeps.
fn maple_table_program(table: &[u32]) -> Program {
    let mut program = Program::new();
    program.data(0x1000, table);
    append_copy_and_maple(&mut program, 0x1000, 0x0C00_0100, table.len());
    program.halt();
    program
}

fn push_frame(
    table: &mut Vec<u32>,
    last: bool,
    port: u8,
    reply_phys: u32,
    header: u32,
    payload: &[u32],
) {
    let words = u32::try_from(payload.len()).unwrap();
    let instr = (u32::from(last) << 31) | (u32::from(port & 3) << 16) | words;
    table.push(instr);
    table.push(reply_phys);
    table.push(header);
    table.extend_from_slice(payload);
}

fn maple_done(machine: &Machine) -> bool {
    machine.board().irq.read(0x100).unwrap() & (1 << normal::MAPLE_DMA_DONE) != 0
}

fn lcd_words(bitmap: &[u8; LCD_BYTES]) -> Vec<u32> {
    let mut payload = vec![FunctionSet::LCD.to_wire(), 0];
    for chunk in bitmap.chunks_exact(4) {
        payload.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    payload
}

#[derive(Default)]
struct CaptureSink {
    console_pcm: Vec<[i16; 2]>,
}

impl FrameSink for CaptureSink {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.console_pcm.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct CaptureAux {
    decline_screens: bool,
    screen_calls: usize,
    screens: Vec<(DevicePath, u64, u32, Vec<u8>)>,
    audio: AuxAudioBuffer,
}

impl AuxSink for CaptureAux {
    fn wants_aux_screens(&self) -> bool {
        !self.decline_screens
    }

    fn aux_screen(&mut self, screen: AuxScreenRef<'_>) {
        self.screen_calls += 1;
        self.screens.push((
            screen.path,
            screen.digest().unwrap(),
            screen.icons,
            screen.pixels.to_vec(),
        ));
    }

    fn aux_audio(&mut self, batch: AuxAudioBatch<'_>) {
        self.audio.push(batch);
    }
}

fn save_file_bytes(system: &System<Dc>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (bound, chunks) = system.dc_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0u8; bound];
    let len = system.dc_save_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(len);
    (bytes, chunks)
}

fn state_hash(system: &mut System<Dc>) -> top_state::StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn build_discovery_table() -> Vec<u32> {
    let mut table = Vec::new();
    let entries = [
        (false, 0, 0x0C00_2000, Address::main(0), Address::host(0)),
        (
            false,
            0,
            0x0C00_2200,
            Address::socket(0, 0),
            Address::host(0),
        ),
        (
            false,
            0,
            0x0C00_2400,
            Address::socket(0, 1),
            Address::host(0),
        ),
        (
            true,
            1,
            0x0C00_2600,
            Address::socket(1, 0),
            Address::host(1),
        ),
    ];
    for (last, port, reply, recipient, sender) in entries {
        let header = header_word(Command::DeviceRequest, recipient, sender, 0);
        push_frame(&mut table, last, port, reply, header, &[]);
    }
    table
}

#[test]
fn controller_advertises_occupied_sockets_and_routes_vmu_discovery() {
    let program = maple_table_program(&build_discovery_table());
    let mut machine = program.machine();
    machine.set_controller(0, Some(ControllerCondition::idle()));
    machine.set_vmu(0, 0, VmuMount::Formatted).unwrap();
    machine.set_vmu(0, 1, VmuMount::Formatted).unwrap();

    run(&mut machine, SECOND / 200);
    assert!(maple_done(&machine));
    // Controller sender reports both occupied sockets (0x20 | 0x03 = 0x23).
    assert_eq!(word(&machine, 0x2000).to_le_bytes(), [5, 0x00, 0x23, 28]);
    assert_eq!(word(&machine, 0x2200).to_le_bytes(), [5, 0x00, 0x01, 28]);
    assert_eq!(word(&machine, 0x2400).to_le_bytes(), [5, 0x00, 0x02, 28]);
    let expected_info = Vmu::default().info().to_words();
    for (idx, expected) in expected_info.into_iter().enumerate() {
        assert_eq!(
            word(&machine, 0x2204 + 4 * idx),
            expected,
            "socket 0[{idx}]"
        );
        assert_eq!(
            word(&machine, 0x2404 + 4 * idx),
            expected,
            "socket 1[{idx}]"
        );
    }
    assert_eq!(word(&machine, 0x2600), u32::MAX);

    let mut one_vmu = program.machine();
    one_vmu.set_controller(0, Some(ControllerCondition::idle()));
    one_vmu.set_vmu(0, 0, VmuMount::Formatted).unwrap();
    run(&mut one_vmu, SECOND / 200);
    assert_eq!(word(&one_vmu, 0x2000).to_le_bytes(), [5, 0x00, 0x21, 28]);
    assert_eq!(word(&one_vmu, 0x2200).to_le_bytes(), [5, 0x00, 0x01, 28]);
    assert_eq!(word(&one_vmu, 0x2400), u32::MAX);

    let mut unplugged = program.machine();
    unplugged.set_vmu(0, 0, VmuMount::Formatted).unwrap();
    run(&mut unplugged, SECOND / 200);
    assert_eq!(word(&unplugged, 0x2000), u32::MAX);
    assert_eq!(word(&unplugged, 0x2200), u32::MAX);
    assert_eq!(
        unplugged.set_vmu(4, 0, VmuMount::Formatted),
        Err(VmuError::Socket)
    );
    assert_eq!(
        unplugged.set_vmu(0, 2, VmuMount::Formatted),
        Err(VmuError::Socket)
    );
    assert_eq!(
        unplugged.set_vmu(0, 0, VmuMount::Image(&[0; 16])),
        Err(VmuError::FlashSize(16))
    );
}

#[test]
fn all_eight_vmu_paths_deliver_in_order_and_declining_screens_keeps_hash() {
    let program = maple_table_program(&build_discovery_table());
    let build_full = || {
        let mut sys =
            Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
        for port in 0..4u32 {
            sys.dc_set_controller(DevicePath::port(port), Some(ControllerCondition::idle()))
                .unwrap();
            for socket in 1..=2u8 {
                let path = DevicePath {
                    port,
                    sockets: [socket, 0, 0],
                };
                sys.dc_set_vmu(path, VmuMount::Formatted).unwrap();
            }
        }
        sys
    };

    let target = Time::dc(Machine::normalize(SECOND / 200));
    let mut with_screens = build_full();
    let mut slot_a = with_screens.slot();
    let mut aux_a = CaptureAux::default();
    assert_eq!(
        with_screens.run_dc_with_aux(&mut Play, target, &mut slot_a, &mut (), &mut aux_a),
        RunOutcome::Reached(target)
    );
    let paths: Vec<DevicePath> = aux_a.screens.iter().map(|entry| entry.0).collect();
    let expected: Vec<DevicePath> = (0..4u32)
        .flat_map(|port| {
            (1..=2u8).map(move |socket| DevicePath {
                port,
                sockets: [socket, 0, 0],
            })
        })
        .collect();
    assert_eq!(paths, expected);

    let mut without_screens = build_full();
    let mut slot_b = without_screens.slot();
    let mut aux_b = CaptureAux {
        decline_screens: true,
        ..CaptureAux::default()
    };
    assert_eq!(
        without_screens.run_dc_with_aux(&mut Play, target, &mut slot_b, &mut (), &mut aux_b),
        RunOutcome::Reached(target)
    );
    assert_eq!(aux_b.screen_calls, 0);
    assert_eq!(
        state_hash(&mut with_screens),
        state_hash(&mut without_screens)
    );
}

fn build_ft1_write_read_table(block_num: u16, pattern: &[u8]) -> Vec<u32> {
    let ft1 = FunctionSet::STORAGE.to_wire();
    let vmu = Address::socket(0, 0);
    let host = Address::host(0);
    let mut table = Vec::new();
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2000,
        header_word(Command::DeviceRequest, vmu, host, 0),
        &[],
    );
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2100,
        header_word(Command::GetMediaInfo, vmu, host, 2),
        &[ft1, 0],
    );
    for phase in 0..4u8 {
        let mut payload = vec![ft1, location(0, phase, block_num)];
        let slice = &pattern[usize::from(phase) * PHASE_BYTES..][..PHASE_BYTES];
        for chunk in slice.chunks_exact(4) {
            payload.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        push_frame(
            &mut table,
            false,
            0,
            0x0C00_2200 + u32::from(phase) * 0x20,
            header_word(Command::BlockWrite, vmu, host, 34),
            &payload,
        );
    }
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2300,
        header_word(Command::GetLastError, vmu, host, 2),
        &[ft1, location(0, 4, block_num)],
    );
    push_frame(
        &mut table,
        true,
        0,
        0x0C00_2400,
        header_word(Command::BlockRead, vmu, host, 2),
        &[ft1, location(0, 0, block_num)],
    );
    table
}

#[test]
fn sh4_maple_ft1_four_phase_write_command_13_read_back_and_power_cycle() {
    let ft1 = FunctionSet::STORAGE.to_wire();
    let block_num: u16 = 37;
    let pattern: Vec<u8> = (0..BLOCK_BYTES)
        .map(|index| u8::try_from((index * 29 + 3) & 0xFF).unwrap())
        .collect();
    let program = maple_table_program(&build_ft1_write_read_table(block_num, &pattern));
    let mut system =
        Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    system
        .dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
        .unwrap();
    system
        .dc_insert_vmu(VMU_PATH_0_1, UNIT_A, VmuMount::Formatted)
        .unwrap();

    let mut slot = system.slot();
    let target = Time::dc(Machine::normalize(SECOND / 50));
    assert_eq!(
        system.run_dc_with_output(&mut Play, target, &mut slot, &mut ()),
        RunOutcome::Reached(target)
    );
    let machine = system.machine();
    assert!(maple_done(machine));
    assert_eq!(word(machine, 0x2100).to_le_bytes(), [8, 0x00, 0x01, 7]);
    for phase in 0..4usize {
        assert_eq!(
            word(machine, 0x2200 + phase * 0x20).to_le_bytes(),
            [7, 0x00, 0x01, 0]
        );
    }
    assert_eq!(word(machine, 0x2300).to_le_bytes(), [7, 0x00, 0x01, 0]);
    assert_eq!(word(machine, 0x2400).to_le_bytes(), [8, 0x00, 0x01, 130]);
    assert_eq!(word(machine, 0x2404), ft1);
    assert_eq!(word(machine, 0x2408), location(0, 0, block_num));
    let mut read_bytes = Vec::with_capacity(BLOCK_BYTES);
    for idx in 0..128 {
        read_bytes.extend_from_slice(&word(machine, 0x240C + 4 * idx).to_le_bytes());
    }
    assert_eq!(read_bytes, pattern);

    let start = usize::from(block_num) * BLOCK_BYTES;
    let flash = machine.vmu_flash(0, 0).unwrap();
    assert_eq!(flash.len(), VMU_FLASH_LEN);
    assert_eq!(&flash[start..start + BLOCK_BYTES], &pattern[..]);

    let cycled = Dc::power_cycle(&system, NonZeroU64::MIN).unwrap();
    assert_eq!(cycled.machine().vmu_unit(0, 0), Some(UNIT_A));
    let cycled_flash = cycled.machine().vmu_flash(0, 0).unwrap();
    assert_eq!(&cycled_flash[start..start + BLOCK_BYTES], &pattern[..]);
}

fn build_lcd_buzzer_table(bitmap: &[u8; LCD_BYTES], sound_word: u32) -> Vec<u32> {
    let ft3 = FunctionSet::TIMER.to_wire();
    let vmu = Address::socket(0, 0);
    let host = Address::host(0);
    let mut table = Vec::new();
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2000,
        header_word(Command::DeviceRequest, vmu, host, 0),
        &[],
    );
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2100,
        header_word(Command::BlockWrite, vmu, host, 50),
        &lcd_words(bitmap),
    );
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2200,
        header_word(Command::GetCondition, vmu, host, 1),
        &[ft3],
    );
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2240,
        header_word(Command::BlockRead, vmu, host, 2),
        &[ft3, 0],
    );
    push_frame(
        &mut table,
        true,
        0,
        0x0C00_2280,
        header_word(Command::SetCondition, vmu, host, 2),
        &[ft3, sound_word],
    );
    table
}

fn run_lcd_buzzer_case(
    bitmap: &[u8; LCD_BYTES],
    sound_word: u32,
    attach_vmu: bool,
) -> (System<Dc>, CaptureSink, CaptureAux) {
    let program = maple_table_program(&build_lcd_buzzer_table(bitmap, sound_word));
    let mut system =
        Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    system
        .dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
        .unwrap();
    if attach_vmu {
        system
            .dc_set_vmu(VMU_PATH_0_1, VmuMount::Formatted)
            .unwrap();
        system
            .dc_set_vmu_buttons(VMU_PATH_0_1, VmuButtons(!(VmuButtons::UP | VmuButtons::B)))
            .unwrap();
    }
    let mut slot = system.slot();
    let mut main_sink = CaptureSink::default();
    let mut aux_sink = CaptureAux::default();
    let target = Time::dc(Machine::normalize(SECOND / 100));
    assert_eq!(
        system.run_dc_with_aux(&mut Play, target, &mut slot, &mut main_sink, &mut aux_sink),
        RunOutcome::Reached(target)
    );
    (system, main_sink, aux_sink)
}

#[test]
fn sh4_maple_ft2_lcd_and_ft3_buzzer_emit_aux1_axa1_without_affecting_aud1() {
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[0] = 0x80;
    bitmap[12] = 0x5A;
    bitmap[LCD_BYTES - 1] = 0x01;
    let beep = u32::from_le_bytes([200, 100, 0, 0]);

    let (mut beeping_sys, beeping_main, mut beeping_aux) = run_lcd_buzzer_case(&bitmap, beep, true);
    let (_, silent_main, silent_aux) = run_lcd_buzzer_case(&bitmap, 0, true);
    let (_, _, no_vmu_aux) = run_lcd_buzzer_case(&bitmap, beep, false);

    assert_eq!(no_vmu_aux.screen_calls, 0);
    assert!(no_vmu_aux.screens.is_empty());
    assert!(no_vmu_aux.audio.is_empty());

    assert!(!beeping_main.console_pcm.is_empty());
    assert_eq!(beeping_main.console_pcm, silent_main.console_pcm);

    let machine = beeping_sys.machine();
    assert_eq!(word(machine, 0x2200).to_le_bytes(), [8, 0x00, 0x01, 2]);
    assert_eq!(
        word(machine, 0x2208).to_le_bytes(),
        [!(VmuButtons::UP | VmuButtons::B) | 0xC0, 0, 0, 0]
    );
    assert_eq!(word(machine, 0x2240).to_le_bytes(), [8, 0x00, 0x01, 3]);
    assert_eq!(word(machine, 0x2248).to_le_bytes(), [0xD1, 0x07, 9, 9]);
    assert_eq!(word(machine, 0x224C).to_le_bytes(), [1, 46, 40, 0]);

    assert_eq!(beeping_aux.screens.len(), 1);
    let (path, aux1, icons, pixels) = &beeping_aux.screens[0];
    assert_eq!(*path, VMU_PATH_0_1);
    assert_eq!(*icons, 0);
    assert_eq!(pixels[0], 1);
    assert_eq!(pixels[1], 0);
    assert_eq!(pixels[48 * 32 - 1], 1);
    assert_eq!(*aux1, silent_aux.screens[0].1);

    let mut total_samples = 0usize;
    let mut saw_pos = false;
    let mut saw_neg = false;
    assert!(beeping_aux.audio.drain_ordered(|batch| {
        assert_eq!(batch.path, VMU_PATH_0_1);
        assert_eq!(batch.rate, AUDIO_RATE);
        assert!(batch.digest().is_some());
        total_samples += batch.samples.len();
        saw_pos |= batch.samples.iter().any(|&sample| sample > 0);
        saw_neg |= batch.samples.iter().any(|&sample| sample < 0);
    }));
    assert!(total_samples > 200);
    assert!(saw_pos && saw_neg);
    assert!(silent_aux.audio.is_empty());

    assert_eq!(
        beeping_sys.dc_set_vmu(DevicePath::port(0), VmuMount::Formatted),
        Err(HostError::Path)
    );
    assert_eq!(
        beeping_sys.dc_set_vmu(
            DevicePath {
                port: 0,
                sockets: [3, 0, 0]
            },
            VmuMount::Formatted
        ),
        Err(HostError::Path)
    );
    assert_eq!(
        beeping_sys.dc_set_vmu(VMU_PATH_0_1, VmuMount::Image(&[0; 8])),
        Err(HostError::FlashSize(8))
    );
    assert_eq!(
        beeping_sys.dc_set_vmu_buttons(VMU_PATH_0_2, VmuButtons::IDLE),
        Err(HostError::Path)
    );
}

fn build_two_stage_write_program(block_num: u16, pattern: &[u8]) -> Program {
    let ft1 = FunctionSet::STORAGE.to_wire();
    let ft3 = FunctionSet::TIMER.to_wire();
    let vmu = Address::socket(0, 0);
    let host = Address::host(0);
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[3] = 0xF0;

    let mut stage1 = Vec::new();
    push_frame(
        &mut stage1,
        false,
        0,
        0x0C00_2000,
        header_word(Command::DeviceRequest, vmu, host, 0),
        &[],
    );
    push_frame(
        &mut stage1,
        false,
        0,
        0x0C00_2100,
        header_word(Command::BlockWrite, vmu, host, 50),
        &lcd_words(&bitmap),
    );
    let mut phase0 = vec![ft1, location(0, 0, block_num)];
    for chunk in pattern[..PHASE_BYTES].chunks_exact(4) {
        phase0.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    push_frame(
        &mut stage1,
        false,
        0,
        0x0C00_2200,
        header_word(Command::BlockWrite, vmu, host, 34),
        &phase0,
    );
    push_frame(
        &mut stage1,
        true,
        0,
        0x0C00_2240,
        header_word(Command::SetCondition, vmu, host, 2),
        &[ft3, u32::from_le_bytes([180, 90, 0, 0])],
    );

    let mut stage2 = Vec::new();
    for phase in 1..4u8 {
        let mut payload = vec![ft1, location(0, phase, block_num)];
        let slice = &pattern[usize::from(phase) * PHASE_BYTES..][..PHASE_BYTES];
        for chunk in slice.chunks_exact(4) {
            payload.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        push_frame(
            &mut stage2,
            false,
            0,
            0x0C00_2280 + u32::from(phase) * 0x20,
            header_word(Command::BlockWrite, vmu, host, 34),
            &payload,
        );
    }
    push_frame(
        &mut stage2,
        true,
        0,
        0x0C00_2340,
        header_word(Command::GetLastError, vmu, host, 2),
        &[ft1, location(0, 4, block_num)],
    );

    let mut program = Program::new();
    program.data(0x1000, &stage1);
    program.data(0x1800, &stage2);
    append_copy_and_maple(&mut program, 0x1000, 0x0C00_0100, stage1.len());
    // Wait ~6 ms on TMU0 (12.5 MHz -> 75_000 ticks), past the 5 ms savestate cut, then finish phases 1..3 + cmd 13.
    program.listen(0xA000_0000 - 0x600 + 0x200);
    program.store(&[(0xFFD8_000C, 75_000), (0xFFD8_0008, 75_000)]);
    program.store16(&[(0xFFD8_0010, 0x20), (0xFFD0_0004, 0xF000)]);
    program
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[0x2100, SLEEP, NOP]);
    append_copy_and_maple(&mut program, 0x1800, 0x0C00_0400, stage2.len());
    program.halt();
    assert!(program.at < 0x200);
    program.at = 0x200;
    program.set(0, 0).set(1, 0xFFD8_0004).code(&[0x2100]);
    program
        .set(1, 0xFFD8_0010)
        .set(0, 0x20)
        .code(&[0x6411, 0x2101, 0x002B, NOP]);
    program
}

#[test]
fn split_run_and_savestate_file_round_trip_preserve_vmu_state_and_digests() {
    let block_num: u16 = 12;
    let pattern: Vec<u8> = (0..BLOCK_BYTES)
        .map(|index| u8::try_from((index * 17 + 5) & 0xFF).unwrap())
        .collect();
    let program = build_two_stage_write_program(block_num, &pattern);
    let mid = Time::dc(Machine::normalize(SECOND / 200));
    let end = Time::dc(Machine::normalize(SECOND / 80));

    let make_system = || {
        let mut sys =
            Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
        sys.dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
            .unwrap();
        sys.dc_insert_vmu(VMU_PATH_0_1, UNIT_A, VmuMount::Formatted)
            .unwrap();
        sys
    };

    let mut straight = make_system();
    let mut straight_slot = straight.slot();
    let mut straight_aux = CaptureAux::default();
    assert_eq!(
        straight.run_dc_with_aux(
            &mut Play,
            end,
            &mut straight_slot,
            &mut (),
            &mut straight_aux
        ),
        RunOutcome::Reached(end)
    );
    let straight_hash = state_hash(&mut straight);
    let mut straight_axa = Vec::new();
    assert!(straight_aux.audio.drain_ordered(|batch| {
        straight_axa.push((batch.path, batch.first, batch.digest().unwrap()));
    }));
    let straight_aux1 = straight_aux.screens.last().unwrap().1;

    let mut first = make_system();
    let mut first_slot = first.slot();
    let mut split_aux = CaptureAux::default();
    assert_eq!(
        first.run_dc_with_aux(&mut Play, mid, &mut first_slot, &mut (), &mut split_aux),
        RunOutcome::Reached(mid)
    );
    let start = usize::from(block_num) * BLOCK_BYTES;
    assert_eq!(first.machine().vmu(0, 0).unwrap().icons(), ICON_FLASH);
    assert!(
        first.machine().vmu_flash(0, 0).unwrap()[start..start + BLOCK_BYTES]
            .iter()
            .all(|&b| b == 0)
    );
    let (file_bytes, chunks) = save_file_bytes(&first);

    let mut restored = make_system();
    let mut load_scratch = restored.state_scratch();
    let mut directory = Directory::try_new(chunks).unwrap();
    restored
        .dc_load_file(&file_bytes, &mut load_scratch, &mut directory)
        .unwrap();
    let mut restored_slot = restored.slot();
    assert_eq!(
        restored.run_dc_with_aux(&mut Play, end, &mut restored_slot, &mut (), &mut split_aux),
        RunOutcome::Reached(end)
    );
    assert_eq!(state_hash(&mut restored), straight_hash);
    assert_eq!(restored.machine().vmu(0, 0).unwrap().icons(), 0);
    assert_eq!(
        &restored.machine().vmu_flash(0, 0).unwrap()[start..start + BLOCK_BYTES],
        &pattern[..]
    );

    let mut split_axa = Vec::new();
    assert!(split_aux.audio.drain_ordered(|batch| {
        split_axa.push((batch.path, batch.first, batch.digest().unwrap()));
    }));
    assert_eq!(split_axa, straight_axa);
    assert_eq!(split_aux.screens.last().unwrap().1, straight_aux1);
}

#[test]
fn savestate_file_load_enforces_vmu_unit_identity() {
    let program = maple_table_program(&build_discovery_table());
    let mut image_a = vec![0u8; VMU_FLASH_LEN];
    let mut image_b = vec![0u8; VMU_FLASH_LEN];
    image_a[0..16].fill(0xAA);
    image_b[0..16].fill(0xBB);

    let mut sys_a =
        Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    sys_a
        .dc_insert_vmu(VMU_PATH_0_1, UNIT_A, VmuMount::Image(&image_a))
        .unwrap();
    let (file_a, chunks) = save_file_bytes(&sys_a);

    // Card A file must NOT load over Card B; Card B flash stays untouched.
    let mut sys_b =
        Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    sys_b
        .dc_insert_vmu(VMU_PATH_0_1, UNIT_B, VmuMount::Image(&image_b))
        .unwrap();
    let mut scratch = sys_b.state_scratch();
    let mut dir = Directory::try_new(chunks).unwrap();
    assert_eq!(
        sys_b.dc_load_file(&file_a, &mut scratch, &mut dir),
        Err(file::Error::Scalar(StateError::IncompatibleOption(
            OTHER_VMU
        )))
    );
    assert_eq!(
        &sys_b.machine().vmu_flash(0, 0).unwrap()[0..16],
        &[0xBB; 16]
    );

    // Card A file must NOT load onto an empty socket.
    let mut sys_empty =
        Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    let mut scratch_e = sys_empty.state_scratch();
    assert_eq!(
        sys_empty.dc_load_file(&file_a, &mut scratch_e, &mut dir),
        Err(file::Error::Scalar(StateError::IncompatibleOption(
            OTHER_VMU
        )))
    );
    assert!(sys_empty.machine().vmu(0, 0).is_none());

    // Empty-socket file must NOT load onto Card B.
    let (file_empty, _) = save_file_bytes(&sys_empty);
    assert_eq!(
        sys_b.dc_load_file(&file_empty, &mut scratch, &mut dir),
        Err(file::Error::Scalar(StateError::IncompatibleOption(
            OTHER_VMU
        )))
    );
    assert_eq!(
        &sys_b.machine().vmu_flash(0, 0).unwrap()[0..16],
        &[0xBB; 16]
    );

    // Card A file DOES load onto Card A with newer bytes and restores the saved bytes.
    let mut newer_a = image_a.clone();
    newer_a[0..16].fill(0xCC);
    let mut sys_a_newer =
        Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    sys_a_newer
        .dc_insert_vmu(VMU_PATH_0_1, UNIT_A, VmuMount::Image(&newer_a))
        .unwrap();
    let mut scratch_n = sys_a_newer.state_scratch();
    sys_a_newer
        .dc_load_file(&file_a, &mut scratch_n, &mut dir)
        .unwrap();
    assert_eq!(
        &sys_a_newer.machine().vmu_flash(0, 0).unwrap()[0..16],
        &[0xAA; 16]
    );
}

#[test]
fn power_cycle_preserves_distinct_vmu_calendars_and_subsecond_phase() {
    let ft3 = FunctionSet::TIMER.to_wire();
    let host = Address::host(0);
    let mut table = Vec::new();
    for (socket, date0, date1, last) in [
        (
            0u8,
            u32::from_le_bytes([0xD3, 0x07, 4, 5]), // 2003-04-05
            u32::from_le_bytes([10, 20, 30, 0]),    // 10:20:30
            false,
        ),
        (
            1u8,
            u32::from_le_bytes([0xDC, 0x07, 11, 12]), // 2012-11-12
            u32::from_le_bytes([22, 33, 44, 0]),      // 22:33:44
            true,
        ),
    ] {
        let dev = Address::socket(0, socket);
        let base = 0x0C00_2000 + u32::from(socket) * 0x100;
        push_frame(
            &mut table,
            false,
            0,
            base,
            header_word(Command::DeviceRequest, dev, host, 0),
            &[],
        );
        push_frame(
            &mut table,
            last,
            0,
            base + 0x80,
            header_word(Command::BlockWrite, dev, host, 4),
            &[ft3, 0, date0, date1],
        );
    }

    let program = maple_table_program(&table);
    let mut system =
        Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    system
        .dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
        .unwrap();
    system
        .dc_insert_vmu(VMU_PATH_0_1, UNIT_A, VmuMount::Formatted)
        .unwrap();
    system
        .dc_insert_vmu(VMU_PATH_0_2, UNIT_B, VmuMount::Formatted)
        .unwrap();

    // Run 0.6 s so both VMUs have distinct guest-set calendars plus ~0.6 s sub-second phase.
    let mut slot = system.slot();
    let t1 = Time::dc(Machine::normalize((SECOND * 6) / 10));
    assert_eq!(
        system.run_dc_with_output(&mut Play, t1, &mut slot, &mut ()),
        RunOutcome::Reached(t1)
    );
    let mut cycled = Dc::power_cycle(&system, NonZeroU64::MIN).unwrap();
    assert_eq!(cycled.machine().vmu_unit(0, 0), Some(UNIT_A));
    assert_eq!(cycled.machine().vmu_unit(0, 1), Some(UNIT_B));

    // Run 0.5 s with controller detached (so ROM's Maple writes don't overwrite the calendars):
    // total 1.1 s elapsed must tick both calendars by +1 s, proving fractional phase survived.
    let mut cycled_slot = cycled.slot();
    cycled.dc_set_controller(DevicePath::port(0), None).unwrap();
    let t2 = Time::dc(Machine::normalize(SECOND / 2));
    assert_eq!(
        cycled.run_dc_with_output(&mut Play, t2, &mut cycled_slot, &mut ()),
        RunOutcome::Reached(t2)
    );
    let expected_0 = CivilTime::from_civil(&Civil {
        year: 2003,
        month: 4,
        day: 5,
        weekday: 0,
        hour: 10,
        minute: 20,
        second: 31,
    })
    .unwrap();
    let expected_1 = CivilTime::from_civil(&Civil {
        year: 2012,
        month: 11,
        day: 12,
        weekday: 0,
        hour: 22,
        minute: 33,
        second: 45,
    })
    .unwrap();
    assert_eq!(cycled.machine().vmu(0, 0).unwrap().calendar(), expected_0);
    assert_eq!(cycled.machine().vmu(0, 1).unwrap().calendar(), expected_1);
}

struct LooseDisc {
    disc: CdMedia,
    lost: Arc<AtomicBool>,
}

impl FrameSource for LooseDisc {
    fn identity(&self) -> [u8; 32] {
        self.disc.media_digest()
    }
    fn media_digest(&self) -> [u8; 32] {
        self.disc.media_digest()
    }
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if self.lost.load(Ordering::Relaxed) {
            return Err(MediaFault {
                frame,
                container: "test".into(),
                path: "disc".into(),
                code: 5,
                reason: "gone".into(),
            });
        }
        self.disc.read_normalized(frame, out)
    }
}

fn build_maple_then_disc_read_program() -> Program {
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[0] = 0xAA;
    let table = build_lcd_buzzer_table(&bitmap, u32::from_le_bytes([160, 80, 0, 0]));
    let mut program = Program::new();
    program.data(0x1000, &table);
    append_copy_and_maple(&mut program, 0x1000, 0x0C00_0100, table.len());

    // Wait ~1.05 s for GD-ROM spin-up via TMU0, then issue CD_READ for frame 45_150.
    program.listen(0xA000_0000 - 0x600 + 0x200);
    program.store(&[(0xFFD8_000C, 13_200_000), (0xFFD8_0008, 13_200_000)]);
    program.store16(&[(0xFFD8_0010, 0x20), (0xFFD0_0004, 0xF000)]);
    program
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[0x2100, SLEEP, NOP]);

    let write_reg = |p: &mut Program, reg: u32, val: u32| {
        p.set(0, val).set(1, DRIVE + reg).code(&[0x2100]);
    };
    let wait_status = |p: &mut Program, wanted: u16| {
        p.set(1, DRIVE + 0x18)
            .code(&[0x6010, 0xC988, 0x8800 | wanted, 0x8BFB]);
    };
    let send_pkt = |p: &mut Program, bytes: [u8; 12]| {
        write_reg(p, 0x9C, 0xA0);
        wait_status(p, 8);
        p.set(1, DRIVE + 0x80);
        for pair in bytes.chunks_exact(2) {
            let word = u16::from_le_bytes([pair[0], pair[1]]);
            p.set(0, word.into()).code(&[0x2101]);
        }
    };
    send_pkt(&mut program, [0; 12]);
    wait_status(&mut program, 0);
    write_reg(&mut program, 0x84, 0);
    write_reg(&mut program, 0x90, 0x00);
    write_reg(&mut program, 0x94, 0x08);
    send_pkt(
        &mut program,
        [0x30, 0x20, 0x00, 0xB0, 0x5E, 0, 0, 0, 0, 0, 1, 0],
    );
    program.halt();
    assert!(program.at < 0x200);
    program.at = 0x200;
    program.set(0, 0).set(1, 0xFFD8_0004).code(&[0x2100]);
    program
        .set(1, 0xFFD8_0010)
        .set(0, 0x20)
        .code(&[0x6411, 0x2101, 0x002B, NOP]);
    program
}

fn make_loose_system(program: &Program, lost: bool) -> (System<Dc>, Arc<AtomicBool>) {
    let gdi = b"4\n1 0 4 2352 a 0\n2 4 0 2352 b 0\n3 45000 4 2048 c 0\n4 45008 0 2352 d 0\n";
    let base = open_gdi(gdi, |name| {
        let (frames, size) = match name {
            "a" | "b" => (4, 2352),
            "c" => (8, 2048),
            _ => (6, 2352),
        };
        let mut bytes = Vec::new();
        for frame in 0..frames {
            let mut sector = vec![name.as_bytes()[0] + frame; size];
            if name == "a" {
                sector[15] = 1;
            }
            bytes.extend(sector);
        }
        Some(bytes)
    })
    .unwrap();
    let lost_flag = Arc::new(AtomicBool::new(lost));
    let source = LooseDisc {
        disc: base.clone(),
        lost: Arc::clone(&lost_flag),
    };
    let layout = Arc::clone(base.layout().unwrap());
    let disc = CdMedia::with_layout(base.tracks().into(), layout)
        .unwrap()
        .with_frame_source(Arc::new(source))
        .unwrap();
    let setup = Setup {
        discs: DiscSet::new(vec![disc].into()).unwrap(),
        ..program.setup(ConsoleProfile::default())
    };
    let mut sys = Dc::power_on(setup, NonZeroU64::MIN).unwrap();
    sys.dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
        .unwrap();
    sys.dc_set_vmu(VMU_PATH_0_1, VmuMount::Formatted).unwrap();
    (sys, lost_flag)
}

#[test]
fn fault_prefix_rolls_back_tentative_aux_and_resume_matches_uninterrupted() {
    let program = build_maple_then_disc_read_program();
    let target = Time::dc(Machine::normalize((SECOND * 11) / 10));

    let (mut whole, _) = make_loose_system(&program, false);
    let mut whole_slot = whole.slot();
    let mut whole_aux = CaptureAux::default();
    assert_eq!(
        whole.run_dc_with_aux(&mut Play, target, &mut whole_slot, &mut (), &mut whole_aux),
        RunOutcome::Reached(target)
    );
    let mut whole_axa = Vec::new();
    assert!(whole_aux.audio.drain_ordered(|batch| {
        whole_axa.push((batch.path, batch.first, batch.digest().unwrap()));
    }));
    let whole_aux1 = whole_aux.screens.last().unwrap().1;
    let whole_hash = state_hash(&mut whole);

    let (mut faulting, lost) = make_loose_system(&program, true);
    let mut slot = faulting.slot();
    let mut aux = CaptureAux::default();
    let RunOutcome::MediaFault { cut: cut1, .. } =
        faulting.run_dc_with_aux(&mut Play, target, &mut slot, &mut (), &mut aux)
    else {
        panic!("expected media fault");
    };
    assert!(cut1.edge > SECOND && cut1.edge < target.edge);
    assert_eq!(aux.screen_calls, 1);

    // Repeating while still faulting makes zero progress and must publish no auxiliary output.
    let mut zero_aux = CaptureAux::default();
    let RunOutcome::MediaFault { cut: cut2, .. } =
        faulting.run_dc_with_aux(&mut Play, target, &mut slot, &mut (), &mut zero_aux)
    else {
        panic!("expected repeated media fault");
    };
    assert_eq!(cut2, cut1);
    assert_eq!(zero_aux.screen_calls, 0);
    assert!(zero_aux.audio.is_empty());

    // Restore disc readability and resume to `target`: aux audio, screen and hash must match uninterrupted.
    lost.store(false, Ordering::Relaxed);
    assert_eq!(
        faulting.run_dc_with_aux(&mut Play, target, &mut slot, &mut (), &mut aux),
        RunOutcome::Reached(target)
    );
    let mut resumed_axa = Vec::new();
    assert!(aux.audio.drain_ordered(|batch| {
        resumed_axa.push((batch.path, batch.first, batch.digest().unwrap()));
    }));
    assert_eq!(resumed_axa, whole_axa);
    assert_eq!(aux.screens.last().unwrap().1, whole_aux1);
    assert_eq!(state_hash(&mut faulting), whole_hash);
}

fn build_reset_setup_table() -> Vec<u32> {
    let ft1 = FunctionSet::STORAGE.to_wire();
    let ft3 = FunctionSet::TIMER.to_wire();
    let vmu = Address::socket(0, 0);
    let host = Address::host(0);
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[0] = 0xFF;

    let mut table = Vec::new();
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2000,
        header_word(Command::DeviceRequest, vmu, host, 0),
        &[],
    );
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2100,
        header_word(Command::BlockWrite, vmu, host, 50),
        &lcd_words(&bitmap),
    );
    let mut phase0 = vec![ft1, location(0, 0, 5)];
    phase0.extend([0x1234_5678_u32; 32]);
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2200,
        header_word(Command::BlockWrite, vmu, host, 34),
        &phase0,
    );
    push_frame(
        &mut table,
        true,
        0,
        0x0C00_2240,
        header_word(Command::SetCondition, vmu, host, 2),
        &[ft3, u32::from_le_bytes([200, 100, 0, 0])],
    );
    table
}

#[test]
fn maple_port_reset_clears_vmu_lcd_and_buzzer() {
    let mut plugged_table = build_reset_setup_table();
    let last_idx = plugged_table.len() - 5;
    plugged_table[last_idx] &= !0x8000_0000;
    plugged_table.push(0x8000_0300); // Pattern 3 (Reset) on port 0, last entry.

    let mut machine = maple_table_program(&plugged_table).machine();
    machine.set_controller(0, Some(ControllerCondition::idle()));
    machine.set_vmu(0, 0, VmuMount::Formatted).unwrap();
    let end = Machine::normalize(SECOND / 100);
    run(&mut machine, end);
    let reset_vmu = machine.vmu(0, 0).unwrap();
    assert!(!reset_vmu.buzzer_active());
    assert_eq!(reset_vmu.icons(), 0);
    assert!(
        reset_vmu
            .screen(VMU_PATH_0_1)
            .pixels
            .iter()
            .all(|&dot| dot == 0)
    );
    assert_eq!(machine.now(), Time::dc(end));
    assert!(DcTimebase.is_live(Time::dc(CORE)));
}

#[test]
fn unplugged_controller_blocks_port_reset_from_reaching_vmu() {
    let setup_table = build_reset_setup_table();
    let reset_table = [0x8000_0300_u32];
    let mut program = Program::new();
    program.data(0x1000, &setup_table);
    program.data(0x1800, &reset_table);
    append_copy_and_maple(&mut program, 0x1000, 0x0C00_0100, setup_table.len());
    program.listen(0xA000_0000 - 0x600 + 0x200);
    program.store(&[(0xFFD8_000C, 75_000), (0xFFD8_0008, 75_000)]);
    program.store16(&[(0xFFD8_0010, 0x20), (0xFFD0_0004, 0xF000)]);
    program
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[0x2100, SLEEP, NOP]);
    append_copy_and_maple(&mut program, 0x1800, 0x0C00_0400, reset_table.len());
    program.halt();
    program.at = 0x200;
    program.set(0, 0).set(1, 0xFFD8_0004).code(&[0x2100]);
    program
        .set(1, 0xFFD8_0010)
        .set(0, 0x20)
        .code(&[0x6411, 0x2101, 0x002B, NOP]);

    let mut sys = Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    sys.dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
        .unwrap();
    sys.dc_set_vmu(VMU_PATH_0_1, VmuMount::Formatted).unwrap();
    let mut slot = sys.slot();
    let mid = Time::dc(Machine::normalize(SECOND / 200));
    let done = Time::dc(Machine::normalize(SECOND / 80));
    assert_eq!(
        sys.run_dc_with_output(&mut Play, mid, &mut slot, &mut ()),
        RunOutcome::Reached(mid)
    );
    let before_digest = sys
        .machine()
        .vmu(0, 0)
        .unwrap()
        .screen(VMU_PATH_0_1)
        .digest();
    assert!(sys.machine().vmu(0, 0).unwrap().buzzer_active());
    assert_eq!(sys.machine().vmu(0, 0).unwrap().icons(), ICON_FLASH);

    // Unplug controller before the scheduled Pattern::Reset, then reconnect afterwards.
    sys.dc_set_controller(DevicePath::port(0), None).unwrap();
    assert_eq!(
        sys.run_dc_with_output(&mut Play, done, &mut slot, &mut ()),
        RunOutcome::Reached(done)
    );
    sys.dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
        .unwrap();
    let after = sys.machine().vmu(0, 0).unwrap();
    assert!(after.buzzer_active());
    assert_eq!(after.icons(), ICON_FLASH);
    assert_eq!(after.screen(VMU_PATH_0_1).digest(), before_digest);
}

#[test]
fn truncated_maple_dma_descriptors_do_not_consume_untransmitted_bytes() {
    let ft1 = FunctionSet::STORAGE.to_wire();
    let ft2 = FunctionSet::LCD.to_wire();
    let vmu = Address::socket(0, 0);
    let host = Address::host(0);
    let block_num: u16 = 20;

    let mut table = Vec::new();
    // 1. Valid DeviceRequest so the VMU enters Running mode.
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2000,
        header_word(Command::DeviceRequest, vmu, host, 0),
        &[],
    );
    // 2. Truncated FT1 BlockWrite: descriptor sends only 2 payload words, header claims 34.
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2100,
        header_word(Command::BlockWrite, vmu, host, 34),
        &[ft1, location(0, 0, block_num)],
    );
    // 3. Truncated FT2 BlockWrite: descriptor sends only 2 payload words, header claims 50.
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2200,
        header_word(Command::BlockWrite, vmu, host, 50),
        &[ft2, 0],
    );
    // 4. Overlong FT1 BlockWrite: descriptor sends 34 payload words, header claims only 2.
    let mut overlong = vec![ft1, location(0, 0, block_num)];
    overlong.extend([0xA5A5_5A5A_u32; 32]);
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2280,
        header_word(Command::BlockWrite, vmu, host, 2),
        &overlong,
    );
    // 5. Command 13 GetLastError must report ERR_PHASE because no valid write opened.
    push_frame(
        &mut table,
        true,
        0,
        0x0C00_2300,
        header_word(Command::GetLastError, vmu, host, 2),
        &[ft1, location(0, 4, block_num)],
    );

    let mut machine = maple_table_program(&table).machine();
    machine.set_controller(0, Some(ControllerCondition::idle()));
    machine.set_vmu(0, 0, VmuMount::Formatted).unwrap();
    run(&mut machine, SECOND / 100);
    assert!(maple_done(&machine));

    assert_eq!(word(&machine, 0x2000).to_le_bytes(), [5, 0x00, 0x01, 28]);
    assert_eq!(word(&machine, 0x2100), u32::MAX);
    assert_eq!(word(&machine, 0x2200), u32::MAX);
    assert_eq!(word(&machine, 0x2280), u32::MAX);
    assert_eq!(word(&machine, 0x2300).to_le_bytes(), [0xFB, 0x00, 0x01, 1]);
    assert_eq!(word(&machine, 0x2304).to_le_bytes(), [0, 0, 0, ERR_PHASE]);

    let start = usize::from(block_num) * BLOCK_BYTES;
    assert!(
        machine.vmu_flash(0, 0).unwrap()[start..start + BLOCK_BYTES]
            .iter()
            .all(|&byte| byte == 0)
    );
    let unit = machine.vmu(0, 0).unwrap();
    assert_eq!(unit.icons(), 0);
    assert!(unit.lcd_raw().iter().all(|&byte| byte == 0));
}

#[test]
fn system_soft_reset_preserves_attached_vmus_and_calendars() {
    let ft3 = FunctionSet::TIMER.to_wire();
    let vmu_addr = Address::socket(0, 0);
    let host = Address::host(0);
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[0] = 0xCC;
    let mut table = build_lcd_buzzer_table(&bitmap, u32::from_le_bytes([180, 90, 0, 0]));
    // Clear the last bit on the previous entry and append an FT3 calendar write (2007-08-09 12:34:56).
    let last_idx = table.len() - 5;
    table[last_idx] &= !0x8000_0000;
    push_frame(
        &mut table,
        true,
        0,
        0x0C00_22C0,
        header_word(Command::BlockWrite, vmu_addr, host, 4),
        &[
            ft3,
            0,
            u32::from_le_bytes([0xD7, 0x07, 8, 9]),
            u32::from_le_bytes([12, 34, 56, 0]),
        ],
    );

    let mut program = Program::new();
    program.data(0x1000, &table);
    // If RAM + 0x500 != 0 (second boot after SB_SFRES), stamp 0xDEAD_BEEF at RAM + 0x504 and halt.
    program
        .set(1, RAM + 0x500)
        // mov.l @r1,r0; tst r0,r0; bt +5 (skips 6 insns: store 3 + halt 3)
        .code(&[0x6012, 0x2008, 0x8905])
        .store(&[(RAM + 0x504, 0xDEAD_BEEF)])
        .halt()
        .store(&[(RAM + 0x500, 1)]);
    append_copy_and_maple(&mut program, 0x1000, 0x0C00_0100, table.len());
    // Wait until SB_MDST clears, then trigger system soft reset via SB_SFRES.
    program
        .set(1, MAPLE + 0x18)
        // mov.l @r1,r0; tst r0,r0; bf -4
        .code(&[0x6012, 0x2008, 0x8BFC])
        .store(&[(SB_BASE + SB_SFRES, SFRES_KEY)])
        .halt();

    let mut sys = Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
    sys.dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
        .unwrap();
    sys.dc_insert_vmu(VMU_PATH_0_1, UNIT_A, VmuMount::Formatted)
        .unwrap();
    let mut slot = sys.slot();
    let mut aux = CaptureAux::default();
    let target = Time::dc(Machine::normalize(SECOND / 100));
    assert_eq!(
        sys.run_dc_with_aux(&mut Play, target, &mut slot, &mut (), &mut aux),
        RunOutcome::Reached(target)
    );
    assert_eq!(word(sys.machine(), 0x500), 1);
    assert_eq!(word(sys.machine(), 0x504), 0xDEAD_BEEF);
    let vmu = sys.machine().vmu(0, 0).unwrap();
    assert!(vmu.buzzer_active());
    assert_eq!(vmu.lcd_raw()[0], 0xCC);
    assert_eq!(
        vmu.calendar(),
        CivilTime::from_civil(&Civil {
            year: 2007,
            month: 8,
            day: 9,
            weekday: 0,
            hour: 12,
            minute: 34,
            second: 56,
        })
        .unwrap()
    );
    assert_eq!(sys.machine().vmu_unit(0, 0), Some(UNIT_A));
    assert_eq!(aux.screens.len(), 1);
    assert!(!aux.audio.is_empty());

    // State file round-trip after soft reset must validate cleanly.
    let (bytes, chunks) = save_file_bytes(&sys);
    let mut scratch = sys.state_scratch();
    let mut dir = Directory::try_new(chunks).unwrap();
    sys.dc_load_file(&bytes, &mut scratch, &mut dir).unwrap();
}
