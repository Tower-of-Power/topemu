// SPDX-License-Identifier: MPL-2.0
//! Wave RAM geometry tests for Dreamcast (2 MiB) and NAOMI / NAOMI 2 (8 MiB).
//!
//! Covers ARM7DI address decode and bus access, SH-4 host access and
//! mirroring, AICA internal DMA (`DMEA`/`DRGA`/`DLG`), voice sample fetch
//! (PCM16, PCM8, ADPCM, ADPCM stream), DSP ring buffer and table accesses,
//! and shared reset/inhibit/FIQ/pending-bank behaviour per
//! `docs/research/naomi/plan.md` §2.3 & §5 M0.

use top_aica::common::{
    ARM_CLEAR, ARM_ENABLE, ARM_LEVEL, ARM_PENDING, ARM_REQUEST, ARM_RESET, ARM_RESET_PENDING,
    DMA_LENGTH, DMA_MEMORY_HIGH, DMA_MEMORY_LOW, DMA_REGISTER, MAIN_ENABLE, MAIN_PENDING,
    MAIN_RESET_PENDING, MASTER, MASTER_MEM8MB, RING_BUFFER,
};
use top_aica::dma::{DMA_CLEAR, DMA_TO_MEMORY};
use top_aica::dsp::Dsp;
use top_aica::play::{Adpcm, Playback};
use top_aica::slot::SlotRegs;
use top_aica::{
    ARM_REGISTER_BASE, ArmTarget, Chip, DmaRequest, Effect, Interrupt, NAOMI_SOUND_RAM_LEN,
    SOUND_RAM_LEN, Side, WAVE_RAM_APERTURE, WaveRamGeometry,
};

const EXECUTE: u16 = 1 << 15;
const KEY_ON: u16 = 1 << 14;
const LOOP: u16 = 1 << 9;
const PCM8: u16 = 1 << 7;
const ADPCM: u16 = 2 << 7;
const STREAM: u16 = 3 << 7;
const FILTER_OFF: u16 = 1 << 5;
const WRITE_OUTPUT: u16 = 1 << 12;
const MEMORY_READ: u16 = 1 << 13;
const MEMORY_WRITE: u16 = 1 << 14;
const TABLE: u16 = 1 << 15;
const LINEAR: u16 = 1 << 15;
const INPUT_TIMES: [u16; 4] = [0, (1 << 15) | (1 << 13), 1 << 1, 0];
const HALF: u16 = 0x4000;

fn slot_at(mode: u16, address: u32, loop_start: u16, loop_end: u16) -> SlotRegs {
    let mut slot = SlotRegs::cleared();
    let high = u16::try_from((address >> 16) & 0x7F).unwrap_or_default();
    let low = u16::try_from(address & 0xFFFF).unwrap_or_default();
    slot.raw[0] = mode | high;
    slot.raw[1] = low;
    slot.raw[2] = loop_start;
    slot.raw[3] = loop_end;
    slot
}

fn write_le16(memory: &mut [u8], address: u32, value: i16) {
    let at = address as usize;
    memory[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_le32(memory: &mut [u8], address: u32, value: u32) {
    let at = address as usize;
    memory[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn read_le32(memory: &[u8], address: u32) -> u32 {
    let at = address as usize;
    u32::from_le_bytes([memory[at], memory[at + 1], memory[at + 2], memory[at + 3]])
}

fn set_dsp_step(dsp: &mut Dsp, step: u32, words: [u16; 4]) {
    for (offset, word) in (0x3400 + step * 16..).step_by(4).zip(words) {
        dsp.write(offset, word);
    }
}

fn set_chip_dsp_step(chip: &mut Chip, step: u32, words: [u16; 4], memory: &[u8]) {
    for (offset, word) in (0x3400 + step * 16..).step_by(4).zip(words) {
        chip.write_with(Side::Main, offset, word, WaveRamGeometry::NAOMI, memory);
    }
}

fn program_dma(
    chip: &mut Chip,
    memory_address: u32,
    register_word: u16,
    length_word: u16,
    geometry: WaveRamGeometry,
    memory: &[u8],
) -> Effect {
    let high = u16::try_from(((memory_address >> 16) & 0x7F) << 9).unwrap_or_default();
    let low = u16::try_from(memory_address & 0xFFFC).unwrap_or_default();
    chip.write_with(Side::Main, DMA_MEMORY_HIGH, high, geometry, memory);
    chip.write_with(Side::Main, DMA_MEMORY_LOW, low, geometry, memory);
    chip.write_with(Side::Main, DMA_REGISTER, register_word, geometry, memory);
    chip.write_with(Side::Main, DMA_LENGTH, length_word | 1, geometry, memory)
}

#[test]
fn geometry_constants_defaults_and_host_decode() {
    assert_eq!(WaveRamGeometry::default(), WaveRamGeometry::DREAMCAST);
    assert_eq!(SOUND_RAM_LEN, 0x0020_0000);
    assert_eq!(NAOMI_SOUND_RAM_LEN, 0x0080_0000);
    assert_eq!(WAVE_RAM_APERTURE, 0x0080_0000);
    assert_eq!(WaveRamGeometry::DREAMCAST.bytes(), 0x0020_0000);
    assert_eq!(WaveRamGeometry::DREAMCAST.mask(), 0x001F_FFFF);
    assert_eq!(WaveRamGeometry::NAOMI.bytes(), 0x0080_0000);
    assert_eq!(WaveRamGeometry::NAOMI.mask(), 0x007F_FFFF);
    assert_eq!(
        WaveRamGeometry::from_bytes(0x0020_0000),
        Some(WaveRamGeometry::DREAMCAST)
    );
    assert_eq!(
        WaveRamGeometry::from_bytes(0x0080_0000),
        Some(WaveRamGeometry::NAOMI)
    );
    assert_eq!(WaveRamGeometry::from_bytes(0x0040_0000), None);

    // Dreamcast host decode: strict stops at 2 MiB, mirrored folds across 8 MiB.
    assert_eq!(
        WaveRamGeometry::DREAMCAST.decode_host_strict(0x001F_FFFF),
        Some(0x001F_FFFF)
    );
    assert_eq!(
        WaveRamGeometry::DREAMCAST.decode_host_strict(0x0020_0000),
        None
    );
    assert_eq!(
        WaveRamGeometry::DREAMCAST.decode_host_mirrored(0x0020_0000),
        Some(0)
    );
    assert_eq!(
        WaveRamGeometry::DREAMCAST.decode_host_mirrored(0x007F_FFFF),
        Some(0x001F_FFFF)
    );
    assert_eq!(
        WaveRamGeometry::DREAMCAST.decode_host_mirrored(0x0080_0000),
        None
    );

    // NAOMI host decode: full 8 MiB without aliasing, none past 8 MiB.
    assert_eq!(
        WaveRamGeometry::NAOMI.decode_host_strict(0x0020_0000),
        Some(0x0020_0000)
    );
    assert_eq!(
        WaveRamGeometry::NAOMI.decode_host_strict(0x007F_FFFF),
        Some(0x007F_FFFF)
    );
    assert_eq!(WaveRamGeometry::NAOMI.decode_host_strict(0x0080_0000), None);
    assert_eq!(
        WaveRamGeometry::NAOMI.decode_host_mirrored(0x0020_0000),
        Some(0x0020_0000)
    );
    assert_eq!(
        WaveRamGeometry::NAOMI.decode_host_mirrored(0x007F_FFFF),
        Some(0x007F_FFFF)
    );
    assert_eq!(
        WaveRamGeometry::NAOMI.decode_host_mirrored(0x0080_0000),
        None
    );
}

#[test]
fn arm_target_decode_distinguishes_dreamcast_2mib_and_naomi_8mib() {
    for address in [
        0x0000_0000,
        0x001F_FFFF,
        0x0020_0000,
        0x0020_0004,
        0x0055_AA03,
        0x007F_FFFE,
        0x007F_FFFF,
        ARM_REGISTER_BASE,
        ARM_REGISTER_BASE + 0x2D00,
        ARM_REGISTER_BASE + 0x7FFF,
        ARM_REGISTER_BASE + 0x8000,
        0x0100_0000,
        0x0120_0004,
        0x017F_FFFF,
        0x0180_2D00,
    ] {
        assert_eq!(
            ArmTarget::of(address),
            ArmTarget::of_with(address, WaveRamGeometry::DREAMCAST),
            "default decode must match Dreamcast at {address:08X}"
        );
    }

    // Dreamcast folds 2 MiB..8 MiB back into 0..2 MiB.
    assert_eq!(ArmTarget::of(0x0020_0000), ArmTarget::Memory(0x0000_0000));
    assert_eq!(ArmTarget::of(0x007F_FFFE), ArmTarget::Memory(0x001F_FFFE));
    assert_eq!(ArmTarget::of(0x007F_FFFF), ArmTarget::Memory(0x001F_FFFF));

    // NAOMI reaches the full 8 MiB cleanly with zero aliasing back into 0..2 MiB.
    for (address, expected) in [
        (0x0000_0000, ArmTarget::Memory(0x0000_0000)),
        (0x001F_FFFF, ArmTarget::Memory(0x001F_FFFF)),
        (0x0020_0000, ArmTarget::Memory(0x0020_0000)),
        (0x0020_0004, ArmTarget::Memory(0x0020_0004)),
        (0x0055_AA03, ArmTarget::Memory(0x0055_AA03)),
        (0x007F_FFFE, ArmTarget::Memory(0x007F_FFFE)),
        (0x007F_FFFF, ArmTarget::Memory(0x007F_FFFF)),
        (0x0080_0000, ArmTarget::Register(0x0000)),
        (0x0080_2D00, ArmTarget::Register(ARM_REQUEST)),
        (0x0080_7FFF, ArmTarget::Register(0x7FFF)),
        (0x0080_8000, ArmTarget::Open),
        // 16 MiB address map repeats cleanly.
        (0x0100_0000, ArmTarget::Memory(0x0000_0000)),
        (0x0120_0004, ArmTarget::Memory(0x0020_0004)),
        (0x017F_FFFF, ArmTarget::Memory(0x007F_FFFF)),
        (0x0180_2D00, ArmTarget::Register(ARM_REQUEST)),
    ] {
        assert_eq!(
            ArmTarget::of_with(address, WaveRamGeometry::NAOMI),
            expected,
            "NAOMI ARM decode at {address:08X}"
        );
    }
}

#[test]
fn arm_bus_and_host_memory_access_above_2mib_and_at_8mib_end() {
    let mut chip = Chip::RESET;
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let naomi = WaveRamGeometry::NAOMI;
    let dc = WaveRamGeometry::DREAMCAST;

    // Seed distinct words in every 2 MiB bank and at the final 4 bytes of 8 MiB.
    let bank_words = [
        (0x0000_0000, 0x1122_3344_u32),
        (0x001F_FFFC, 0x5566_7788),
        (0x0020_0000, 0x99AA_BBCC),
        (0x0040_0000, 0xDDEE_FF01),
        (0x0060_0000, 0x2345_6789),
        (0x007F_FFFC, 0xCAFE_BABE),
    ];
    for (offset, word) in bank_words {
        chip.write_memory_u32(Side::Main, offset, word, naomi, &mut memory[..]);
    }

    // Verify zero aliasing into 0..2 MiB from both SH-4 (Main) and ARM7DI.
    for (offset, word) in bank_words {
        assert_eq!(
            chip.read_memory_u32(Side::Main, offset, naomi, &memory),
            word,
            "Main read at {offset:08X}"
        );
        assert_eq!(
            chip.read_arm_word(offset, naomi, &memory),
            word,
            "ARM read at {offset:08X}"
        );
    }
    assert_eq!(
        chip.read_memory_u16(Side::Main, 0x007F_FFFE, naomi, &memory),
        0xCAFE
    );
    assert_eq!(chip.peek_arm_byte(0x007F_FFFE, naomi, &memory), 0xFE);
    assert_eq!(chip.peek_arm_byte(0x007F_FFFF, naomi, &memory), 0xCA);

    // ARM byte and word writes above 2 MiB and at the final byte do not alias low RAM.
    assert_eq!(
        chip.write_arm_bus_byte(0x0020_0000, 0x5A, naomi, &mut memory[..]),
        Effect::None
    );
    assert_eq!(
        chip.write_arm_bus_byte(0x007F_FFFF, 0xA5, naomi, &mut memory[..]),
        Effect::None
    );
    assert_eq!(memory[0x0000_0000], 0x44);
    assert_eq!(memory[0x001F_FFFF], 0x55);
    assert_eq!(
        chip.read_memory_byte(Side::Main, 0x0020_0000, naomi, &memory),
        0x5A
    );
    assert_eq!(
        chip.read_memory_byte(Side::Main, 0x007F_FFFF, naomi, &memory),
        0xA5
    );

    // Clean wrap at 8 MiB on host u16/u32 and byte accesses.
    assert_eq!(
        chip.read_memory_u16(Side::Main, 0x007F_FFFF, naomi, &memory),
        u16::from_le_bytes([0xA5, 0x44])
    );
    assert_eq!(
        chip.read_memory_u32(Side::Main, 0x0080_0000, naomi, &memory),
        0x1122_3344
    );

    // Under Dreamcast geometry, the same 8 MiB buffer folds strictly at 2 MiB.
    assert_eq!(
        chip.read_memory_u32(Side::Main, 0x0020_0000, dc, &memory),
        0x1122_3344
    );
    assert_eq!(chip.read_arm_word(0x007F_FFFC, dc, &memory), 0x5566_7788);
    chip.write_memory_byte(Side::Main, 0x0020_0001, 0xEE, dc, &mut memory[..]);
    assert_eq!(memory[0x0000_0001], 0xEE);
    assert_eq!(memory[0x0020_0001], 0xBB);
}

#[test]
fn internal_dma_reads_and_writes_above_2mib_and_wraps_at_8mib() {
    let mut chip = Chip::RESET;
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let naomi = WaveRamGeometry::NAOMI;
    let dc = WaveRamGeometry::DREAMCAST;

    // Distinct data at 0x00_0000, 0x1F_FFFC, 0x20_0000, 0x7F_FFFC.
    write_le32(&mut memory, 0x0000_0000, 0x0000_1111);
    write_le32(&mut memory, 0x0000_0004, 0x0000_2222);
    write_le32(&mut memory, 0x001F_FFFC, 0x0000_3333);
    write_le32(&mut memory, 0x0020_0000, 0x0000_4444);
    write_le32(&mut memory, 0x0020_0004, 0x0000_5555);
    write_le32(&mut memory, 0x007F_FFFC, 0x0000_6666);

    // DMA from wave RAM above 2 MiB (0x20_0000) into slot 1 registers (0x84, 0x88).
    let effect = program_dma(&mut chip, 0x0020_0000, 0x0084, 8, naomi, &memory);
    assert_eq!(effect, Effect::StartDma);
    let req = chip.common.dma_request();
    assert_eq!(
        req,
        DmaRequest {
            memory_address: 0x0020_0000,
            register_offset: 0x0084,
            length: 8,
            to_memory: false,
            clear: false,
        }
    );
    assert!(!req.reachable_without_wrap(dc));
    assert!(req.reachable_without_wrap(naomi));
    assert_eq!(req.start_address(dc), 0x0000_0000);
    assert_eq!(req.start_address(naomi), 0x0020_0000);

    chip.run_dma(naomi, &mut memory[..]);
    assert_eq!(chip.read(Side::Main, 0x0084), 0x4444);
    assert_eq!(chip.read(Side::Main, 0x0088), 0x5555);
    assert_ne!(chip.common.main_pending & Interrupt::DmaEnd.mask(), 0);
    assert_ne!(chip.common.arm_pending & Interrupt::DmaEnd.mask(), 0);

    // DMA spanning the 8 MiB wrap boundary: 0x7F_FFFC (0x6666) -> 0x00_0000 (0x1111).
    assert_eq!(
        program_dma(&mut chip, 0x007F_FFFC, 0x0084, 8, naomi, &memory),
        Effect::StartDma
    );
    let wrap_req = chip.common.dma_request();
    assert!(!wrap_req.reachable_without_wrap(naomi));
    assert_eq!(wrap_req.address_at(0, naomi), 0x007F_FFFC);
    assert_eq!(wrap_req.address_at(4, naomi), 0x0000_0000);
    chip.run_dma(naomi, &mut memory[..]);
    assert_eq!(chip.read(Side::Main, 0x0084), 0x6666);
    assert_eq!(chip.read(Side::Main, 0x0088), 0x1111);

    // Reverse DMA (registers -> wave RAM) across 8 MiB boundary writes 0x7F_FFFC and 0x00_0000.
    chip.write_with(Side::Main, 0x0104, 0xABCD, naomi, &memory);
    chip.write_with(Side::Main, 0x0108, 0xEF01, naomi, &memory);
    assert_eq!(
        program_dma(
            &mut chip,
            0x007F_FFFC,
            0x0104,
            DMA_TO_MEMORY | 8,
            naomi,
            &memory
        ),
        Effect::StartDma
    );
    chip.run_dma(naomi, &mut memory[..]);
    assert_eq!(read_le32(&memory, 0x007F_FFFC), 0x0000_ABCD);
    assert_eq!(read_le32(&memory, 0x0000_0000), 0x0000_EF01);
    assert_eq!(read_le32(&memory, 0x001F_FFFC), 0x0000_3333);
}

#[test]
fn internal_dma_clear_mode_and_dreamcast_2mib_wrap() {
    let mut chip = Chip::RESET;
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let naomi = WaveRamGeometry::NAOMI;
    let dc = WaveRamGeometry::DREAMCAST;

    write_le32(&mut memory, 0x0000_0000, 0x0000_1111);
    write_le32(&mut memory, 0x001F_FFFC, 0x0000_3333);
    write_le32(&mut memory, 0x0020_0000, 0x0000_4444);
    write_le32(&mut memory, 0x007F_FFFC, 0x0000_6666);

    // Clear DMA (DGATE = 1) at 0x7F_FFFC clears 0x7F_FFFC and wraps to clear 0x00_0000.
    assert_eq!(
        program_dma(
            &mut chip,
            0x007F_FFFC,
            DMA_CLEAR | 0x0104,
            DMA_TO_MEMORY | 8,
            naomi,
            &memory
        ),
        Effect::StartDma
    );
    chip.run_dma(naomi, &mut memory[..]);
    assert_eq!(read_le32(&memory, 0x007F_FFFC), 0);
    assert_eq!(read_le32(&memory, 0x0000_0000), 0);
    assert_eq!(read_le32(&memory, 0x001F_FFFC), 0x0000_3333);
    assert_eq!(read_le32(&memory, 0x0020_0000), 0x0000_4444);

    // Dreamcast 2 MiB DMA wraps 0x1F_FFFC + 4 to 0x00_0000 without touching 0x20_0000.
    write_le32(&mut memory, 0x0000_0000, 0x0000_7777);
    assert_eq!(
        program_dma(&mut chip, 0x001F_FFFC, 0x0184, 8, dc, &memory),
        Effect::StartDma
    );
    chip.run_dma(dc, &mut memory[..]);
    assert_eq!(chip.read(Side::Main, 0x0184), 0x3333);
    assert_eq!(chip.read(Side::Main, 0x0188), 0x7777);
}

#[test]
fn voice_fetch_pcm16_and_pcm8_across_2mib_and_8mib_boundaries() {
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let naomi = WaveRamGeometry::NAOMI;
    let dc = WaveRamGeometry::DREAMCAST;

    // Distinct PCM16 values at 0x00_0000, 0x1F_FFFE, 0x20_0000, 0x20_0002, 0x7F_FFFE.
    write_le16(&mut memory, 0x0000_0000, 0x1111);
    write_le16(&mut memory, 0x0000_0002, 0x1222);
    write_le16(&mut memory, 0x001F_FFFE, 0x2222);
    write_le16(&mut memory, 0x0020_0000, 0x3333);
    write_le16(&mut memory, 0x0020_0002, 0x4444);
    write_le16(&mut memory, 0x007F_FFFE, 0x5555);

    // Adjacent PCM16 samples crossing 2 MiB boundary: 0x1F_FFFE -> 0x20_0000 -> 0x20_0002.
    let cross_2m = slot_at(0, 0x001F_FFFE, 0, 10);
    let mut naomi_play = Playback::start_with(&cross_2m, &memory, naomi);
    assert_eq!(
        [(); 3].map(|()| naomi_play.step_with(&cross_2m, &memory, naomi)),
        [0x2222, 0x3333, 0x4444]
    );

    // Same slot under Dreamcast 2 MiB geometry folds 0x20_0000 back to 0x00_0000.
    let mut dc_play = Playback::start_with(&cross_2m, &memory, dc);
    assert_eq!(
        [(); 3].map(|()| dc_play.step_with(&cross_2m, &memory, dc)),
        [0x2222, 0x1111, 0x1222]
    );

    // PCM16 starting at the final two bytes of 8 MiB wraps cleanly to 0x00_0000.
    let end_8m = slot_at(0, 0x007F_FFFE, 0, 10);
    let mut end_play = Playback::start_with(&end_8m, &memory, naomi);
    assert_eq!(
        [(); 3].map(|()| end_play.step_with(&end_8m, &memory, naomi)),
        [0x5555, 0x1111, 0x1222]
    );

    // PCM8 at the final byte 0x7F_FFFF wraps cleanly to 0x00_0000; 0x20_0000 does not alias.
    memory[0x0000_0000] = 0x12;
    memory[0x001F_FFFF] = 0x34;
    memory[0x0020_0000] = 0x56;
    memory[0x007F_FFFF] = 0x78;
    let pcm8_2m = slot_at(PCM8, 0x001F_FFFF, 0, 10);
    let mut pcm8_naomi = Playback::start_with(&pcm8_2m, &memory, naomi);
    assert_eq!(
        [(); 2].map(|()| pcm8_naomi.step_with(&pcm8_2m, &memory, naomi)),
        [0x3400, 0x5600]
    );
    let mut pcm8_dc = Playback::start_with(&pcm8_2m, &memory, dc);
    assert_eq!(
        [(); 2].map(|()| pcm8_dc.step_with(&pcm8_2m, &memory, dc)),
        [0x3400, 0x1200]
    );

    let pcm8_8m = slot_at(PCM8, 0x007F_FFFF, 0, 10);
    let mut pcm8_end = Playback::start_with(&pcm8_8m, &memory, naomi);
    assert_eq!(
        [(); 2].map(|()| pcm8_end.step_with(&pcm8_8m, &memory, naomi)),
        [0x7800, 0x1200]
    );
}

#[test]
fn voice_fetch_adpcm_and_stream_across_2mib_and_8mib_boundaries() {
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let naomi = WaveRamGeometry::NAOMI;
    let dc = WaveRamGeometry::DREAMCAST;

    // 4-byte-aligned ADPCM at 0x7F_FFFC wraps into 0x00_0000 on nibble 8.
    memory[0x007F_FFFC..=0x007F_FFFF].copy_from_slice(&[0xC7, 0x10, 0x32, 0x54]);
    memory[0x0000_0000] = 0x98;
    memory[0x0020_0000] = 0x77;

    let mut expected = Adpcm::START;
    let want: Vec<i16> = [7, 0xC, 0, 1, 2, 3, 4, 5, 8, 9]
        .into_iter()
        .map(|code| expected.decode(code))
        .collect();

    for mode in [ADPCM, STREAM] {
        let slot = slot_at(mode, 0x007F_FFFC, 0, 20);
        let mut play = Playback::start_with(&slot, &memory, naomi);
        let got: Vec<i16> = (0..10)
            .map(|_| play.step_with(&slot, &memory, naomi))
            .collect();
        assert_eq!(got, want, "mode {mode:#x}");
    }

    // Above 2 MiB (0x20_0000): NAOMI decodes 0x77, Dreamcast aliases 0x98 at 0x00_0000.
    let high_slot = slot_at(ADPCM, 0x0020_0000, 0, 4);
    let mut naomi_dec = Adpcm::START;
    let naomi_want = [naomi_dec.decode(7), naomi_dec.decode(7)];
    let mut dc_dec = Adpcm::START;
    let dc_want = [dc_dec.decode(8), dc_dec.decode(9)];

    let mut naomi_play = Playback::start_with(&high_slot, &memory, naomi);
    assert_eq!(
        [(); 2].map(|()| naomi_play.step_with(&high_slot, &memory, naomi)),
        naomi_want
    );
    let mut dc_play = Playback::start_with(&high_slot, &memory, dc);
    assert_eq!(
        [(); 2].map(|()| dc_play.step_with(&high_slot, &memory, dc)),
        dc_want
    );
}

#[test]
fn dsp_ring_buffer_and_table_reach_8mib_and_wrap_cleanly() {
    let naomi = WaveRamGeometry::NAOMI;
    let dc = WaveRamGeometry::DREAMCAST;
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];

    // Program: step 0 scales input 0 by 0.5; step 1 writes linear sample to offset 0;
    // step 3 reads linear sample from offset 1 (table mode) into memory_values[4].
    let build_dsp = |write_offset: u16, read_offset: u16| -> Dsp {
        let mut dsp = Dsp::RESET;
        dsp.write(0x3200, write_offset);
        dsp.write(0x3204, read_offset);
        dsp.write(0x3000, HALF);
        let mut mul = INPUT_TIMES;
        mul[1] |= 0x20 << 7;
        set_dsp_step(&mut dsp, 0, mul);
        set_dsp_step(&mut dsp, 1, [0, 0, MEMORY_WRITE | TABLE, LINEAR]);
        set_dsp_step(&mut dsp, 3, [0, 0, MEMORY_READ | TABLE, LINEAR | (1 << 9)]);
        set_dsp_step(&mut dsp, 5, [0, (1 << 6) | (4 << 1), 0, 0]);
        dsp.write(0x3018, HALF);
        let mut out_mul = INPUT_TIMES;
        out_mul[1] |= 4 << 7;
        set_dsp_step(&mut dsp, 6, out_mul);
        set_dsp_step(&mut dsp, 7, [0, 0, WRITE_OUTPUT | (1 << 4), 0]);
        dsp
    };

    // RBP = 0x400 -> base 0x20_0000 (immediately above 2 MiB).
    let mut inputs = [0_i32; 16];
    inputs[0] = 0x2468 << 4;
    let mut dsp_naomi = build_dsp(0, 0);
    dsp_naomi.sample_with(&inputs, [0; 2], 0x0400, naomi, &mut memory[..]);
    assert_eq!(memory[0x0020_0000..0x0020_0002], 0x1234_i16.to_le_bytes());
    assert_eq!(memory[0x0000_0000..0x0000_0002], [0, 0]);
    assert_eq!(dsp_naomi.outputs()[0], 0x1234);

    // Same RBP = 0x400 under Dreamcast 2 MiB geometry aliases to 0x00_0000 instead.
    inputs[0] = 0x4000 << 4;
    let mut dsp_dc = build_dsp(0, 0);
    dsp_dc.sample_with(&inputs, [0; 2], 0x0400, dc, &mut memory[..]);
    assert_eq!(memory[0x0000_0000..0x0000_0002], 0x2000_i16.to_le_bytes());
    assert_eq!(memory[0x0020_0000..0x0020_0002], 0x1234_i16.to_le_bytes());

    // Final word of 8 MiB (RBP = 0xFFF -> 0x7F_F800, word offset 0x3FF -> 0x7F_FFFE)
    // and clean wrap at word offset 0x400 -> 0x00_0000.
    write_le16(&mut memory, 0x0000_0000, 0x3210);
    inputs[0] = 0x5678 << 4;
    let mut dsp_end = build_dsp(0x03FF, 0x0400);
    dsp_end.sample_with(&inputs, [0; 2], 0x0FFF, naomi, &mut memory[..]);
    assert_eq!(memory[0x007F_FFFE..=0x007F_FFFF], 0x2B3C_i16.to_le_bytes());
    assert_eq!(dsp_end.outputs()[0], 0x3210);
}

#[test]
fn dsp_ring_mode_delays_above_2mib_and_wraps_across_8mib() {
    let naomi = WaveRamGeometry::NAOMI;
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let mut dsp = Dsp::RESET;

    // Ring mode (TABLE = 0), RBL = 0 (8192 words = 16 KiB), RBP = 0xFFF (0x7F_F800).
    // Sample 0: counter = 0 -> write at offset 0x3FF -> 0x7F_F800 + 0x7FE = 0x7F_FFFE.
    // Sample 1: counter = 0x1FFF -> read at offset 0x400 -> (0x400 + 0x1FFF) & 0x1FFF = 0x3FF -> 0x7F_FFFE!
    // Sample 1 also writes offset 0x3FF at (0x3FF + 0x1FFF) & 0x1FFF = 0x3FE -> 0x7F_FFFC.
    // And with offset 0x401 on sample 0 (counter = 0): 0x7F_F800 + 0x802 = 0x80_0002 -> wraps to 0x00_0002!
    dsp.write(0x3200, 0x03FF);
    dsp.write(0x3204, 0x0400);
    dsp.write(0x3000, HALF);
    let mut mul = INPUT_TIMES;
    mul[1] |= 0x20 << 7;
    set_dsp_step(&mut dsp, 0, mul);
    set_dsp_step(&mut dsp, 1, [0, 0, MEMORY_WRITE, LINEAR]);
    set_dsp_step(&mut dsp, 3, [0, 0, MEMORY_READ, LINEAR | (1 << 9)]);
    set_dsp_step(&mut dsp, 5, [0, (1 << 6) | (4 << 1), 0, 0]);
    dsp.write(0x3018, HALF);
    let mut out_mul = INPUT_TIMES;
    out_mul[1] |= 4 << 7;
    set_dsp_step(&mut dsp, 6, out_mul);
    set_dsp_step(&mut dsp, 7, [0, 0, WRITE_OUTPUT | (1 << 4), 0]);

    // Pre-populate wrapped byte 0x00_0000 so sample 0's read at offset 0x400 wraps cleanly.
    write_le16(&mut memory, 0x0000_0000, 0x1357);

    let mut inputs = [0_i32; 16];
    inputs[0] = 0x2468 << 4;
    dsp.sample_with(&inputs, [0; 2], 0x0FFF, naomi, &mut memory[..]);
    assert_eq!(memory[0x007F_FFFE..=0x007F_FFFF], 0x1234_i16.to_le_bytes());
    assert_eq!(memory[0x001F_FFFE..=0x001F_FFFF], [0, 0]);
    assert_eq!(dsp.outputs()[0], 0x1357);

    // Next sample: counter decremented to 0x1FFF, so offset 0x400 reads back 0x7F_FFFE.
    inputs[0] = 0;
    dsp.sample_with(&inputs, [0; 2], 0x0FFF, naomi, &mut memory[..]);
    assert_eq!(dsp.outputs()[0], 0x1234);
}

#[test]
fn chip_end_to_end_8mib_voice_dsp_and_inhibits() {
    let mut chip = Chip::RESET;
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let naomi = WaveRamGeometry::NAOMI;

    // Place a looping 2-sample PCM16 voice at 0x7F_FFFE wrapping into 0x00_0000.
    write_le16(&mut memory, 0x007F_FFFE, 0x3000);
    write_le16(&mut memory, 0x0000_0000, 0x2000);
    // Put a contrasting value at 0x1F_FFFE to prove no 2 MiB aliasing occurs.
    write_le16(&mut memory, 0x001F_FFFE, -0x4000);

    // Enable MEM8MB bit 9 in MASTER alongside full master volume.
    chip.write_with(Side::Main, MASTER, MASTER_MEM8MB | 0xF, naomi, &memory);
    assert!(chip.common.memory_mode_8mib());

    // Configure slot 0 at 0x7F_FFFE, instant attack, bypassed filter, full direct send.
    for (offset, value) in [
        (0x0004, 0xFFFE),
        (0x000C, 2),
        (0x0010, 31),
        (0x0014, (0xF << 10) | (31 << 5) | 31),
        (0x0024, 0x0F00),
        (0x0028, FILTER_OFF),
        (0x0000, EXECUTE | KEY_ON | LOOP | 0x007F),
    ] {
        chip.write_with(Side::Main, offset, value, naomi, &memory);
    }
    // First sample settles the instant attack; subsequent samples alternate wrapped 0x00_0000 and 0x7F_FFFE.
    chip.sample_with([0; 2], naomi, &mut memory[..]);
    assert_eq!(
        chip.sample_with([0; 2], naomi, &mut memory[..]),
        [0x2000; 2]
    );
    assert_eq!(
        chip.sample_with([0; 2], naomi, &mut memory[..]),
        [0x3000; 2]
    );

    // DSP ring write at RBP = 0xFFF (0x7F_F800) with offset 0x3FF writes 0x7F_FFFE when open,
    // and leaves memory untouched when INHIBIT_DSP (bit 0) is set.
    chip.write_with(Side::Main, RING_BUFFER, 0x0FFF, naomi, &memory);
    chip.write_with(Side::Main, 0x3200, 0x03FF, naomi, &memory);
    set_chip_dsp_step(&mut chip, 1, [0, 0, MEMORY_WRITE | TABLE, LINEAR], &memory);
    chip.write_with(Side::Main, DMA_MEMORY_HIGH, 0x0003, naomi, &memory);
    // Drain the two already-prefetched voice samples, then confirm slots read zero.
    chip.sample_with([0; 2], naomi, &mut memory[..]);
    chip.sample_with([0; 2], naomi, &mut memory[..]);
    assert_eq!(chip.sample_with([0; 2], naomi, &mut memory[..]), [0, 0]);
    assert_eq!(
        i16::from_le_bytes([memory[0x007F_FFFE], memory[0x007F_FFFF]]),
        0x3000
    );

    // Release DSP inhibit while keeping slots inhibited: DSP writes 0 to 0x7F_FFFE.
    chip.write_with(Side::Main, DMA_MEMORY_HIGH, 0x0002, naomi, &memory);
    chip.sample_with([0; 2], naomi, &mut memory[..]);
    assert_eq!(memory[0x007F_FFFE..=0x007F_FFFF], [0, 0]);
    assert_eq!(
        i16::from_le_bytes([memory[0x001F_FFFE], memory[0x001F_FFFF]]),
        -0x4000
    );
}

#[test]
fn chip_8mib_reset_write_only_and_independent_interrupt_banks() {
    let mut chip = Chip::RESET;
    let mut memory = vec![0_u8; NAOMI_SOUND_RAM_LEN as usize];
    let naomi = WaveRamGeometry::NAOMI;

    assert_eq!(
        chip.write_with(Side::Main, ARM_RESET, 0, naomi, &memory),
        Effect::ReleaseArm
    );
    assert_eq!(
        chip.write_with(Side::Main, ARM_RESET, 1, naomi, &memory),
        Effect::HoldArm
    );

    // Main write-only blocks Main reads while allowing Main writes and ARM reads above 2 MiB.
    chip.write_with(Side::Arm, ARM_CLEAR, 0x0100, naomi, &memory);
    chip.write_memory_byte(Side::Main, 0x0065_4321, 0x9C, naomi, &mut memory[..]);
    assert_eq!(
        chip.read_memory_byte(Side::Main, 0x0065_4321, naomi, &memory),
        0
    );
    assert_eq!(chip.read_arm_byte(0x0065_4321, naomi, &memory), 0x9C);

    // Independent ARM and Main pending banks + FIQ level latch and clear.
    let sw = Interrupt::Software.mask();
    chip.write_with(Side::Arm, ARM_RESET_PENDING, 0x07FF, naomi, &memory);
    chip.write_with(Side::Main, MAIN_RESET_PENDING, 0x07FF, naomi, &memory);
    chip.write_with(Side::Arm, ARM_ENABLE, sw, naomi, &memory);
    chip.write_with(Side::Arm, ARM_LEVEL, sw, naomi, &memory);
    chip.write_with(Side::Main, MAIN_ENABLE, sw, naomi, &memory);
    chip.write_with(Side::Main, ARM_PENDING, sw, naomi, &memory);
    assert!(chip.common.arm_interrupt());
    assert!(!chip.common.main_interrupt());
    assert_eq!(chip.read(Side::Arm, ARM_REQUEST), 1);
    chip.write_with(Side::Arm, ARM_RESET_PENDING, sw, naomi, &memory);
    chip.write_with(Side::Arm, ARM_CLEAR, 1, naomi, &memory);
    assert!(!chip.common.arm_interrupt());
    chip.write_with(Side::Arm, MAIN_PENDING, sw, naomi, &memory);
    assert!(chip.common.main_interrupt());
    assert!(!chip.common.arm_interrupt());
}
