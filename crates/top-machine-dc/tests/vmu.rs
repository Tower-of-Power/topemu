// SPDX-License-Identifier: MPL-2.0
//! End-to-end Dreamcast Maple expansion sockets and protocol-level VMU
//! integration tests (`MPL-05`, `MPL-06`, `MPL-07`, `ADR-0078`).
mod common;

use core::num::NonZeroU64;

use common::{CORE, MAPLE, Program, RAM, SECOND, run, word};
use top_bus::DevicePath;
use top_bus::av::{
    AuxAudioBatch, AuxAudioBuffer, AuxPart, AuxScreenRef, AuxSink, FrameSink, PcmBatch, PixelCode,
    Span,
};
use top_core::{Play, RunOutcome, System};
use top_dc::ConsoleProfile;
use top_holly::sb::normal;
use top_machine_dc::{
    ControllerCondition, Dc, DcExt, HostError, Machine, VMU_FLASH_LEN, Vmu, VmuButtons, VmuError,
    VmuMount,
};
use top_maple::frame::{Address, Command, Header};
use top_maple::function::FunctionSet;
use top_maple::vmu::{AUDIO_RATE, BLOCK_BYTES, ICON_FLASH, LCD_BYTES, PHASE_BYTES};
use top_state::file::Directory;
use top_time::{DcTimebase, Time};

const VMU_PATH_0_1: DevicePath = DevicePath {
    port: 0,
    sockets: [1, 0, 0],
};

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

/// Builds a boot ROM that copies `table` from ROM offset `0x1000` into main RAM
/// at `0x0C00_0100`, triggers a Maple DMA transfer, and sleeps.
fn maple_table_program(table: &[u32]) -> Program {
    let mut program = Program::new();
    program.data(0x1000, table);
    program
        .set(1, 0xA000_1000)
        .set(2, RAM + 0x100)
        .set(3, u32::try_from(table.len()).unwrap())
        // mov.l @r1+,r0; mov.l r0,@r2; add #4,r2; dt r3; bf -6
        .code(&[0x6016, 0x2202, 0x7204, 0x4310, 0x8BFA])
        .store(&[
            (MAPLE + 0x8C, 0x6155_007F),
            (MAPLE + 0x04, 0x0C00_0100),
            (MAPLE + 0x14, 1),
            (MAPLE + 0x18, 1),
        ])
        .halt();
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

    fn raster_span(&mut self, _: u64, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.console_pcm.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct CaptureAux {
    screen_calls: usize,
    screens: Vec<(DevicePath, u64, u32, Vec<u8>)>,
    audio: AuxAudioBuffer,
}

impl AuxSink for CaptureAux {
    fn wants_aux_screens(&self) -> bool {
        true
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
        .dc_set_vmu(VMU_PATH_0_1, VmuMount::Formatted)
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
        beeping_sys.dc_set_vmu_buttons(
            DevicePath {
                port: 0,
                sockets: [2, 0, 0]
            },
            VmuButtons::IDLE
        ),
        Err(HostError::Path)
    );
}

fn build_mid_write_buzzer_table() -> Vec<u32> {
    let ft1 = FunctionSet::STORAGE.to_wire();
    let ft3 = FunctionSet::TIMER.to_wire();
    let vmu = Address::socket(0, 0);
    let host = Address::host(0);
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[3] = 0xF0;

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
    let mut phase0 = vec![ft1, location(0, 0, 12)];
    phase0.extend((0..32u32).map(|word| 0x1122_0000 | word));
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
        &[ft3, u32::from_le_bytes([180, 90, 0, 0])],
    );
    table
}

fn save_file_bytes(system: &System<Dc>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (bound, chunks) = system.dc_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0u8; bound];
    let len = system.dc_save_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(len);
    (bytes, chunks)
}

#[test]
fn split_run_and_savestate_file_round_trip_preserve_vmu_state_and_digests() {
    let program = maple_table_program(&build_mid_write_buzzer_table());
    let mid = Time::dc(Machine::normalize(SECOND / 200));
    let end = Time::dc(Machine::normalize(SECOND / 80));

    let make_system = || {
        let mut sys =
            Dc::power_on(program.setup(ConsoleProfile::default()), NonZeroU64::MIN).unwrap();
        sys.dc_set_controller(DevicePath::port(0), Some(ControllerCondition::idle()))
            .unwrap();
        sys.dc_set_vmu(VMU_PATH_0_1, VmuMount::Formatted).unwrap();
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
    let (mut scratch, mut cache) = straight.hash_tools();
    let straight_hash = straight.state_hash(&mut scratch, &mut cache).unwrap();
    let mut straight_axa = Vec::new();
    assert!(straight_aux.audio.drain_ordered(|batch| {
        straight_axa.push((batch.path, batch.first, batch.digest().unwrap()));
    }));
    let straight_aux1 = straight_aux.screens.last().unwrap().1;
    assert_eq!(
        straight.machine().vmu(0, 0).unwrap().icons() & ICON_FLASH,
        ICON_FLASH
    );

    let mut first = make_system();
    let mut first_slot = first.slot();
    let mut split_aux = CaptureAux::default();
    assert_eq!(
        first.run_dc_with_aux(&mut Play, mid, &mut first_slot, &mut (), &mut split_aux),
        RunOutcome::Reached(mid)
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
    let (mut r_scratch, mut r_cache) = restored.hash_tools();
    assert_eq!(
        restored.state_hash(&mut r_scratch, &mut r_cache).unwrap(),
        straight_hash
    );

    let mut split_axa = Vec::new();
    assert!(split_aux.audio.drain_ordered(|batch| {
        split_axa.push((batch.path, batch.first, batch.digest().unwrap()));
    }));
    assert_eq!(split_axa, straight_axa);
    assert_eq!(split_aux.screens.last().unwrap().1, straight_aux1);
}

#[test]
fn maple_port_reset_clears_vmu_lcd_and_buzzer() {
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
    push_frame(
        &mut table,
        false,
        0,
        0x0C00_2200,
        header_word(Command::SetCondition, vmu, host, 2),
        &[ft3, u32::from_le_bytes([200, 100, 0, 0])],
    );
    // Pattern 3 (Reset) on port 0, last entry.
    table.push(0x8000_0300);

    let mut machine = maple_table_program(&table).machine();
    machine.set_controller(0, Some(ControllerCondition::idle()));
    machine.set_vmu(0, 0, VmuMount::Formatted).unwrap();
    let end = Machine::normalize(SECOND / 100);
    run(&mut machine, end);
    let reset_vmu = machine.vmu(0, 0).unwrap();
    assert!(!reset_vmu.buzzer_active());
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
