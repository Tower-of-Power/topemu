// SPDX-License-Identifier: MPL-2.0
//! Authored acceptance tests for `#722` (`F-NES-DBG4: board and APU panels`):
//!
//! - Live board bank map across merged boards + IRQ counter/reload state.
//! - Passive `A12` edge log (rendering + manual `$2006` toggles + `MMC3` IRQ
//!   clocking + `StateHash` invariance + clear/load/step-back).
//! - Live APU panel: 2A03/2A07 channels, frame counter, DMC DMA + fetch log,
//!   and merged expansion audio channels (Namco `163` and Sunsoft `5B`).
//! - Peek-only `StateHash` invariance with `VBlank`, APU Frame IRQ, DMC IRQ,
//!   and mapper IRQ simultaneously pending.
//! - Tool-only per-channel mute/solo verification on native channels, DMC,
//!   Namco `163`, and Sunsoft `5B`: core `StateHash`, savestate bytes, and
//!   canonical PCM remain bit-identical while muted output is zeroed in
//!   `nes_apu_tool_pcm()` and `CoreSession::run_frame` audio output.
//! - `ADR-0005` integrity claim refusal.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_core::nes::prelude::*;
use top_core::{
    System,
    nes::{
        FDS_BIOS_LEN, FdsBoard, Fme7Board, Fme7Config, Mirroring, Mmc3Board, Mmc3Config,
        Mmc3Revision, Mmc5Board, Mmc5Config, Mmc5Revision, N163AudioLevel, N163Board, N163Config,
        Nes, NesApuRevision, NesBoard, NesBoardIrqState, NesBoardKind, NesBootMedia, NesConfig,
        NesConsoleProfile, NesExpansionAudioSnapshot, NesPrgBacking, Vrc6Board, Vrc6Config,
        Vrc6Variant, Vrc7Board, Vrc7Config, Vrc7Variant,
    },
};
use top_host_api::{
    AudioSink, CoreSession, DebugError, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch,
    RunControl, RunOutcome, StateContext, VideoOut,
};

use super::{NesA12EdgeDirection, NesApuMix, NesAudioChannel, NesSession, NesStep};
use crate::IntegrityClaim;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn nrom_rom(code: &[u8], dmc_sample: Option<(usize, &[u8])>) -> Vec<u8> {
    let mut rom = vec![0xeau8; 16 + 0x4000 + 0x2000];
    rom[..16].fill(0);
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[5] = 1;
    rom[6] = 0x01; // vertical mirroring
    rom[16..16 + code.len()].copy_from_slice(code);
    if let Some((offset, bytes)) = dmc_sample {
        rom[16 + offset..16 + offset + bytes.len()].copy_from_slice(bytes);
    }
    let reset = 0xc000u16.to_le_bytes();
    rom[16 + 0x3ffa..16 + 0x3ffc].copy_from_slice(&reset);
    rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&reset);
    rom[16 + 0x3ffe..16 + 0x4000].copy_from_slice(&reset);
    rom
}

/// Programs all five 2A03/2A07 channels, 4-step Frame IRQ, and a 17-byte DMC
/// sample at `$C100` with DMC IRQ enabled, then spins with `I = 1`.
const PROG_APU_CHANNELS: &[u8] = &[
    0x78, // SEI
    0xa9, 0x00, 0x8d, 0x17, 0x40, // $4017 = $00 (4-step, Frame IRQ enabled)
    0xa9, 0x0f, 0x8d, 0x15, 0x40, // $4015 = $0F (enable P1, P2, Tri, Noise)
    0xa9, 0xbf, 0x8d, 0x00, 0x40, // P1: duty 2, halt, const vol 15
    0xa9, 0xfa, 0x8d, 0x01, 0x40, // P1: sweep en, period 7, negate, shift 2
    0xa9, 0x80, 0x8d, 0x02, 0x40, // P1: period lo $80
    0xa9, 0x08, 0x8d, 0x03, 0x40, // P1: period hi 0, len idx 1
    0xa9, 0x7a, 0x8d, 0x04, 0x40, // P2: duty 1, halt, const vol 10
    0xa9, 0x00, 0x8d, 0x05, 0x40, // P2: sweep off
    0xa9, 0x60, 0x8d, 0x06, 0x40, // P2: period lo $60
    0xa9, 0x08, 0x8d, 0x07, 0x40, // P2: period hi 0, len idx 1
    0xa9, 0xff, 0x8d, 0x08, 0x40, // Tri: ctrl=1, linear=127
    0xa9, 0x30, 0x8d, 0x0a, 0x40, // Tri: period lo $30
    0xa9, 0x08, 0x8d, 0x0b, 0x40, // Tri: period hi 0, len idx 1
    0xa9, 0x3c, 0x8d, 0x0c, 0x40, // Noise: halt, const vol 12
    0xa9, 0x84, 0x8d, 0x0e, 0x40, // Noise: short mode, period idx 4
    0xa9, 0x08, 0x8d, 0x0f, 0x40, // Noise: len idx 1
    0xa9, 0x8f, 0x8d, 0x10, 0x40, // DMC: IRQ en, no loop, rate $F
    0xa9, 0x40, 0x8d, 0x11, 0x40, // DMC: DAC level 64
    0xa9, 0x04, 0x8d, 0x12, 0x40, // DMC: start $C100
    0xa9, 0x01, 0x8d, 0x13, 0x40, // DMC: length 17 bytes
    0xa9, 0x1f, 0x8d, 0x15, 0x40, // $4015 = $1F (enable DMC)
    0x4c, 0x6a, 0xc0, // JMP $C06A
];

/// Runs only Pulse 1 (vol 15) and Pulse 2 (vol 12) in 5-step quiet-IRQ mode.
const PROG_TWO_PULSES: &[u8] = &[
    0x78, // SEI
    0xa9, 0xc0, 0x8d, 0x17, 0x40, // $4017 = $C0 (5-step, IRQ inhibit)
    0xa9, 0x03, 0x8d, 0x15, 0x40, // $4015 = $03 (P1 + P2 only)
    0xa9, 0xbf, 0x8d, 0x00, 0x40, // P1: duty 2, halt, const vol 15
    0xa9, 0x00, 0x8d, 0x01, 0x40, // P1: sweep off
    0xa9, 0x40, 0x8d, 0x02, 0x40, // P1: period $040
    0xa9, 0x08, 0x8d, 0x03, 0x40, // P1: len load
    0xa9, 0xbc, 0x8d, 0x04, 0x40, // P2: duty 2, halt, const vol 12
    0xa9, 0x00, 0x8d, 0x05, 0x40, // P2: sweep off
    0xa9, 0x70, 0x8d, 0x06, 0x40, // P2: period $070
    0xa9, 0x08, 0x8d, 0x07, 0x40, // P2: len load
    0x4c, 0x33, 0xc0, // JMP $C033
];

/// Runs at `$E000` on an `MMC3` board: waits two `VBlanks`, sets PRG swap + CHR
/// invert + WRAM enable, arms IRQ latch=2 + reload + enable, performs three
/// manual `$2006` `A12` pulses (`$0000 -> $1000`) to fire `MMC3` IRQ, then
/// enables BG=$0000 + Spr=$1000 rendering and loops.
const PROG_MMC3_A12_IRQ: &[u8] = &[
    0x78, // SEI
    0x2c, 0x02, 0x20, 0x10, 0xfb, // BIT $2002; BPL -5
    0x2c, 0x02, 0x20, 0x10, 0xfb, // BIT $2002; BPL -5
    0xa9, 0x46, 0x8d, 0x00, 0x80, // PRG swap, R6
    0xa9, 0x01, 0x8d, 0x01, 0x80, // R6 = 1
    0xa9, 0x47, 0x8d, 0x00, 0x80, // R7
    0xa9, 0x02, 0x8d, 0x01, 0x80, // R7 = 2
    0xa9, 0xc0, 0x8d, 0x00, 0x80, // CHR invert + PRG swap, R0
    0xa9, 0x04, 0x8d, 0x01, 0x80, // R0 = 4
    0xa9, 0x01, 0x8d, 0x00, 0xa0, // Horizontal mirroring
    0xa9, 0x80, 0x8d, 0x01, 0xa0, // PRG-RAM enabled, writable
    0xa9, 0x02, 0x8d, 0x00, 0xc0, // IRQ latch = 2
    0xa9, 0x00, 0x8d, 0x01, 0xc0, // IRQ reload
    0xa9, 0x00, 0x8d, 0x01, 0xe0, // IRQ enable
    0xa2, 0x03, // LDX #3
    0xa9, 0x00, 0x8d, 0x06, 0x20, // LDA #$00; STA $2006
    0x8d, 0x06, 0x20, // STA $2006 (v = $0000, A12 low)
    0xea, 0xea, // NOP; NOP
    0xa9, 0x10, 0x8d, 0x06, 0x20, // LDA #$10; STA $2006
    0xa9, 0x00, 0x8d, 0x06, 0x20, // LDA #$00; STA $2006 (v = $1000, A12 rising)
    0xca, // DEX
    0xd0, 0xe9, // BNE $E044
    0xa9, 0x08, 0x8d, 0x00, 0x20, // PPUCTRL: BG=$0000, Spr=$1000
    0xa9, 0x18, 0x8d, 0x01, 0x20, // PPUMASK: BG + Spr rendering
    0x4c, 0x65, 0xe0, // JMP $E065
];

/// Runs at `$E000` on an audible Sunsoft `5B` board (`FamicomRf`): silences
/// native 2A03 and plays Tone A (period `$20`, vol 15) + Tone B (period `$35`, vol 13).
const PROG_SUNSOFT_5B: &[u8] = &[
    0x78, // SEI
    0xa9, 0xc0, 0x8d, 0x17, 0x40, // 5-step, IRQ inhibit
    0xa9, 0x00, 0x8d, 0x15, 0x40, // silence native APU
    0xa9, 0x00, 0x8d, 0x00, 0xc0, // select R0
    0xa9, 0x20, 0x8d, 0x00, 0xe0, // R0 = $20
    0xa9, 0x01, 0x8d, 0x00, 0xc0, // select R1
    0xa9, 0x00, 0x8d, 0x00, 0xe0, // R1 = $00
    0xa9, 0x02, 0x8d, 0x00, 0xc0, // select R2
    0xa9, 0x35, 0x8d, 0x00, 0xe0, // R2 = $35
    0xa9, 0x03, 0x8d, 0x00, 0xc0, // select R3
    0xa9, 0x00, 0x8d, 0x00, 0xe0, // R3 = $00
    0xa9, 0x07, 0x8d, 0x00, 0xc0, // select R7
    0xa9, 0x3c, 0x8d, 0x00, 0xe0, // R7 = $3C (Tone A + B enabled)
    0xa9, 0x08, 0x8d, 0x00, 0xc0, // select R8
    0xa9, 0x0f, 0x8d, 0x00, 0xe0, // R8 = 15
    0xa9, 0x09, 0x8d, 0x00, 0xc0, // select R9
    0xa9, 0x0d, 0x8d, 0x00, 0xe0, // R9 = 13
    0x4c, 0x51, 0xe0, // JMP $E051
];

/// Runs at `$E000` on a Namco `163` board (`FamicomRf`): silences native 2A03,
/// writes an 8-nibble square wave at sound RAM `$00..$03`, and enables two
/// active wavetable channels (6 and 7) from table `$E100..$E10F`.
const PROG_N163_AUDIO: &[u8] = &[
    0x78, // SEI
    0xa9, 0xc0, 0x8d, 0x17, 0x40, // 5-step, IRQ inhibit
    0xa9, 0x00, 0x8d, 0x15, 0x40, // silence native APU
    0xa9, 0x00, 0x8d, 0x00, 0xe0, // N163 PRG0=0, sound enable
    0xa9, 0x80, 0x8d, 0x00, 0xf8, // sound RAM addr $00, auto-inc
    0xa9, 0xff, 0x8d, 0x00, 0x48, // $00 = $FF
    0x8d, 0x00, 0x48, // $01 = $FF
    0xa9, 0x00, 0x8d, 0x00, 0x48, // $02 = $00
    0x8d, 0x00, 0x48, // $03 = $00
    0xa9, 0xf0, 0x8d, 0x00, 0xf8, // sound RAM addr $70, auto-inc
    0xa2, 0x00, // LDX #0
    0xbd, 0x00, 0xe1, // LDA $E100,X
    0x8d, 0x00, 0x48, // STA $4800
    0xe8, // INX
    0xe0, 0x10, // CPX #$10
    0xd0, 0xf5, // BNE $E02C
    0x4c, 0x37, 0xe0, // JMP $E037
];

const N163_CHANNEL_TABLE: [u8; 16] = [
    0x00, 0x00, 0x10, 0x00, 0xf8, 0x00, 0x00, 0x0a, // Ch 6: freq $1000, len 8, vol 10
    0x00, 0x00, 0x18, 0x00, 0xf8, 0x00, 0x00, 0x1f, // Ch 7: freq $1800, len 8, 2 chs, vol 15
];

/// Runs at `$E000` on `VRC6a` (`FamicomRf`): silences native 2A03 and plays
/// Pulse 1 (duty 7, vol 15, period `$40`) + Sawtooth (rate 24, period `$30`).
const PROG_VRC6_AUDIO: &[u8] = &[
    0x78, // SEI
    0xa9, 0xc0, 0x8d, 0x17, 0x40, // 5-step, IRQ inhibit
    0xa9, 0x00, 0x8d, 0x15, 0x40, // silence native APU
    0xa9, 0x00, 0x8d, 0x03, 0x90, // VRC6 scaling = 0
    0xa9, 0x7f, 0x8d, 0x00, 0x90, // P1: duty 7, vol 15
    0xa9, 0x40, 0x8d, 0x01, 0x90, // P1: period lo $40
    0xa9, 0x80, 0x8d, 0x02, 0x90, // P1: enable
    0xa9, 0x18, 0x8d, 0x00, 0xb0, // Saw: rate 24
    0xa9, 0x30, 0x8d, 0x01, 0xb0, // Saw: period lo $30
    0xa9, 0x80, 0x8d, 0x02, 0xb0, // Saw: enable
    0x4c, 0x2e, 0xe0, // JMP $E02E
];

/// Runs at `$E000` in FDS BIOS (`FamicomRf`): silences native 2A03, loads a
/// 64-sample square wave (`63`/`0`) into `$4040–$407F`, and plays it at gain 32.
const PROG_FDS_AUDIO: &[u8] = &[
    0x78, // SEI
    0xa9, 0xc0, 0x8d, 0x17, 0x40, // 5-step, IRQ inhibit
    0xa9, 0x00, 0x8d, 0x15, 0x40, // silence native APU
    0xa9, 0x02, 0x8d, 0x23, 0x40, // enable FDS sound I/O
    0xa9, 0x80, 0x8d, 0x89, 0x40, // wavetable write enable
    0xa2, 0x00, // LDX #$00
    0xa9, 0x3f, // LDA #$3F
    0x9d, 0x40, 0x40, // STA $4040,X
    0xa9, 0x00, // LDA #$00
    0x9d, 0x60, 0x40, // STA $4060,X
    0xe8, // INX
    0xe0, 0x20, // CPX #$20
    0xd0, 0xf1, // BNE $E017
    0xa9, 0xa0, 0x8d, 0x80, 0x40, // vol env off, gain 32
    0xa9, 0x80, 0x8d, 0x82, 0x40, // wave freq lo $80
    0xa9, 0x02, 0x8d, 0x83, 0x40, // wave freq hi 2, unhalt
    0xa9, 0x00, 0x8d, 0x89, 0x40, // unlock playback
    0x4c, 0x3a, 0xe0, // JMP $E03A
];

/// Runs at `$E000` on `VRC7a` (`FamicomRf`): silences native 2A03 and writes
/// six OPLL register pairs from `$E100` honoring the 6/42 CPU-cycle waits.
const PROG_VRC7_AUDIO: &[u8] = &[
    0x78, // SEI
    0xa9, 0xc0, 0x8d, 0x17, 0x40, // 5-step, IRQ inhibit
    0xa9, 0x00, 0x8d, 0x15, 0x40, // silence native APU
    0xa9, 0x00, 0x8d, 0x00, 0xe0, // sound enable, vertical
    0xa2, 0x00, // LDX #$00
    0xbd, 0x00, 0xe1, // LDA $E100,X
    0x8d, 0x10, 0x90, // STA $9010
    0xe8, // INX
    0xea, 0xea, 0xea, // NOP; NOP; NOP
    0xbd, 0x00, 0xe1, // LDA $E100,X
    0x8d, 0x30, 0x90, // STA $9030
    0xe8, // INX
    0xa0, 0x0c, // LDY #$0C
    0x88, // DEY
    0xd0, 0xfd, // BNE $E025
    0xe0, 0x0c, // CPX #$0C
    0xd0, 0xe6, // BNE $E012
    0x4c, 0x2c, 0xe0, // JMP $E02C
];

const VRC7_REG_TABLE: [u8; 12] = [
    0x30, 0x10, 0x10, 0xac, 0x20, 0x18, // Ch 0: patch 1, vol 0, fnum $0AC, block 4, key-on
    0x31, 0x12, 0x11, 0xd0, 0x21, 0x18, // Ch 1: patch 1, vol 2, fnum $0D0, block 4, key-on
];

/// Runs at `$E000` on `MMC5` (`FamicomRf`): silences native 2A03 and plays
/// Pulse 1 (vol 15), Pulse 2 (vol 12), and 8-bit PCM (`$50`).
const PROG_MMC5_AUDIO: &[u8] = &[
    0x78, // SEI
    0xa9, 0xc0, 0x8d, 0x17, 0x40, // 5-step, IRQ inhibit
    0xa9, 0x00, 0x8d, 0x15, 0x40, // silence native APU
    0xa9, 0x03, 0x8d, 0x15, 0x50, // enable MMC5 P1 + P2
    0xa9, 0xbf, 0x8d, 0x00, 0x50, // P1: duty 2, halt, const vol 15
    0xa9, 0x40, 0x8d, 0x02, 0x50, // P1: period lo $40
    0xa9, 0x08, 0x8d, 0x03, 0x50, // P1: len load
    0xa9, 0xbc, 0x8d, 0x04, 0x50, // P2: duty 2, halt, const vol 12
    0xa9, 0x70, 0x8d, 0x06, 0x50, // P2: period lo $70
    0xa9, 0x08, 0x8d, 0x07, 0x50, // P2: len load
    0xa9, 0x50, 0x8d, 0x11, 0x50, // PCM DAC = $50
    0x4c, 0x33, 0xe0, // JMP $E033
];

#[derive(Default)]
struct CaptureAudio {
    first: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for CaptureAudio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.first.get_or_insert(batch.first);
        self.frames.extend_from_slice(batch.frames);
    }
}

struct DiscardEffects;

impl EffectSink for DiscardEffects {
    fn stage(&mut self, _: Effect) {}
}

fn run_core_session_frame(session: &mut NesSession) -> CaptureAudio {
    let mut audio = CaptureAudio::default();
    let mut outputs = FrameOutputs {
        audio: &mut audio,
        video: VideoOut::None,
        effects: &mut DiscardEffects,
    };
    let control = RunControl {
        video: false,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let outcome = CoreSession::run_frame(session, control, &mut outputs);
    assert_eq!(outcome, RunOutcome::FrameDone);
    audio
}

fn mmc3_session(code: &[u8]) -> NesSession {
    let mut prg = vec![0xeau8; 8 * 0x2000];
    let last_bank = 7 * 0x2000;
    prg[last_bank..last_bank + code.len()].copy_from_slice(code);
    let reset = 0xe000u16.to_le_bytes();
    prg[last_bank + 0x1ffa..last_bank + 0x1ffc].copy_from_slice(&reset);
    prg[last_bank + 0x1ffc..last_bank + 0x1ffe].copy_from_slice(&reset);
    prg[last_bank + 0x1ffe..last_bank + 0x2000].copy_from_slice(&reset);
    let board = Mmc3Board::new(
        prg.into_boxed_slice(),
        vec![0u8; 16 * 0x0400].into_boxed_slice(),
        Mmc3Config {
            revision: Mmc3Revision::Standard,
            mirroring: Mirroring::Vertical,
            prg_ram_len: 0x2000,
            chr_ram_len: 0,
            prg_battery: false,
            chr_battery: false,
            payload_sha256: [0x41; 32],
        },
        None,
    )
    .unwrap();
    let sys = System::<Nes>::nes_power_on_board_media(
        NesConfig::ntsc(),
        NesBoard::Mmc3(board),
        NesBootMedia {
            patch_digests: &[],
            battery_ram: None,
            tape: None,
        },
        INSTANCE,
    )
    .unwrap();
    NesSession::from_system(sys)
}

fn sunsoft5b_session(code: &[u8]) -> NesSession {
    let mut prg = vec![0xeau8; 4 * 0x2000];
    let last_bank = 3 * 0x2000;
    prg[last_bank..last_bank + code.len()].copy_from_slice(code);
    let reset = 0xe000u16.to_le_bytes();
    prg[last_bank + 0x1ffa..last_bank + 0x1ffc].copy_from_slice(&reset);
    prg[last_bank + 0x1ffc..last_bank + 0x1ffe].copy_from_slice(&reset);
    prg[last_bank + 0x1ffe..last_bank + 0x2000].copy_from_slice(&reset);
    let board = Fme7Board::new(
        prg.into_boxed_slice(),
        vec![0u8; 8 * 0x0400].into_boxed_slice(),
        Fme7Config {
            mirroring: Mirroring::Vertical,
            prg_ram_len: 0,
            chr_ram_len: 0,
            battery: false,
            bus_conflicts: false,
            expansion_audio: true,
            payload_sha256: [0x5b; 32],
        },
        None,
    )
    .unwrap();
    let sys = System::<Nes>::nes_power_on_board_media(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        NesBoard::Fme7(board),
        NesBootMedia {
            patch_digests: &[],
            battery_ram: None,
            tape: None,
        },
        INSTANCE,
    )
    .unwrap();
    NesSession::from_system(sys)
}

fn n163_session(code: &[u8], table: &[u8]) -> NesSession {
    let mut prg = vec![0xeau8; 4 * 0x2000];
    let last_bank = 3 * 0x2000;
    prg[last_bank..last_bank + code.len()].copy_from_slice(code);
    prg[last_bank + 0x100..last_bank + 0x100 + table.len()].copy_from_slice(table);
    let reset = 0xe000u16.to_le_bytes();
    prg[last_bank + 0x1ffa..last_bank + 0x1ffc].copy_from_slice(&reset);
    prg[last_bank + 0x1ffc..last_bank + 0x1ffe].copy_from_slice(&reset);
    prg[last_bank + 0x1ffe..last_bank + 0x2000].copy_from_slice(&reset);
    let board = N163Board::new(
        prg.into_boxed_slice(),
        vec![0u8; 8 * 0x0400].into_boxed_slice(),
        N163Config {
            audio_level: N163AudioLevel::Low,
            mirroring: Mirroring::Vertical,
            prg_ram_len: 0,
            chr_ram_len: 0,
            prg_battery: false,
            sound_ram_battery: false,
            expansion_audio: true,
            payload_sha256: [0x19; 32],
        },
        None,
    )
    .unwrap();
    let sys = System::<Nes>::nes_power_on_board_media(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        NesBoard::N163(board),
        NesBootMedia {
            patch_digests: &[],
            battery_ram: None,
            tape: None,
        },
        INSTANCE,
    )
    .unwrap();
    NesSession::from_system(sys)
}

fn prg_with_e000(banks_8k: usize, code: &[u8], table: Option<&[u8]>) -> Vec<u8> {
    let mut prg = vec![0xeau8; banks_8k * 0x2000];
    let last_bank = (banks_8k - 1) * 0x2000;
    prg[last_bank..last_bank + code.len()].copy_from_slice(code);
    if let Some(table) = table {
        prg[last_bank + 0x100..last_bank + 0x100 + table.len()].copy_from_slice(table);
    }
    let reset = 0xe000u16.to_le_bytes();
    prg[last_bank + 0x1ffa..last_bank + 0x1ffc].copy_from_slice(&reset);
    prg[last_bank + 0x1ffc..last_bank + 0x1ffe].copy_from_slice(&reset);
    prg[last_bank + 0x1ffe..last_bank + 0x2000].copy_from_slice(&reset);
    prg
}

fn famicom_session(board: NesBoard) -> NesSession {
    let sys = System::<Nes>::nes_power_on_board_media(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        board,
        NesBootMedia {
            patch_digests: &[],
            battery_ram: None,
            tape: None,
        },
        INSTANCE,
    )
    .unwrap();
    NesSession::from_system(sys)
}

fn vrc6_session(code: &[u8]) -> NesSession {
    let board = Vrc6Board::new(
        prg_with_e000(4, code, None).into_boxed_slice(),
        vec![0u8; 8 * 0x0400].into_boxed_slice(),
        Vrc6Config {
            variant: Vrc6Variant::Vrc6a,
            mirroring: Mirroring::Vertical,
            prg_ram_len: 0,
            chr_ram_len: 0,
            battery: false,
            expansion_audio: true,
            payload_sha256: [0x24; 32],
        },
        None,
    )
    .unwrap();
    famicom_session(NesBoard::Vrc6(board))
}

fn fds_session(code: &[u8]) -> NesSession {
    let mut bios = [0xeau8; FDS_BIOS_LEN];
    bios[..code.len()].copy_from_slice(code);
    let reset = 0xe000u16.to_le_bytes();
    bios[FDS_BIOS_LEN - 6..FDS_BIOS_LEN - 4].copy_from_slice(&reset);
    bios[FDS_BIOS_LEN - 4..FDS_BIOS_LEN - 2].copy_from_slice(&reset);
    bios[FDS_BIOS_LEN - 2..FDS_BIOS_LEN].copy_from_slice(&reset);
    let bios_hash: [u8; 32] = Sha256::digest(bios).into();
    let mut disk = vec![0u8; 65_500];
    disk[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
    disk[56] = 2;
    let board = FdsBoard::mount_verified(Some(&bios), bios_hash, &disk, None, false).unwrap();
    famicom_session(NesBoard::Fds(board))
}

fn vrc7_session(code: &[u8], table: &[u8]) -> NesSession {
    let board = Vrc7Board::new(
        prg_with_e000(4, code, Some(table)).into_boxed_slice(),
        vec![0u8; 8 * 0x0400].into_boxed_slice(),
        Vrc7Config {
            variant: Vrc7Variant::Vrc7a,
            mirroring: Mirroring::Vertical,
            prg_ram_len: 0,
            chr_ram_len: 0,
            battery: false,
            expansion_audio: true,
            payload_sha256: [0x85; 32],
        },
        None,
    )
    .unwrap();
    famicom_session(NesBoard::Vrc7(board))
}

fn mmc5_session(code: &[u8]) -> NesSession {
    let board = Mmc5Board::new(
        prg_with_e000(4, code, None).into_boxed_slice(),
        vec![0u8; 8 * 0x0400].into_boxed_slice(),
        Mmc5Config {
            revision: Mmc5Revision::Mmc5,
            mirroring: Mirroring::Vertical,
            prg_ram_len: 0,
            prg_nvram_len: 0,
            chr_ram_len: 0,
            split_sl_wiring: true,
            expansion_audio: true,
            payload_sha256: [0x05; 32],
        },
        None,
    )
    .unwrap();
    famicom_session(NesBoard::Mmc5(board))
}

#[test]
fn board_panel_reports_mmc3_bank_map_irq_and_passive_a12_edge_log_without_altering_hash() {
    let mut baseline = mmc3_session(PROG_MMC3_A12_IRQ);
    let mut logged = mmc3_session(PROG_MMC3_A12_IRQ);

    assert!(!logged.nes_a12_log_active());
    assert_eq!(logged.nes_a12_log_view(), Err(DebugError::Unavailable));
    logged.nes_a12_log_enabled(true).unwrap();
    assert!(logged.nes_a12_log_active());

    for _ in 0..4 {
        baseline.run_frame().unwrap();
        logged.run_frame().unwrap();
    }

    // Passive A12 logging must never perturb core simulation timing or StateHash.
    let hash_baseline = baseline.state_hash().unwrap();
    let hash_logged = logged.state_hash().unwrap();
    assert_eq!(hash_logged, hash_baseline);

    let view = logged.nes_board_view().unwrap();
    assert_eq!(view.board.kind, NesBoardKind::Mmc3(Mmc3Revision::Standard));
    assert_eq!(view.board.mapper, 4);
    assert_eq!(view.board.mirroring, Mirroring::Horizontal);
    assert_eq!(
        view.board.prg_windows[0].backing,
        NesPrgBacking::PrgRam {
            bank: 0,
            offset: 0,
            writable: true,
        }
    );
    assert!(view.board.prg_windows[1].fixed);
    assert_eq!(
        view.board.prg_windows[2].backing,
        NesPrgBacking::PrgRom {
            bank_8k: 2,
            offset: 2 * 0x2000,
        }
    );
    assert_eq!(
        view.board.prg_windows[3].backing,
        NesPrgBacking::PrgRom {
            bank_8k: 1,
            offset: 0x2000,
        }
    );
    assert_eq!(view.board.chr_map.mapped_1k_banks[4], 4);
    assert_eq!(view.board.chr_map.mapped_1k_banks[5], 5);

    // MMC3 IRQ fired and remains pending with latch == 2.
    assert!(matches!(view.board.irq, NesBoardIrqState::Mmc3 { .. }));
    assert_eq!(view.board.irq.reload_value(), Some(2));
    assert!(view.board.irq.irq_enabled());
    assert!(view.board.irq.irq_pending());

    let log = view.a12_log.as_ref().expect("A12 log active");
    assert!(!log.entries.is_empty());
    // Must contain both manual $2006 A12 edges (render == false) and rendering edges (render == true).
    assert!(log.entries.iter().any(|e| {
        !e.render
            && e.direction == NesA12EdgeDirection::Rising
            && e.irq_clocked
            && e.a12_low_edges == 3
    }));
    assert!(
        log.entries
            .iter()
            .any(|e| { e.render && e.direction == NesA12EdgeDirection::Rising && e.irq_clocked })
    );
    // Sequence numbers and timestamps are monotonic.
    assert!(
        log.entries
            .windows(2)
            .all(|pair| pair[0].seq < pair[1].seq && pair[0].at.edge <= pair[1].at.edge)
    );

    // Peek-only guarantee: repeated inspection preserves StateHash and MMC3 pending IRQ.
    let _ = logged.nes_board_view().unwrap();
    let _ = logged.nes_a12_log_view().unwrap();
    assert_eq!(logged.state_hash().unwrap(), hash_logged);
    assert!(logged.nes_board_view().unwrap().board.irq.irq_pending());

    // Clear bumps epoch and empties retained entries; disabling detaches cleanly.
    let epoch_before = log.epoch;
    logged.nes_clear_a12_log().unwrap();
    let cleared = logged.nes_a12_log_view().unwrap();
    assert!(cleared.entries.is_empty());
    assert!(cleared.epoch > epoch_before);

    logged.nes_a12_log_enabled(false).unwrap();
    assert!(!logged.nes_a12_log_active());
    assert!(logged.nes_board_view().unwrap().a12_log.is_none());
}

#[test]
fn apu_panel_inspects_all_channels_frame_counter_dmc_fetches_and_preserves_pending_irqs() {
    let sample_bytes = [
        0xa5u8, 0x5a, 0x3c, 0xc3, 0x99, 0x66, 0x0f, 0xf0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
        0x88, 0xfe,
    ];
    let rom = nrom_rom(PROG_APU_CHANNELS, Some((0x0100, &sample_bytes)));
    let mut ntsc = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    ntsc.nes_dmc_log_enabled(true).unwrap();

    for _ in 0..3 {
        ntsc.run_frame().unwrap();
    }

    // Step one scanline past VBlank start so VBlank + Frame IRQ + DMC IRQ are all active.
    ntsc.nes_step(NesStep::Scanline).unwrap();
    let before_hash = ntsc.state_hash().unwrap();
    let before_ppu = ntsc.system().peek_cpu(0x2002);
    let apu_status_initial = ntsc.system().peek_cpu(0x4015);
    assert_ne!(before_ppu & 0x80, 0);
    assert_eq!(apu_status_initial & 0xc0, 0xc0);

    let view = ntsc.nes_apu_view().unwrap();
    assert_eq!(view.snapshot.apu.revision, NesApuRevision::Rp2a03G);
    assert!(view.snapshot.apu.pulse1.enabled);
    assert_eq!(view.snapshot.apu.pulse1.duty_register, 2);
    assert!(view.snapshot.apu.pulse1.envelope.constant_volume());
    assert_eq!(view.snapshot.apu.pulse1.envelope.volume, 15);
    assert!(view.snapshot.apu.pulse1.sweep_enabled());
    assert!(view.snapshot.apu.pulse1.sweep_negate());
    assert_eq!(view.snapshot.apu.pulse1.sweep_shift(), 2);

    assert!(view.snapshot.apu.pulse2.enabled);
    assert_eq!(view.snapshot.apu.pulse2.duty_register, 1);
    assert_eq!(view.snapshot.apu.pulse2.envelope.volume, 10);

    assert!(view.snapshot.apu.triangle.enabled);
    assert!(view.snapshot.apu.triangle.control_flag());
    assert_eq!(view.snapshot.apu.triangle.period, 0x30);

    assert!(view.snapshot.apu.noise.enabled);
    assert!(view.snapshot.apu.noise.short_mode());
    assert_eq!(view.snapshot.apu.noise.period_index(), 4);
    assert_eq!(view.snapshot.apu.noise.period, 32); // NTSC index 4 = 32

    assert!(!view.snapshot.apu.frame.mode_5step());
    assert!(!view.snapshot.apu.frame.irq_inhibit());
    assert!(view.snapshot.apu.frame.frame_irq_flag());
    assert!(view.snapshot.apu.frame.frame_irq_line());

    assert!(view.snapshot.apu.dmc.irq_enabled());
    assert!(view.snapshot.apu.dmc.irq_pending());
    assert_eq!(view.snapshot.apu.dmc.sample_start_address(), 0xc100);
    assert_eq!(view.snapshot.apu.dmc.sample_byte_length(), 17);
    assert_eq!(view.snapshot.dmc_dma.last_fetch_addr, 0xc110);
    assert_eq!(view.snapshot.dmc_dma.last_fetch_byte, 0xfe);

    // Passive DMC fetch log recorded all 17 sample fetches in exact order.
    let fetches = view.dmc_fetches.as_ref().expect("DMC fetch log active");
    assert_eq!(fetches.entries.len(), 17);
    assert_eq!(fetches.entries[0].address, 0xc100);
    assert_eq!(fetches.entries[0].value, 0xa5);
    assert_eq!(fetches.entries[16].address, 0xc110);
    assert_eq!(fetches.entries[16].value, 0xfe);

    // Strictly peek-only: VBlank, APU Frame IRQ, DMC IRQ, and StateHash are unchanged.
    assert_eq!(ntsc.state_hash().unwrap(), before_hash);
    assert_eq!(ntsc.system().peek_cpu(0x2002), before_ppu);
    assert_eq!(ntsc.system().peek_cpu(0x4015), apu_status_initial);

    // PAL RP2A07 reports PAL silicon revision and PAL noise/DMC period tables.
    let mut pal = NesSession::boot(NesConfig::pal(), &rom, INSTANCE).unwrap();
    pal.run_frame().unwrap();
    let pal_view = pal.nes_apu_view().unwrap();
    assert_eq!(pal_view.snapshot.apu.revision, NesApuRevision::Rp2a07);
    assert_eq!(pal_view.snapshot.apu.noise.period, 30); // PAL index 4 = 30
    assert_eq!(pal_view.snapshot.apu.dmc.rate_period, 50); // PAL rate $F = 50
}

#[test]
fn tool_only_per_channel_mute_zeroes_tool_output_without_changing_state_hash_or_canonical_pcm() {
    let rom = nrom_rom(PROG_TWO_PULSES, None);
    let mut baseline = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let mut monitored = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();

    // Mute all native channels in the tool only.
    let mute_all = NesAudioChannel::ALL_NATIVE
        .into_iter()
        .fold(NesApuMix::all_audible(), |mix, ch| mix.with_mute(ch, true));
    let saved_before = monitored.save_bytes(StateContext::SameBinary).unwrap();
    monitored.nes_set_apu_mix(mute_all).unwrap();
    // Mute mask is strictly non-savestate.
    assert_eq!(
        monitored.save_bytes(StateContext::SameBinary).unwrap(),
        saved_before
    );

    let baseline_audio = run_core_session_frame(&mut baseline);
    let muted_audio = run_core_session_frame(&mut monitored);
    assert!(baseline_audio.frames.iter().any(|sample| *sample != [0; 2]));
    assert_eq!(muted_audio.first, baseline_audio.first);
    assert_eq!(muted_audio.frames.len(), baseline_audio.frames.len());
    assert!(muted_audio.frames.iter().all(|sample| *sample == [0; 2]));

    // Core StateHash and canonical retained PCM remain bit-for-bit identical!
    assert_eq!(
        monitored.state_hash().unwrap(),
        baseline.state_hash().unwrap()
    );
    assert_eq!(
        monitored.retained_output().pcm(),
        baseline.retained_output().pcm()
    );

    // Solo Pulse 2 only: Pulse 1 is zeroed in tool_stems while core snapshot keeps Pulse 1 live.
    let solo_p2 = NesApuMix::all_audible().with_solo(NesAudioChannel::Pulse2, true);
    assert!(solo_p2.is_audible(NesAudioChannel::Pulse2));
    assert!(!solo_p2.is_audible(NesAudioChannel::Pulse1));
    monitored.nes_set_apu_mix(solo_p2).unwrap();

    let baseline_audio2 = run_core_session_frame(&mut baseline);
    let solo_audio2 = run_core_session_frame(&mut monitored);
    assert_eq!(solo_audio2.first, baseline_audio2.first);
    assert_eq!(solo_audio2.frames.len(), baseline_audio2.frames.len());
    assert!(solo_audio2.frames.iter().any(|sample| *sample != [0; 2]));
    assert_ne!(solo_audio2.frames, baseline_audio2.frames);
    assert_eq!(
        monitored.state_hash().unwrap(),
        baseline.state_hash().unwrap()
    );

    let apu_view = monitored.nes_apu_view().unwrap();
    assert_eq!(apu_view.tool_stems.pulse1, 0);
    assert_eq!(apu_view.mix, solo_p2);

    // Muting DMC in the tool never suppresses DMC DMA fetches or DMC IRQ.
    let sample_bytes = [0xaa; 17];
    let dmc_rom = nrom_rom(PROG_APU_CHANNELS, Some((0x0100, &sample_bytes)));
    let mut dmc_base = NesSession::boot(NesConfig::ntsc(), &dmc_rom, INSTANCE).unwrap();
    let mut dmc_muted = NesSession::boot(NesConfig::ntsc(), &dmc_rom, INSTANCE).unwrap();
    dmc_muted
        .nes_set_apu_mix(NesApuMix::all_audible().with_mute(NesAudioChannel::Dmc, true))
        .unwrap();
    dmc_muted.nes_dmc_log_enabled(true).unwrap();
    for _ in 0..2 {
        dmc_base.run_frame().unwrap();
        dmc_muted.run_frame().unwrap();
    }
    assert_eq!(
        dmc_muted.state_hash().unwrap(),
        dmc_base.state_hash().unwrap()
    );
    let dmc_view = dmc_muted.nes_apu_view().unwrap();
    assert!(dmc_view.snapshot.apu.dmc.irq_pending());
    assert_eq!(dmc_view.dmc_fetches.as_ref().unwrap().entries.len(), 17);
    assert_eq!(dmc_view.tool_stems.dmc, 0);
    assert_ne!(dmc_view.snapshot.apu.stems.dmc, 0);
}

#[test]
fn expansion_audio_panels_and_per_channel_tool_mute_work_for_sunsoft5b_and_n163() {
    // 1. Sunsoft 5B (Channels A + B playing on FamicomRf).
    let mut s5b_base = sunsoft5b_session(PROG_SUNSOFT_5B);
    let mut s5b_muted = sunsoft5b_session(PROG_SUNSOFT_5B);
    let mute_s5b_all = NesAudioChannel::ALL_SUNSOFT5B
        .into_iter()
        .fold(NesApuMix::all_audible(), |mix, ch| mix.with_mute(ch, true));
    s5b_muted.nes_set_apu_mix(mute_s5b_all).unwrap();

    let base_pcm = run_core_session_frame(&mut s5b_base);
    let muted_pcm = run_core_session_frame(&mut s5b_muted);
    assert!(base_pcm.frames.iter().any(|sample| *sample != [0; 2]));
    assert_eq!(muted_pcm.first, base_pcm.first);
    assert_eq!(muted_pcm.frames.len(), base_pcm.frames.len());
    assert!(muted_pcm.frames.iter().all(|sample| *sample == [0; 2]));
    assert_eq!(
        s5b_muted.state_hash().unwrap(),
        s5b_base.state_hash().unwrap()
    );

    let view = s5b_muted.nes_apu_view().unwrap();
    assert_eq!(view.tool_expansion_sample, 0);
    let NesExpansionAudioSnapshot::Sunsoft5b(s5b) = view.snapshot.expansion else {
        panic!("expected Sunsoft 5B expansion view");
    };
    assert_eq!(s5b.channels[0].tone_period, 0x20);
    assert_eq!(s5b.channels[1].tone_period, 0x35);
    assert!(s5b.channels[0].tone_enabled());
    assert!(s5b.channels[1].tone_enabled());

    // Solo Channel A only: audio is nonzero and differs from A+B mix, StateHash unchanged.
    s5b_muted
        .nes_set_apu_mix(NesApuMix::all_audible().with_solo(NesAudioChannel::Sunsoft5b(0), true))
        .unwrap();
    let base_pcm2 = run_core_session_frame(&mut s5b_base);
    let solo_pcm2 = run_core_session_frame(&mut s5b_muted);
    assert_eq!(solo_pcm2.first, base_pcm2.first);
    assert_eq!(solo_pcm2.frames.len(), base_pcm2.frames.len());
    assert!(solo_pcm2.frames.iter().any(|sample| *sample != [0; 2]));
    assert_ne!(solo_pcm2.frames, base_pcm2.frames);
    assert_eq!(
        s5b_muted.state_hash().unwrap(),
        s5b_base.state_hash().unwrap()
    );

    // 2. Namco 163 (Channels 6 + 7 playing on FamicomRf).
    let mut n163_base = n163_session(PROG_N163_AUDIO, &N163_CHANNEL_TABLE);
    let mut n163_muted = n163_session(PROG_N163_AUDIO, &N163_CHANNEL_TABLE);
    let mute_n163_all = NesAudioChannel::ALL_N163
        .into_iter()
        .fold(NesApuMix::all_audible(), |mix, ch| mix.with_mute(ch, true));
    n163_muted.nes_set_apu_mix(mute_n163_all).unwrap();

    let base_pcm = run_core_session_frame(&mut n163_base);
    let muted_pcm = run_core_session_frame(&mut n163_muted);
    assert!(base_pcm.frames.iter().any(|sample| *sample != [0; 2]));
    assert_eq!(muted_pcm.first, base_pcm.first);
    assert_eq!(muted_pcm.frames.len(), base_pcm.frames.len());
    assert!(muted_pcm.frames.iter().all(|sample| *sample == [0; 2]));
    assert_eq!(
        n163_muted.state_hash().unwrap(),
        n163_base.state_hash().unwrap()
    );

    let view = n163_muted.nes_apu_view().unwrap();
    assert_eq!(view.tool_expansion_sample, 0);
    let NesExpansionAudioSnapshot::N163(n163) = view.snapshot.expansion else {
        panic!("expected N163 expansion view");
    };
    assert_eq!(n163.active_channel_count, 2);
    assert!(n163.channels[6].active);
    assert!(n163.channels[7].active);
    assert!(!n163.channels[5].active);
    assert_eq!(n163.channels[6].volume, 10);
    assert_eq!(n163.channels[7].volume, 15);

    // Solo N163 channel 6 only: audio stays nonzero, differs from 6+7 mix, StateHash unchanged.
    n163_muted
        .nes_set_apu_mix(NesApuMix::all_audible().with_solo(NesAudioChannel::N163(6), true))
        .unwrap();
    let base_pcm2 = run_core_session_frame(&mut n163_base);
    let solo_pcm2 = run_core_session_frame(&mut n163_muted);
    assert_eq!(solo_pcm2.first, base_pcm2.first);
    assert_eq!(solo_pcm2.frames.len(), base_pcm2.frames.len());
    assert!(solo_pcm2.frames.iter().any(|sample| *sample != [0; 2]));
    assert_ne!(solo_pcm2.frames, base_pcm2.frames);
    assert_eq!(
        n163_muted.state_hash().unwrap(),
        n163_base.state_hash().unwrap()
    );
}

#[test]
fn expansion_audio_panels_and_per_channel_tool_mute_work_for_vrc6_and_mmc5() {
    // 1. Konami VRC6 (Pulse 1 + Sawtooth playing on FamicomRf).
    let mut vrc6_base = vrc6_session(PROG_VRC6_AUDIO);
    let mut vrc6_muted = vrc6_session(PROG_VRC6_AUDIO);
    let mute_vrc6_all = NesAudioChannel::ALL_VRC6
        .into_iter()
        .fold(NesApuMix::all_audible(), |mix, ch| mix.with_mute(ch, true));
    vrc6_muted.nes_set_apu_mix(mute_vrc6_all).unwrap();

    let base_pcm = run_core_session_frame(&mut vrc6_base);
    let muted_pcm = run_core_session_frame(&mut vrc6_muted);
    assert!(base_pcm.frames.iter().any(|sample| *sample != [0; 2]));
    assert_eq!(muted_pcm.first, base_pcm.first);
    assert_eq!(muted_pcm.frames.len(), base_pcm.frames.len());
    assert!(muted_pcm.frames.iter().all(|sample| *sample == [0; 2]));
    assert_eq!(
        vrc6_muted.state_hash().unwrap(),
        vrc6_base.state_hash().unwrap()
    );

    let view = vrc6_muted.nes_apu_view().unwrap();
    assert_eq!(view.tool_expansion_sample, 0);
    let NesExpansionAudioSnapshot::Vrc6(vrc6) = view.snapshot.expansion else {
        panic!("expected VRC6 expansion view");
    };
    assert!(vrc6.pulses[0].enabled && vrc6.saw.enabled);
    assert_eq!(vrc6.pulses[0].volume, 15);
    assert_eq!(vrc6.saw.rate, 0x18);

    vrc6_muted
        .nes_set_apu_mix(NesApuMix::all_audible().with_solo(NesAudioChannel::Vrc6Pulse1, true))
        .unwrap();
    let base_pcm2 = run_core_session_frame(&mut vrc6_base);
    let solo_pcm2 = run_core_session_frame(&mut vrc6_muted);
    assert_eq!(solo_pcm2.first, base_pcm2.first);
    assert_eq!(solo_pcm2.frames.len(), base_pcm2.frames.len());
    assert!(solo_pcm2.frames.iter().any(|sample| *sample != [0; 2]));
    assert_ne!(solo_pcm2.frames, base_pcm2.frames);
    assert_eq!(
        vrc6_muted.state_hash().unwrap(),
        vrc6_base.state_hash().unwrap()
    );

    // 2. Nintendo MMC5 (Pulse 1 + Pulse 2 + PCM playing on FamicomRf).
    let mut mmc5_base = mmc5_session(PROG_MMC5_AUDIO);
    let mut mmc5_muted = mmc5_session(PROG_MMC5_AUDIO);
    let mute_mmc5_all = NesAudioChannel::ALL_MMC5
        .into_iter()
        .fold(NesApuMix::all_audible(), |mix, ch| mix.with_mute(ch, true));
    mmc5_muted.nes_set_apu_mix(mute_mmc5_all).unwrap();

    let base_pcm = run_core_session_frame(&mut mmc5_base);
    let muted_pcm = run_core_session_frame(&mut mmc5_muted);
    assert!(base_pcm.frames.iter().any(|sample| *sample != [0; 2]));
    assert_eq!(muted_pcm.first, base_pcm.first);
    assert_eq!(muted_pcm.frames.len(), base_pcm.frames.len());
    assert!(muted_pcm.frames.iter().all(|sample| *sample == [0; 2]));
    assert_eq!(
        mmc5_muted.state_hash().unwrap(),
        mmc5_base.state_hash().unwrap()
    );

    let view = mmc5_muted.nes_apu_view().unwrap();
    assert_eq!(view.tool_expansion_sample, 0);
    let NesExpansionAudioSnapshot::Mmc5(mmc5) = view.snapshot.expansion else {
        panic!("expected MMC5 expansion view");
    };
    assert!(mmc5.pulses[0].enabled && mmc5.pulses[1].enabled);
    assert_eq!(mmc5.pcm.dac, 0x50);

    mmc5_muted
        .nes_set_apu_mix(NesApuMix::all_audible().with_solo(NesAudioChannel::Mmc5Pulse1, true))
        .unwrap();
    let base_pcm2 = run_core_session_frame(&mut mmc5_base);
    let solo_pcm2 = run_core_session_frame(&mut mmc5_muted);
    assert_eq!(solo_pcm2.first, base_pcm2.first);
    assert_eq!(solo_pcm2.frames.len(), base_pcm2.frames.len());
    assert!(solo_pcm2.frames.iter().any(|sample| *sample != [0; 2]));
    assert_ne!(solo_pcm2.frames, base_pcm2.frames);
    assert_eq!(
        mmc5_muted.state_hash().unwrap(),
        mmc5_base.state_hash().unwrap()
    );
}

#[test]
fn expansion_audio_panels_and_per_channel_tool_mute_work_for_fds_and_vrc7() {
    // 1. Famicom Disk System (RP2C33 wavetable playing on FamicomRf).
    let mut fds_base = fds_session(PROG_FDS_AUDIO);
    let mut fds_muted = fds_session(PROG_FDS_AUDIO);
    fds_muted
        .nes_set_apu_mix(NesApuMix::all_audible().with_mute(NesAudioChannel::Fds, true))
        .unwrap();

    let base_pcm = run_core_session_frame(&mut fds_base);
    let muted_pcm = run_core_session_frame(&mut fds_muted);
    assert!(base_pcm.frames.iter().any(|sample| *sample != [0; 2]));
    assert_eq!(muted_pcm.first, base_pcm.first);
    assert_eq!(muted_pcm.frames.len(), base_pcm.frames.len());
    assert!(muted_pcm.frames.iter().all(|sample| *sample == [0; 2]));
    assert_eq!(
        fds_muted.state_hash().unwrap(),
        fds_base.state_hash().unwrap()
    );

    let view = fds_muted.nes_apu_view().unwrap();
    assert_eq!(view.tool_expansion_sample, 0);
    let NesExpansionAudioSnapshot::Fds(fds) = view.snapshot.expansion else {
        panic!("expected FDS expansion view");
    };
    assert!(fds.io_enabled && !fds.wave_halted());
    assert_eq!(fds.wave_table[0], 0x3f);

    // 2. Konami VRC7 (DS1001 OPLL channels 0 + 1 playing on FamicomRf).
    let mut vrc7_base = vrc7_session(PROG_VRC7_AUDIO, &VRC7_REG_TABLE);
    let mut vrc7_muted = vrc7_session(PROG_VRC7_AUDIO, &VRC7_REG_TABLE);
    let mute_vrc7_all = NesAudioChannel::ALL_VRC7
        .into_iter()
        .fold(NesApuMix::all_audible(), |mix, ch| mix.with_mute(ch, true));
    vrc7_muted.nes_set_apu_mix(mute_vrc7_all).unwrap();

    let base_pcm = run_core_session_frame(&mut vrc7_base);
    let muted_pcm = run_core_session_frame(&mut vrc7_muted);
    assert!(base_pcm.frames.iter().any(|sample| *sample != [0; 2]));
    assert_eq!(muted_pcm.first, base_pcm.first);
    assert_eq!(muted_pcm.frames.len(), base_pcm.frames.len());
    assert!(muted_pcm.frames.iter().all(|sample| *sample == [0; 2]));
    assert_eq!(
        vrc7_muted.state_hash().unwrap(),
        vrc7_base.state_hash().unwrap()
    );

    let view = vrc7_muted.nes_apu_view().unwrap();
    assert_eq!(view.tool_expansion_sample, 0);
    let NesExpansionAudioSnapshot::Vrc7(vrc7) = view.snapshot.expansion else {
        panic!("expected VRC7 expansion view");
    };
    assert!(!vrc7.sound_disable);
    assert!(vrc7.channels[0].key_on && vrc7.channels[1].key_on);
    assert_eq!(vrc7.channels[0].instrument, 1);
    assert_eq!(vrc7.channels[1].volume, 2);

    vrc7_muted
        .nes_set_apu_mix(NesApuMix::all_audible().with_solo(NesAudioChannel::Vrc7(0), true))
        .unwrap();
    let base_pcm2 = run_core_session_frame(&mut vrc7_base);
    let solo_pcm2 = run_core_session_frame(&mut vrc7_muted);
    assert_eq!(solo_pcm2.first, base_pcm2.first);
    assert_eq!(solo_pcm2.frames.len(), base_pcm2.frames.len());
    assert!(solo_pcm2.frames.iter().any(|sample| *sample != [0; 2]));
    assert_ne!(solo_pcm2.frames, base_pcm2.frames);
    assert_eq!(
        vrc7_muted.state_hash().unwrap(),
        vrc7_base.state_hash().unwrap()
    );
}

#[test]
fn board_and_apu_panels_refuse_active_integrity_claims() {
    let rom = nrom_rom(PROG_TWO_PULSES, None);
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    session
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();

    assert_eq!(session.nes_board_view(), Err(DebugError::Refused));
    assert_eq!(session.nes_a12_log_enabled(true), Err(DebugError::Refused));
    assert_eq!(session.nes_a12_log_view(), Err(DebugError::Refused));
    assert_eq!(session.nes_apu_view(), Err(DebugError::Refused));
    assert_eq!(session.nes_dmc_log_enabled(true), Err(DebugError::Refused));
    assert_eq!(session.nes_dmc_log_view(), Err(DebugError::Refused));
    assert_eq!(
        session.nes_set_apu_mix(NesApuMix::all_audible().with_mute(NesAudioChannel::Pulse1, true)),
        Err(DebugError::Refused)
    );
}
