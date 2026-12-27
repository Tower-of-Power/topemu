// SPDX-License-Identifier: MPL-2.0
//! FM Towns Marty Exact session census (PERF1).
//!
//! # Synthetic System ROM and hardware behaviour
//!
//! 1. **Boot and 32-bit flat mode.** Reset (`FF_FFF0h`) jumps to `F800:0000`
//!    (`0F_8000h`), loads a three-entry flat GDT (`0F_8100h`), enables
//!    protected mode (`CR0.PE`), copies the 32-bit program from `0F_9000h` to
//!    Main RAM at `01_0000h`, and jumps there. No retail firmware or disc
//!    bytes are read or bundled.
//! 2. **Video (CRTC and two layers).** Output control (`0448h`/`044Ah`) selects
//!    two-layer mode (`reg 0 = 1Dh`: Layer 0 in 4-bit 16-colour format on Page
//!    0, Layer 1 in 16-bit RGB555 + bit-15 transparency on Page 1) with Layer 1
//!    in front (`reg 1 = 01h`, Layer 0 palette bank 0) and both layers enabled
//!    (`FDA0h = 0Fh`). The CRTC (`0440h`/`0442h`/`0443h`) drives a 15 kHz
//!    256 × 240 active window (`HST = 1819`, 1,820 clocks/line at 315/11 MHz,
//!    exact television line; `HDS = 300..556`, `VDS = 30..510`, `LO0 = 20h`,
//!    `LO1 = 80h`, `CR0 = 8030h`). Layer 0 (`A0_0000h`) holds a 16-pixel
//!    repeating vertical stripe pattern (8 pixels alternating colours 0/1, then
//!    8 pixels alternating colours 2/3) in four palette colours
//!    (`FD90h`–`FD96h`) and scrolls horizontally by one 4-byte unit (`FA0`)
//!    each field.
//! 3. **Sprites.** Both halves of Page 1 (`A4_0000h` and `A6_0000h`) start with
//!    two transparent (`8000h`) clear-pattern lines (U-4702). Sprite RAM
//!    (`C0_0000h`) holds 64 non-overlapping 16 × 16 entries (`960..1024`,
//!    `0450h`/`0452h` regs 0–1 = `C0h`/`83h`) in an 8 × 8 grid alternating
//!    4-bit colour-table sprites (pattern 128, table 256 at `C0_2000h`) and
//!    direct 16-bit `FLIP_X` sprites (pattern 132), all with `ADD_OFFSETS` set.
//!    Clearing plus 64 entries takes ~4.45 ms per 16.68 ms field (`single-source
//!    (FMT)`, U-4701, U-4747, U-4749), flipping display halves every field.
//! 4. **Sound (FM, PCM and mixer).** Mixer gates (`04D5h = 03h`, `04ECh = 40h`)
//!    open FM and PCM to the 48 kHz output (U-4707). YM3438 (`04D8h`/`04DAh`)
//!    runs a sustained 4-operator Algorithm 4 tone on channel 0 (`AR = 31`,
//!    `D1R = D2R = 0`, `L+R` enabled) with per-field F-num modulation timed by
//!    1 µs waits (`006Ch`). RF5C68 (`04F0h`–`04F8h`, wave window `F8_0000h`
//!    written by bytes; U-4706) plays a 32-byte bipolar square wave on two
//!    oppositely panned channels (`651 Hz` left-heavy, `977 Hz` right-heavy).
//! 5. **Active 386SX loop.** The processor never halts: between vertical sync
//!    pulses (`FDA0h` bit 0) it runs 16-dword Main RAM ALU work slices across a
//!    4 KiB buffer (`00_1000h`–`00_1FFFh`) and mixes the free-running
//!    microsecond counter (`0026h`). On each vertical sync it increments the
//!    field counter (`00_0800h`), advances Layer 0 `FA0`, advances global sprite
//!    X offset (`reg 2`), touches linear VRAM and Sprite RAM (`FLIP_Y` on entry
//!    960), and updates FM channel 0 F-num low.
//!
//! Hardware behaviour follows the repository specs (`official`, `consensus`,
//! `inferred`, `single-source (FMT)` and `single-source (Geartowns)` where
//! noted in `top-marty`; U-4701, U-4702, U-4705–U-4707, U-4747, U-4749).
//!
//! # References
//!
//! - `crates/top-session/src/marty/mod.rs:52-65,109-160,213-295,409-440`.
//! - `crates/top-session/src/marty/present.rs:97-149`.
//! - `crates/top-machine-marty/src/board.rs:344-419,561-715`,
//!   `crates/top-machine-marty/src/video.rs:144-347`.
//! - `crates/top-marty/src/clock.rs:8-44`, `crates/top-marty/src/map.rs:28-40,175-215`,
//!   `crates/top-marty/src/port.rs:88-127`.
//! - `crates/top-marty/src/video/crtc.rs:14-60,227-575`,
//!   `crates/top-marty/src/video/output.rs:116-270`,
//!   `crates/top-marty/src/sprite.rs:19-62,191-365`,
//!   `crates/top-marty/src/sprite/entry.rs:18-145`.
//! - `crates/top-marty/src/fm.rs:11-26,144-169`,
//!   `crates/top-marty/src/pcm.rs:101-190`,
//!   `crates/top-marty/src/mixer.rs:18-40,360-520`.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::marty::{
    Battery, Buttons, Enhancements, FillProfile, Launch, Model, Part, PowerOn, RamSize, Roms,
    Start, Unit, blank_serial_rom,
};
use top_host_api::{
    AudioSink, CoreSession, ExecutionReport, PcmBatch,
    clock::{CivilTime, ClockSource},
};
use top_runtime::performance::{self, Stage};
use top_session::{marty::MartySession, save_set::SaveSet};

use super::{Options, Report, Row, frame_with_audio, save_and_compare};

const WIDTH: u32 = 256;
const HEIGHT: u32 = 240;

/// Grid ticks per television field (`262.5 * 1560 * 1408` at 34.56 GHz).
const FIELD_TICKS: u64 = 576_576_000;
/// Exact nominal field duration in milliseconds (`576_576_000 * 1000 / 34_560_000_000 = 1001/60`).
const FIELD_MS: f64 = 1001.0 / 60.0;
/// Grid ticks per 48 kHz host PCM frame (`34_560_000_000 / 48_000`).
const HOST_SAMPLE_TICKS: u64 = 720_000;

/// ROM window at `0F_8000h`–`0F_FFFFh` maps to System ROM offset `3_8000h`–`3_FFFFh`.
const ROM_WINDOW_OFFSET: usize = 0x3_8000;
const PROGRAM_ROM_OFFSET: usize = ROM_WINDOW_OFFSET + 0x1000;
#[cfg(test)]
const PROGRAM_LOAD_ADDR: u32 = 0x0001_0000;
const PROGRAM_MAX_BYTES: usize = 0x800;

const SPRITE_TABLE_ROM_OFFSET: usize = ROM_WINDOW_OFFSET + 0x2000;
const SPRITE_TABLE_LINEAR: u32 = 0x000f_a000;
const COLOUR_TABLE_ROM_OFFSET: usize = ROM_WINDOW_OFFSET + 0x2200;
const COLOUR_TABLE_LINEAR: u32 = 0x000f_a200;
const FM_TABLE_ROM_OFFSET: usize = ROM_WINDOW_OFFSET + 0x2220;
const FM_TABLE_LINEAR: u32 = 0x000f_a220;
const CRTC_TABLE_ROM_OFFSET: usize = ROM_WINDOW_OFFSET + 0x2260;
const CRTC_TABLE_LINEAR: u32 = 0x000f_a260;

/// Main RAM addresses owned by the guest benchmark program.
const FIELD_COUNT_ADDR: u32 = 0x0000_0800;
const WORK_ACCUM_ADDR: u32 = 0x0000_0808;
const WORK_BUFFER_ADDR: u32 = 0x0000_1000;

/// 32-bit x86 general register indices.
const EAX: u8 = 0;
const ECX: u8 = 1;
const EDX: u8 = 2;
const EBX: u8 = 3;
const ESI: u8 = 6;
const EDI: u8 = 7;

/// 16-bit real-mode bootstrap at `F800:0000` (`0F_8000h`): load flat GDT,
/// enter protected mode and far-jump to `0008:000F_8140`.
const BOOT16: [u8; 23] = [
    0xfa, // CLI
    0x2e, 0x0f, 0x01, 0x16, 0x20, 0x01, // LGDT CS:[0120h]
    0x0f, 0x20, 0xc0, // MOV EAX, CR0
    0x0c, 0x01, // OR AL, 1
    0x0f, 0x22, 0xc0, // MOV CR0, EAX
    0x66, 0xea, 0x40, 0x81, 0x0f, 0x00, 0x08, 0x00, // JMP FAR 0008:000F_8140
];

/// Three-entry flat GDT at `0F_8100h`: null, 32-bit flat code, 32-bit flat data.
const GDT: [u8; 24] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 0x00: null
    0xff, 0xff, 0x00, 0x00, 0x00, 0x9a, 0xcf, 0x00, // 0x08: 32-bit flat code
    0xff, 0xff, 0x00, 0x00, 0x00, 0x92, 0xcf, 0x00, // 0x10: 32-bit flat data
];

/// GDTR pseudo-descriptor at `0F_8120h`: limit 23, base `000F_8100h`.
const GDTR: [u8; 6] = [23, 0, 0x00, 0x81, 0x0f, 0x00];

/// 32-bit protected-mode stage-2 loader at `0F_8140h`: load flat data
/// segments, copy 2 KiB from `0F_9000h` to Main RAM `01_0000h`, and jump there.
const STAGE2: [u8; 40] = [
    0x66, 0xb8, 0x10, 0x00, // MOV AX, 0010h
    0x8e, 0xd8, // MOV DS, AX
    0x8e, 0xc0, // MOV ES, AX
    0x8e, 0xd0, // MOV SS, AX
    0xbc, 0x00, 0xf0, 0x00, 0x00, // MOV ESP, 0000_F000h
    0xfc, // CLD
    0xbe, 0x00, 0x90, 0x0f, 0x00, // MOV ESI, 000F_9000h
    0xbf, 0x00, 0x00, 0x01, 0x00, // MOV EDI, 0001_0000h
    0xb9, 0x00, 0x02, 0x00, 0x00, // MOV ECX, 0200h (512 dwords = 2 KiB)
    0xf3, 0xa5, // REP MOVSD
    0xea, 0x00, 0x00, 0x01, 0x00, 0x08, 0x00, // JMP FAR 0008:0001_0000
];

/// CRTC registers for a 15 kHz 256 × 240 two-layer picture (`LO0 = 20h` for
/// 4-bit Layer 0, `LO1 = 80h` for 16-bit Layer 1 sprite buffer).
const CRTC_SETUP: [(u8, u16); 22] = [
    (0x00, 134),    // HSW1
    (0x04, 1819),   // HST (1820 clocks at 315/11 MHz = exact television line)
    (0x05, 6),      // VST1
    (0x08, 524),    // VST
    (0x09, 300),    // HDS0
    (0x0a, 556),    // HDE0 (256 dots)
    (0x0b, 300),    // HDS1
    (0x0c, 556),    // HDE1 (256 dots)
    (0x0d, 30),     // VDS0 (line 15)
    (0x0e, 510),    // VDE0 (line 255 -> 240 lines)
    (0x0f, 30),     // VDS1 (line 15)
    (0x10, 510),    // VDE1 (line 255 -> 240 lines)
    (0x11, 0),      // FA0
    (0x12, 300),    // HAJ0
    (0x14, 0x20),   // LO0 (32 units * 4 bytes = 128 bytes/line)
    (0x15, 0),      // FA1
    (0x16, 300),    // HAJ1
    (0x18, 0x80),   // LO1 (128 units * 4 bytes = 512 bytes/line)
    (0x1b, 0),      // ZOOM (1x1 both layers)
    (0x1d, 0),      // CR1 (dot clock 0: 315/11 MHz)
    (0x1e, 0),      // FR
    (0x1c, 0x8030), // CR0 (START | layer 0 carry | layer 1 carry)
];

/// YM3438 channel 0 setup: sustained 4-operator Algorithm 4 tone (L+R on).
const FM_SETUP: [(u8, u8); 29] = [
    (0x30, 0x01), // Op 1 DT/MUL = 1
    (0x34, 0x02), // Op 3 DT/MUL = 2
    (0x38, 0x01), // Op 2 DT/MUL = 1
    (0x3c, 0x01), // Op 4 DT/MUL = 1
    (0x40, 0x20), // Op 1 TL
    (0x44, 0x20), // Op 3 TL
    (0x48, 0x10), // Op 2 TL
    (0x4c, 0x08), // Op 4 TL
    (0x50, 0x1f), // Op 1 KS/AR = 31 (instant attack)
    (0x54, 0x1f), // Op 3 KS/AR = 31
    (0x58, 0x1f), // Op 2 KS/AR = 31
    (0x5c, 0x1f), // Op 4 KS/AR = 31
    (0x60, 0x00), // Op 1 AM/D1R = 0 (sustained)
    (0x64, 0x00), // Op 3 AM/D1R = 0
    (0x68, 0x00), // Op 2 AM/D1R = 0
    (0x6c, 0x00), // Op 4 AM/D1R = 0
    (0x70, 0x00), // Op 1 D2R = 0
    (0x74, 0x00), // Op 3 D2R = 0
    (0x78, 0x00), // Op 2 D2R = 0
    (0x7c, 0x00), // Op 4 D2R = 0
    (0x80, 0x0f), // Op 1 SL=0, RR=15
    (0x84, 0x0f), // Op 3 SL=0, RR=15
    (0x88, 0x0f), // Op 2 SL=0, RR=15
    (0x8c, 0x0f), // Op 4 SL=0, RR=15
    (0xb0, 0x34), // FB=6, ALG=4
    (0xb4, 0xc0), // L+R enabled
    (0xa4, 0x22), // Block 4, F-num high = 2
    (0xa0, 0x80), // F-num low = 0x80
    (0x28, 0xf0), // Key-on all 4 operators of channel 0
];

/// Tiny 32-bit flat protected-mode x86 emitter for the synthetic program.
#[derive(Default)]
struct Asm32 {
    bytes: Vec<u8>,
}

impl Asm32 {
    fn pos(&self) -> usize {
        self.bytes.len()
    }

    fn mov_r32_imm32(&mut self, reg: u8, imm: u32) {
        assert!(reg < 8);
        self.bytes.push(0xb8 | reg);
        self.bytes.extend(imm.to_le_bytes());
    }

    fn mov_al_imm8(&mut self, value: u8) {
        self.bytes.extend([0xb0, value]);
    }

    fn out_dx_al(&mut self) {
        self.bytes.push(0xee);
    }

    fn out_imm8_al(&mut self, port: u8) {
        self.bytes.extend([0xe6, port]);
    }

    fn in_al_dx(&mut self) {
        self.bytes.push(0xec);
    }

    fn in_ax_dx(&mut self) {
        self.bytes.extend([0x66, 0xed]);
    }

    fn out8(&mut self, port: u16, value: u8) {
        self.mov_r32_imm32(EDX, u32::from(port));
        self.mov_al_imm8(value);
        self.out_dx_al();
    }

    fn mov_al_mem_esi(&mut self, disp: u8) {
        if disp == 0 {
            self.bytes.extend([0x8a, 0x06]);
        } else {
            self.bytes.extend([0x8a, 0x46, disp]);
        }
    }

    fn mov_eax_mem_edi(&mut self) {
        self.bytes.extend([0x8b, 0x07]);
    }

    fn mov_mem_edi_eax(&mut self, disp: u8) {
        if disp == 0 {
            self.bytes.extend([0x89, 0x07]);
        } else {
            self.bytes.extend([0x89, 0x47, disp]);
        }
    }

    fn mov_mem_edi_edx(&mut self, disp: u8) {
        self.bytes.extend([0x89, 0x57, disp]);
    }

    fn mov_mem_edi_al(&mut self) {
        self.bytes.extend([0x88, 0x07]);
    }

    fn mov_eax_mem_abs(&mut self, addr: u32) {
        self.bytes.push(0xa1);
        self.bytes.extend(addr.to_le_bytes());
    }

    fn mov_mem_abs_eax(&mut self, addr: u32) {
        self.bytes.push(0xa3);
        self.bytes.extend(addr.to_le_bytes());
    }

    fn mov_ax_mem_abs(&mut self, addr: u32) {
        self.bytes.extend([0x66, 0xa1]);
        self.bytes.extend(addr.to_le_bytes());
    }

    fn mov_mem_abs_ax(&mut self, addr: u32) {
        self.bytes.extend([0x66, 0xa3]);
        self.bytes.extend(addr.to_le_bytes());
    }

    fn mov_mem_abs_ebx(&mut self, addr: u32) {
        self.bytes.extend([0x89, 0x1d]);
        self.bytes.extend(addr.to_le_bytes());
    }

    fn inc_mem_abs_dword(&mut self, addr: u32) {
        self.bytes.extend([0xff, 0x05]);
        self.bytes.extend(addr.to_le_bytes());
    }

    fn rep_movsd(&mut self) {
        self.bytes.extend([0xf3, 0xa5]);
    }

    fn rep_stosd(&mut self) {
        self.bytes.extend([0xf3, 0xab]);
    }

    fn rep_stosb(&mut self) {
        self.bytes.extend([0xf3, 0xaa]);
    }

    fn add_r32_imm8(&mut self, reg: u8, imm: u8) {
        assert!(reg < 8 && imm < 0x80);
        self.bytes.extend([0x83, 0xc0 | reg, imm]);
    }

    fn add_edi_esi(&mut self) {
        self.bytes.extend([0x01, 0xf7]);
    }

    fn add_eax_ebx(&mut self) {
        self.bytes.extend([0x01, 0xd8]);
    }

    fn and_eax_imm32(&mut self, imm: u32) {
        self.bytes.push(0x25);
        self.bytes.extend(imm.to_le_bytes());
    }

    fn and_esi_imm32(&mut self, imm: u32) {
        self.bytes.extend([0x81, 0xe6]);
        self.bytes.extend(imm.to_le_bytes());
    }

    fn or_al_imm8(&mut self, imm: u8) {
        self.bytes.extend([0x0c, imm]);
    }

    fn xor_eax_ecx(&mut self) {
        self.bytes.extend([0x31, 0xc8]);
    }

    fn xor_ebx_eax(&mut self) {
        self.bytes.extend([0x31, 0xc3]);
    }

    fn xor_eax_imm32(&mut self, imm: u32) {
        self.bytes.push(0x35);
        self.bytes.extend(imm.to_le_bytes());
    }

    fn rol_eax_imm8(&mut self, count: u8) {
        self.bytes.extend([0xc1, 0xc0, count]);
    }

    fn shl_al_imm8(&mut self, count: u8) {
        self.bytes.extend([0xc0, 0xe0, count]);
    }

    fn dec_r32(&mut self, reg: u8) {
        assert!(reg < 8);
        self.bytes.push(0x48 | reg);
    }

    fn test_al_imm8(&mut self, imm: u8) {
        self.bytes.extend([0xa8, imm]);
    }

    fn rel32(target: usize, after: usize) -> [u8; 4] {
        let target = u32::try_from(target).expect("32-bit target fits");
        let after = u32::try_from(after).expect("32-bit origin fits");
        target.wrapping_sub(after).to_le_bytes()
    }

    fn jnz_back(&mut self, target: usize) {
        let after = self.pos() + 6;
        self.bytes.extend([0x0f, 0x85]);
        self.bytes.extend(Self::rel32(target, after));
    }

    fn jnz_forward(&mut self) -> usize {
        self.bytes.extend([0x0f, 0x85, 0, 0, 0, 0]);
        self.bytes.len() - 4
    }

    fn patch_rel32(&mut self, patch_pos: usize) {
        let target = self.bytes.len();
        let rel = Self::rel32(target, patch_pos + 4);
        self.bytes[patch_pos..patch_pos + 4].copy_from_slice(&rel);
    }

    fn jmp_back(&mut self, target: usize) {
        let after = self.pos() + 5;
        self.bytes.push(0xe9);
        self.bytes.extend(Self::rel32(target, after));
    }

    /// Waits at least `microseconds` using the 1 µs wait port (`006Ch`).
    /// Clobbers `ECX` and flags only.
    fn pause_us(&mut self, microseconds: u8) {
        self.mov_r32_imm32(ECX, u32::from(microseconds));
        let loop_pc = self.pos();
        self.out_imm8_al(0x6c);
        self.dec_r32(ECX);
        self.jnz_back(loop_pc);
    }

    fn copy_dwords(&mut self, src: u32, dst: u32, dwords: u32) {
        self.mov_r32_imm32(ESI, src);
        self.mov_r32_imm32(EDI, dst);
        self.mov_r32_imm32(ECX, dwords);
        self.rep_movsd();
    }

    fn fill_dwords(&mut self, dst: u32, dwords: u32, value: u32) {
        self.mov_r32_imm32(EDI, dst);
        self.mov_r32_imm32(ECX, dwords);
        self.mov_r32_imm32(EAX, value);
        self.rep_stosd();
    }
}

/// 64 non-overlapping 16 × 16 sprites (`entries 960..1024`) arranged in an
/// 8 × 8 grid alternating 4-bit colour-table and direct 16-bit `FLIP_X` modes.
fn sprite_entries() -> Vec<u8> {
    let mut table = Vec::with_capacity(64 * 8);
    for row in 0..8_u16 {
        for col in 0..8_u16 {
            let x = 8 + col * 30;
            let y = 16 + row * 26;
            let (attr, colour) = if (row + col) % 2 == 0 {
                // ADD_OFFSETS | pattern 128; TABLE | colour table 256.
                (0x8080_u16, 0x8100_u16)
            } else {
                // ADD_OFFSETS | FLIP_X | pattern 132; direct 16-bit opaque.
                (0xa084_u16, 0x0000_u16)
            };
            for word in [x, y, attr, colour] {
                table.extend(word.to_le_bytes());
            }
        }
    }
    table
}

/// 16-entry colour table 256 for 4-bit sprites: index 1 bright red, index 2
/// bright yellow (15-bit GRB: green 14..10, red 9..5, blue 4..0).
fn colour_table() -> [u8; 32] {
    let mut words = [0_u16; 16];
    words[1] = 0x03e0; // Red -> 0x00FF_0000
    words[2] = 0x7fe0; // Yellow -> 0x00FF_FF00
    let mut bytes = [0_u8; 32];
    for (slot, word) in bytes.chunks_exact_mut(2).zip(words) {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

fn emit_video_setup(asm: &mut Asm32) {
    // Two-layer mode (Layer 0 = 4-bit, Layer 1 = 16-bit), Layer 1 in front,
    // palette ports mapped to Layer 0's 16-colour bank.
    asm.out8(0x0448, 0x00);
    asm.out8(0x044a, 0x1d);
    asm.out8(0x0448, 0x01);
    asm.out8(0x044a, 0x01);

    // Layer 0 palette entries 0..3 (ports FD92h = B, FD94h = R, FD96h = G).
    for (index, blue, red, green) in [
        (0_u8, 0x40_u8, 0x10_u8, 0x20_u8), // 0x0011_2244 dark navy
        (1, 0x80, 0x20, 0x70),             // 0x0022_7788 teal
        (2, 0x30, 0x20, 0x60),             // 0x0022_6633 forest green
        (3, 0x20, 0xc0, 0x80),             // 0x00CC_8822 amber
    ] {
        asm.out8(0xfd90, index);
        asm.out8(0xfd92, blue);
        asm.out8(0xfd94, red);
        asm.out8(0xfd96, green);
    }

    // Fill 244 lines of Layer 0 VRAM (31,232 bytes = 1,952 × 16-byte groups)
    // with a 16-pixel repeating pattern (8 px alternating 0/1, then 8 px 2/3).
    asm.mov_r32_imm32(EDI, 0x00a0_0000);
    asm.mov_r32_imm32(ECX, 1_952);
    asm.mov_r32_imm32(EAX, 0x1010_1010);
    asm.mov_r32_imm32(EDX, 0x3232_3232);
    let bg_loop = asm.pos();
    asm.mov_mem_edi_eax(0);
    asm.mov_mem_edi_edx(4);
    asm.mov_mem_edi_eax(8);
    asm.mov_mem_edi_edx(12);
    asm.add_r32_imm8(EDI, 16);
    asm.dec_r32(ECX);
    asm.jnz_back(bg_loop);

    // Transparent (bit 15 = 1) 2-line clear pattern for both Page 1 halves.
    asm.fill_dwords(0x00a4_0000, 256, 0x8000_8000);
    asm.fill_dwords(0x00a6_0000, 256, 0x8000_8000);

    // Copy 64 sprite entries (`960..1024`) and colour table 256 into Sprite RAM.
    asm.copy_dwords(SPRITE_TABLE_LINEAR, 0x00c0_1e00, 128);
    asm.copy_dwords(COLOUR_TABLE_LINEAR, 0x00c0_2000, 8);
    // Pattern 128 (4-bit, 128 bytes): alternating palette indices 1 and 2.
    asm.fill_dwords(0x00c0_4000, 32, 0x2121_2121);
    // Pattern 132 (direct 16-bit, 512 bytes): alternating cyan (7C1Fh) and magenta (03FFh).
    asm.fill_dwords(0x00c0_4200, 128, 0x03ff_7c1f);

    // Enable sprite engine starting at entry 960 (0x3C0 -> 64 entries/field).
    for (reg, value) in [
        (0_u8, 0xc0_u8),
        (1, 0x83),
        (2, 0),
        (3, 0),
        (4, 0),
        (5, 0),
        (6, 0),
    ] {
        asm.out8(0x0450, reg);
        asm.out8(0x0452, value);
    }

    // Program CRTC from the 22-entry table at CRTC_TABLE_LINEAR.
    asm.mov_r32_imm32(ESI, CRTC_TABLE_LINEAR);
    asm.mov_r32_imm32(
        ECX,
        u32::try_from(CRTC_SETUP.len()).expect("CRTC setup count fits"),
    );
    let crtc_loop = asm.pos();
    asm.mov_al_mem_esi(0);
    asm.mov_r32_imm32(EDX, 0x0440);
    asm.out_dx_al();
    asm.mov_al_mem_esi(1);
    asm.mov_r32_imm32(EDX, 0x0442);
    asm.out_dx_al();
    asm.mov_al_mem_esi(2);
    asm.mov_r32_imm32(EDX, 0x0443);
    asm.out_dx_al();
    asm.add_r32_imm8(ESI, 4);
    asm.dec_r32(ECX);
    asm.jnz_back(crtc_loop);

    // Enable both layers.
    asm.out8(0xfda0, 0x0f);
}

fn emit_sound_setup(asm: &mut Asm32) {
    // Open FM and PCM gates and master output gate.
    asm.out8(0x04d5, 0x03);
    asm.out8(0x04ec, 0x40);

    // Program YM3438 channel 0 from FM_TABLE_LINEAR with 5 µs / 35 µs waits.
    asm.mov_r32_imm32(ESI, FM_TABLE_LINEAR);
    asm.mov_r32_imm32(
        EBX,
        u32::try_from(FM_SETUP.len()).expect("FM setup count fits"),
    );
    let fm_loop = asm.pos();
    asm.mov_al_mem_esi(0);
    asm.mov_r32_imm32(EDX, 0x04d8);
    asm.out_dx_al();
    asm.pause_us(5);
    asm.mov_al_mem_esi(1);
    asm.mov_r32_imm32(EDX, 0x04da);
    asm.out_dx_al();
    asm.pause_us(35);
    asm.add_r32_imm8(ESI, 2);
    asm.dec_r32(EBX);
    asm.jnz_back(fm_loop);

    // Program RF5C68 wave bank 0 using byte stores (wave RAM takes low byte only).
    asm.out8(0x04f7, 0x00);
    asm.mov_r32_imm32(EDI, 0x00f8_0000);
    asm.mov_r32_imm32(ECX, 16);
    asm.mov_al_imm8(0xd0); // +80 positive half-cycle
    asm.rep_stosb();
    asm.mov_r32_imm32(ECX, 16);
    asm.mov_al_imm8(0x50); // -80 negative half-cycle
    asm.rep_stosb();
    asm.mov_al_imm8(0xff); // loop marker at offset 32
    asm.mov_mem_edi_al();

    // Channel 0: left-heavy (pan L=15, R=4), FD=0800h (~651 Hz).
    asm.out8(0x04f7, 0x40);
    for (port, value) in (0x04f0_u16..).zip([0xe0_u8, 0x4f, 0x00, 0x08, 0x00, 0x00, 0x00]) {
        asm.out8(port, value);
    }
    // Channel 1: right-heavy (pan L=4, R=15), FD=0C00h (~977 Hz).
    asm.out8(0x04f7, 0x41);
    for (port, value) in (0x04f0_u16..).zip([0xe0_u8, 0xf4, 0x00, 0x0c, 0x00, 0x00, 0x00]) {
        asm.out8(port, value);
    }
    // Enable channels 0 and 1 (active-low) and turn the PCM chip on.
    asm.out8(0x04f8, 0xfc);
    asm.out8(0x04f7, 0xc0);
}

fn emit_main_loop(asm: &mut Asm32) {
    // Initialize scratch variables and seed the 4 KiB Main RAM work buffer.
    asm.mov_r32_imm32(EAX, 0);
    asm.mov_mem_abs_eax(FIELD_COUNT_ADDR);
    asm.mov_mem_abs_eax(WORK_ACCUM_ADDR);
    asm.fill_dwords(WORK_BUFFER_ADDR, 1_024, 0x1357_9bdf);
    asm.mov_r32_imm32(ESI, 0);
    asm.mov_r32_imm32(EBX, 0x2468_ace1);

    let main_loop = asm.pos();
    // Poll VSync (port FDA0h bit 0).
    asm.mov_r32_imm32(EDX, 0xfda0);
    asm.in_al_dx();
    asm.test_al_imm8(0x01);
    let to_vsync = asm.jnz_forward();

    // Active 386SX work slice: 16 dwords (64 bytes, ~31 µs << 191 µs VSync).
    asm.mov_r32_imm32(EDI, WORK_BUFFER_ADDR);
    asm.add_edi_esi();
    asm.mov_r32_imm32(ECX, 16);
    let work_inner = asm.pos();
    asm.mov_eax_mem_edi();
    asm.add_eax_ebx();
    asm.rol_eax_imm8(3);
    asm.xor_eax_ecx();
    asm.mov_mem_edi_eax(0);
    asm.xor_ebx_eax();
    asm.add_r32_imm8(EDI, 4);
    asm.dec_r32(ECX);
    asm.jnz_back(work_inner);

    asm.add_r32_imm8(ESI, 64);
    asm.and_esi_imm32(0x0fff);
    asm.mov_r32_imm32(EDX, 0x0026);
    asm.in_ax_dx();
    asm.xor_ebx_eax();
    asm.mov_mem_abs_ebx(WORK_ACCUM_ADDR);
    asm.jmp_back(main_loop);

    // Per-field vertical sync update.
    asm.patch_rel32(to_vsync);
    asm.inc_mem_abs_dword(FIELD_COUNT_ADDR);

    // Advance Layer 0 horizontal scroll FA0 = field_count & 0x1F.
    asm.out8(0x0440, 0x11);
    asm.mov_eax_mem_abs(FIELD_COUNT_ADDR);
    asm.and_eax_imm32(0x1f);
    asm.mov_r32_imm32(EDX, 0x0442);
    asm.out_dx_al();
    asm.out8(0x0443, 0x00);

    // Advance sprite global X offset (register 2) = field_count & 0x0F.
    asm.out8(0x0450, 0x02);
    asm.mov_eax_mem_abs(FIELD_COUNT_ADDR);
    asm.and_eax_imm32(0x0f);
    asm.mov_r32_imm32(EDX, 0x0452);
    asm.out_dx_al();

    // Touch linear VRAM and toggle FLIP_Y on sprite entry 960 in Sprite RAM.
    asm.mov_ax_mem_abs(0x00a0_0000);
    asm.xor_ebx_eax();
    asm.mov_ax_mem_abs(0x00c0_1e04);
    asm.xor_eax_imm32(0x1000);
    asm.mov_mem_abs_ax(0x00c0_1e04);

    // Modulate YM3438 channel 0 F-num low = 0x80 | ((field_count & 7) << 3).
    asm.out8(0x04d8, 0xa0);
    asm.pause_us(5);
    asm.mov_eax_mem_abs(FIELD_COUNT_ADDR);
    asm.and_eax_imm32(0x07);
    asm.shl_al_imm8(3);
    asm.or_al_imm8(0x80);
    asm.mov_r32_imm32(EDX, 0x04da);
    asm.out_dx_al();
    asm.pause_us(35);

    // Wait for VSync to fall before resuming Main RAM work slices.
    let wait_vsync_end = asm.pos();
    asm.mov_r32_imm32(EDX, 0xfda0);
    asm.in_al_dx();
    asm.test_al_imm8(0x01);
    asm.jnz_back(wait_vsync_end);
    asm.jmp_back(main_loop);
}

fn system_rom() -> Vec<u8> {
    let mut asm = Asm32::default();
    emit_video_setup(&mut asm);
    emit_sound_setup(&mut asm);
    emit_main_loop(&mut asm);
    assert!(
        asm.bytes.len() <= PROGRAM_MAX_BYTES,
        "Marty benchmark program ({} bytes) exceeded {PROGRAM_MAX_BYTES}-byte stage-2 copy window",
        asm.bytes.len()
    );

    let mut rom = vec![0_u8; Part::System.size()];
    // Reset vector at FF_FFF0h: far jump to F800:0000 (0F_8000h).
    rom[0x3_fff0..0x3_fff5].copy_from_slice(&[0xea, 0x00, 0x00, 0x00, 0xf8]);
    rom[ROM_WINDOW_OFFSET..][..BOOT16.len()].copy_from_slice(&BOOT16);
    rom[ROM_WINDOW_OFFSET + 0x100..][..GDT.len()].copy_from_slice(&GDT);
    rom[ROM_WINDOW_OFFSET + 0x120..][..GDTR.len()].copy_from_slice(&GDTR);
    rom[ROM_WINDOW_OFFSET + 0x140..][..STAGE2.len()].copy_from_slice(&STAGE2);
    rom[PROGRAM_ROM_OFFSET..][..asm.bytes.len()].copy_from_slice(&asm.bytes);

    let sprites = sprite_entries();
    rom[SPRITE_TABLE_ROM_OFFSET..][..sprites.len()].copy_from_slice(&sprites);
    let table = colour_table();
    rom[COLOUR_TABLE_ROM_OFFSET..][..table.len()].copy_from_slice(&table);

    let mut fm_bytes = Vec::with_capacity(FM_SETUP.len() * 2);
    for (reg, value) in FM_SETUP {
        fm_bytes.extend([reg, value]);
    }
    rom[FM_TABLE_ROM_OFFSET..][..fm_bytes.len()].copy_from_slice(&fm_bytes);

    let mut crtc_bytes = Vec::with_capacity(CRTC_SETUP.len() * 4);
    for (reg, value) in CRTC_SETUP {
        let [low, high] = value.to_le_bytes();
        crtc_bytes.extend([reg, low, high, 0]);
    }
    rom[CRTC_TABLE_ROM_OFFSET..][..crtc_bytes.len()].copy_from_slice(&crtc_bytes);
    rom
}

fn boot(system: &[u8]) -> Result<MartySession, String> {
    let zeros = vec![0_u8; Part::Os.size()];
    let roms = Roms::for_model(Model::Console, |part| match part {
        Part::System => Some(system),
        part => Some(&zeros[..part.size()]),
    })
    .map_err(|part| format!("Marty benchmark ROM set missing {part:?}"))?;
    let launch = Launch {
        ram: RamSize::Standard,
        roms,
        serial_rom: blank_serial_rom(),
        battery: Battery::default(),
        clock: Start::Date(CivilTime::Y2000),
        floppy: None,
        units: [Unit::Console(Buttons::NONE), Unit::Empty],
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
        enhancements: Enhancements::STOCK,
    };
    MartySession::boot(
        launch,
        ClockSource::Fixed,
        NonZeroU64::MIN,
        SaveSet::sealed(),
    )
    .map_err(|error| format!("Marty benchmark launch: {error:?}"))
}

const fn audio_position(edge: u64) -> u64 {
    edge.saturating_sub(1) / HOST_SAMPLE_TICKS
}

#[derive(Default)]
struct Audio {
    next: u64,
    invalid: bool,
}

impl AudioSink for Audio {
    fn push(&mut self, pcm: PcmBatch<'_>) {
        self.invalid |= pcm.first != self.next
            || pcm.rate.numerator != 48_000
            || pcm.rate.denominator != NonZeroU64::MIN;
        self.next += black_box(pcm.frames).len() as u64;
    }
}

fn fields(
    session: &mut MartySession,
    audio: &mut Audio,
    count: u32,
    require_full: bool,
) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..count {
        let picture = frame_with_audio(session, audio)?;
        if picture.pixels.len() != (picture.width as usize) * (picture.height as usize) * 4 {
            return Err("incomplete Marty picture buffer".into());
        }
        if require_full && (picture.width, picture.height) != (WIDTH, HEIGHT) {
            return Err(format!(
                "unexpected Marty picture dimensions: {}x{}",
                picture.width, picture.height
            ));
        }
        width = picture.width;
        if audio.invalid || audio.next != audio_position(session.cut().edge) {
            return Err("incomplete Marty audio".into());
        }
        if require_full && session.digests().is_none() {
            return Err("incomplete Marty field digests".into());
        }
    }
    Ok(width)
}

pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let rom = system_rom();
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let mut session = boot(&rom)?;
    if session.execution() != Some(ExecutionReport::EXACT) {
        return Err("Marty benchmark requires Exact".into());
    }
    let mut audio = Audio::default();
    fields(&mut session, &mut audio, opts.warmup, false)?;
    let start = session.cut().edge;
    let root = Stage::Presentation;
    let (width, sample) = performance::measure(!opts.wall_only, root, |_| {
        fields(&mut session, &mut audio, opts.fields, true)
    });
    let width = width?;
    let ticks = session.cut().edge - start;
    if ticks != u64::from(opts.fields) * FIELD_TICKS {
        return Err("unexpected Marty field duration".into());
    }
    let hz = MartySession::ticks_per_second().get();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let instructions_per_second = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    let milliseconds_per_field =
        sample.wall[root as usize].as_secs_f64() * 1000.0 / f64::from(opts.fields);
    let name = format!("Exact ({})", opts.workload);
    println!(
        "{name}  {} host instr/emu s · {milliseconds_per_field:.3} ms/field · {:.2}x real time",
        instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string()),
        FIELD_MS / milliseconds_per_field
    );
    let row = Row {
        instructions_per_second,
        host_instructions,
        work: ticks,
        milliseconds_per_field,
        budget: None,
    };
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: sha1.clone(),
        firmware_sha1: Some(sha1),
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width,
        vdp_columns: 0,
        state: session.state_hash().map_err(|error| format!("{error:?}"))?,
        plain_instructions_per_second: instructions_per_second,
        plain_ms_per_field: milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(name, row)]),
    };
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::marty::CpuMode;
    use top_host_api::PixelFormat;

    #[derive(Default)]
    struct Samples(Vec<[i16; 2]>);

    impl AudioSink for Samples {
        fn push(&mut self, pcm: PcmBatch<'_>) {
            self.0.extend_from_slice(pcm.frames);
        }
    }

    fn pixels(frame: &top_host_api::FrameRef<'_>) -> Vec<u32> {
        frame
            .pixels
            .chunks_exact(4)
            .map(|p| u32::from_ne_bytes(p.try_into().unwrap()) & 0x00ff_ffff)
            .collect()
    }

    fn read_u32(ram: &[u8], addr: u32) -> u32 {
        let base = addr as usize;
        u32::from_le_bytes(ram[base..base + 4].try_into().unwrap())
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn marty_renders_two_layers_sprites_and_fm_pcm_stereo_in_protected_mode() {
        let rom = system_rom();
        let mut session = boot(&rom).unwrap();
        assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
        let fps = session.av_info().fps;
        assert_eq!(fps.numerator, MartySession::ticks_per_second().get());
        assert_eq!(fps.denominator.get(), FIELD_TICKS);
        let expected_ms = FIELD_TICKS as f64 * 1000.0 / fps.numerator as f64;
        assert!((FIELD_MS - expected_ms).abs() < 1e-12);

        // Three warmup fields guarantee setup, the first 64-sprite half draw,
        // and the first half-flip have completed before sampling Layer 1.
        fields(&mut session, &mut Audio::default(), 3, false).unwrap();

        let mut digests = Vec::new();
        let mut corner_colours = Vec::new();
        let mut prev_field_count =
            read_u32(session.system().machine().main_ram(), FIELD_COUNT_ADDR);
        let mut prev_work_accum = read_u32(session.system().machine().main_ram(), WORK_ACCUM_ADDR);

        for _ in 0..2 {
            let mut sound = Samples::default();
            let frame = frame_with_audio(&mut session, &mut sound).unwrap();
            assert_eq!(frame.format, PixelFormat::Xrgb8888);
            assert_eq!(
                (frame.width, frame.height, frame.pitch),
                (WIDTH, HEIGHT, WIDTH * 4)
            );
            let rgb = pixels(&frame);
            assert_eq!(rgb.len(), (WIDTH * HEIGHT) as usize);
            corner_colours.push(rgb[0]);

            // Layer 0 4-bit background stripes (all four palette colours).
            for bg in [0x0011_2244, 0x0022_7788, 0x0022_6633, 0x00cc_8822] {
                assert!(rgb.contains(&bg), "missing Layer 0 colour {bg:#08x}");
            }
            // Layer 1 64 non-overlapping 16x16 sprites: 32 colour-table sprites
            // (red/yellow) and 32 direct 16-bit sprites (cyan/magenta).
            for (sprite_colour, label) in [
                (0x00ff_0000, "colour-table red"),
                (0x00ff_ff00, "colour-table yellow"),
                (0x0000_ffff, "direct 16-bit cyan"),
                (0x00ff_00ff, "direct 16-bit magenta"),
            ] {
                let count = rgb.iter().filter(|&&c| c == sprite_colour).count();
                assert_eq!(count, 32 * 128, "unexpected pixel count for {label}");
            }

            // 48 kHz stereo PCM from YM3438 FM + RF5C68 2-channel PCM.
            assert!((800..=801).contains(&sound.0.len()), "{}", sound.0.len());
            assert!(sound.0.iter().any(|&pair| pair[0] != 0 || pair[1] != 0));
            assert!(sound.0.iter().any(|&pair| pair[0] != pair[1]));

            let machine = session.system().machine();
            let cpu = machine.processor();
            assert_eq!(cpu.registers.mode(), CpuMode::Protected);
            assert!(!cpu.is_halted());
            let program_end = PROGRAM_LOAD_ADDR
                + u32::try_from(PROGRAM_MAX_BYTES).expect("program window fits in u32");
            assert!(
                (PROGRAM_LOAD_ADDR..program_end).contains(&cpu.registers.eip),
                "unexpected EIP {:#010x}",
                cpu.registers.eip
            );

            let field_count = read_u32(machine.main_ram(), FIELD_COUNT_ADDR);
            let work_accum = read_u32(machine.main_ram(), WORK_ACCUM_ADDR);
            assert_eq!(field_count, prev_field_count + 1);
            assert_ne!(work_accum, prev_work_accum);
            prev_field_count = field_count;
            prev_work_accum = work_accum;

            assert!(machine.peek_video().crtc.started());
            let sound_state = machine.peek_sound();
            let keyed_ops = sound_state
                .fm
                .chip()
                .state()
                .operators
                .iter()
                .filter(|op| op.key && op.level == 0 && op.attenuation == u16::from(op.tl) * 8)
                .count();
            assert_eq!(keyed_ops, 4);
            assert!(sound_state.pcm.chip().on());
            assert_eq!(sound_state.pcm.chip().channel_off(), 0xfc);
            assert_eq!(machine.peek_port(0x04d5), 0x03);
            assert_eq!(machine.peek_port(0x04ec), 0x40);

            digests.push(session.digests().unwrap());
        }

        // Per-field Layer 0 scroll (FA0) and sprite X offset change the picture.
        assert!(corner_colours.contains(&0x0011_2244));
        assert!(corner_colours.contains(&0x0022_6633));
        assert_ne!(digests[0].vid2, digests[1].vid2);
    }

    #[test]
    fn marty_census_repeats_the_measured_cut_and_verifies_compare() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let opts = Options {
            workload: "marty".into(),
            warmup: 3,
            fields: 2,
            json: Some(path.clone()),
            baseline: None,
            threshold: 0.0,
            wall_only: true,
            exhaustive: false,
            snes_export: None,
            snes_hold: false,
            early_starts: false,
            family: None,
            firmware: None,
        };
        let measure = || -> Report {
            run(&opts, None).unwrap();
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
        };
        let mut first = measure();
        let mut repeat = measure();
        let rom = system_rom();
        let expected_sha1 = format!("{:x}", Sha1::digest(&rom));
        assert_eq!(first.sha1, expected_sha1);
        assert_eq!(first.firmware_sha1.as_deref(), Some(expected_sha1.as_str()));
        assert_eq!((first.warmup, first.fields, first.width), (3, 2, WIDTH));
        assert_eq!(
            (first.hz, first.ticks),
            (MartySession::ticks_per_second().get(), 2 * FIELD_TICKS)
        );

        let mut reference = boot(&rom).unwrap();
        for _ in 0..5 {
            crate::frame(&mut reference).unwrap();
        }
        let expected_digests = reference.digests().unwrap();
        assert_eq!(first.state, reference.state_hash().unwrap());

        let mut parity = boot(&system_rom()).unwrap();
        for _ in 0..5 {
            crate::frame(&mut parity).unwrap();
        }
        assert_eq!(parity.digests(), Some(expected_digests));
        assert_eq!(parity.state_hash().unwrap(), first.state);

        assert!(
            crate::compare(&first, &repeat, 0.0)
                .unwrap_err()
                .contains("lacks retired instructions")
        );

        // Exercise the counted comparison path on hosts without a PMU.
        for report in [&mut first, &mut repeat] {
            assert_eq!(report.stages.len(), 1);
            let row = report.stages.get_mut("Exact (marty)").unwrap();
            assert_eq!(row.work, report.ticks);
            assert_eq!(row.host_instructions, None);
            assert_eq!(row.instructions_per_second, None);
            assert_eq!(report.plain_instructions_per_second, None);
            row.instructions_per_second = Some(1000);
            report.plain_instructions_per_second = Some(1000);
        }
        crate::compare(&first, &repeat, 0.0).unwrap();
        repeat.state ^= 1;
        assert!(crate::compare(&first, &repeat, 0.0).is_err());
    }
}
