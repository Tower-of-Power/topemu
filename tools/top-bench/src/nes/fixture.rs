// SPDX-License-Identifier: MPL-2.0
//! Project-authored synthetic NROM-256 fixtures for `top-bench` NES workloads
//! (ADR-0029 §10.1).
//!
//! Every fixture is assembled locally from documented 6502 opcodes and tables
//! into a 40,976-byte `iNES` 1.0 NROM-256 image (`16 B` header + `32 KiB`
//! PRG-ROM at `$8000–$FFFF` + `8 KiB` CHR-ROM at `$0000–$1FFF`, vertical
//! mirroring). Zero external ROM bytes exist in the repository.

/// Zero-page address where each fixture writes `READY_MARKER_VALUE` once
/// post-warm-up PPU/APU initialization has completed.
pub(super) const READY_MARKER_ADDR: u16 = 0x00fe;

/// Sentinel written to `READY_MARKER_ADDR` when fixture setup finishes.
pub(super) const READY_MARKER_VALUE: u8 = 0xa5;

/// Minimum warm-up frames required for the two-`VBlank` PPU warm-up wait plus
/// two-nametable / OAM setup and initial `VBlank` handoff to complete before
/// the ready marker is checked.
pub(super) const MIN_WARMUP_FRAMES: u32 = 6;

/// Zero-page scroll X counter advanced every NMI in `nes-scroll-sprites-midframe`.
#[cfg(test)]
pub(super) const SCROLL_X_ADDR: u16 = 0x0000;

/// Zero-page IRQ counter incremented by the scanline IRQ handler in
/// `nes-mmc3-a12` and `nes-mmc3-a12-exp-audio`.
#[cfg(test)]
pub(super) const IRQ_COUNT_ADDR: u16 = 0x0005;

const INES_HEADER_LEN: usize = 16;
const PRG_ROM_LEN: usize = 32 * 1024;
const CHR_ROM_LEN: usize = 8 * 1024;
const ORIGIN: u16 = 0x8000;
const TRAMPOLINE_ADDR: u16 = 0xfe00;
const TRAMPOLINE_OFFSET: usize = 0x7e00;

// Fixed ROM table addresses in the upper half of bank 0 ($B000–$BFFF) and
// looping DPCM sample data in $C000–$CFFF.
const PALETTE_TABLE_ADDR: u16 = 0xb000;
const BG_TILE_TABLE_ADDR: u16 = 0xb100;
const OAM_INIT_TABLE_ADDR: u16 = 0xb200;
const VRC7_INIT_TABLE_ADDR: u16 = 0xb300;
const DMC_SAMPLE_OFFSET: usize = 0x4000; // $C000 - $8000
const DMC_SAMPLE_LEN: usize = 4096;

// Zero-page working variables used by the synthetic programs.
const ZP_SCROLL_X: u8 = 0x00;
const ZP_NMI_FLAG: u8 = 0x01;
const ZP_SPLIT_X: u8 = 0x02;
const ZP_PAD1_BITS: u8 = 0x03;
const ZP_PAD2_BITS: u8 = 0x04;
const ZP_IRQ_COUNT: u8 = 0x05;
const ZP_READY: u8 = 0xfe;

// Hardware register addresses (S-NES-SYS, S-NES-PPU, S-NES-APU).
const PPUCTRL: u16 = 0x2000;
const PPUMASK: u16 = 0x2001;
const PPUSTATUS: u16 = 0x2002;
const OAMADDR: u16 = 0x2003;
const PPUSCROLL: u16 = 0x2005;
const PPUADDR: u16 = 0x2006;
const PPUDATA: u16 = 0x2007;

const PULSE1_VOL: u16 = 0x4000;
const PULSE1_SWEEP: u16 = 0x4001;
const PULSE1_LO: u16 = 0x4002;
const PULSE1_HI: u16 = 0x4003;
const TRI_LINEAR: u16 = 0x4008;
const TRI_LO: u16 = 0x400a;
const TRI_HI: u16 = 0x400b;
const DMC_CTRL: u16 = 0x4010;
const DMC_DAC: u16 = 0x4011;
const DMC_ADDR: u16 = 0x4012;
const DMC_LEN: u16 = 0x4013;
const OAMDMA: u16 = 0x4014;
const APU_STATUS: u16 = 0x4015;
const JOY1: u16 = 0x4016;
const JOY2_APU_FC: u16 = 0x4017;

// MMC3 registers (mapper 4, submapper 0).
const MMC3_BANK_SELECT: u16 = 0x8000;
const MMC3_BANK_DATA: u16 = 0x8001;
const MMC3_MIRRORING: u16 = 0xa000;
const MMC3_IRQ_LATCH: u16 = 0xc000;
const MMC3_IRQ_RELOAD: u16 = 0xc001;
const MMC3_IRQ_DISABLE: u16 = 0xe000;
const MMC3_IRQ_ENABLE: u16 = 0xe001;

// VRC7a registers (mapper 85, submapper 2, A4 select).
const VRC7_PRG0: u16 = 0x8000;
const VRC7_PRG1: u16 = 0x8010;
const VRC7_PRG2: u16 = 0x9000;
const VRC7_AUDIO_ADDR: u16 = 0x9010;
const VRC7_AUDIO_DATA: u16 = 0x9030;
const VRC7_CHR0: u16 = 0xa000;
const VRC7_CTRL: u16 = 0xe000;
const VRC7_IRQ_RELOAD: u16 = 0xe010;
const VRC7_IRQ_CTRL: u16 = 0xf000;
const VRC7_IRQ_ACK: u16 = 0xf010;

// 6 VRC7 OPLL channels: instrument 1..=6 at max vol, F-number $1AC, key-on.
const VRC7_INIT_PAIRS: [u8; 36] = [
    0x30, 0x10, 0x10, 0xac, 0x20, 0x14, 0x31, 0x20, 0x11, 0xac, 0x21, 0x14, 0x32, 0x30, 0x12, 0xac,
    0x22, 0x14, 0x33, 0x40, 0x13, 0xac, 0x23, 0x14, 0x34, 0x50, 0x14, 0xac, 0x24, 0x14, 0x35, 0x60,
    0x15, 0xac, 0x25, 0x14,
];

/// Implemented NES benchmark scenes matching ADR-0029 §10.1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scene {
    /// NROM idle loop with rendering enabled and quiet APU.
    IdleNrom,
    /// Scrolling background + 64 sprites + sprite-0 hit + mid-frame `$2006`/`$2005` splits.
    ScrollSpritesMidframe,
    /// Per-frame `$4014` OAM DMA overlapping rate-`$F` (54-cycle) DMC DMA + `$4016` polls.
    HeavyOamDmcDma,
    /// MMC3 `A12`-filtered scanline IRQs + active 2A03 Pulse 1 / Triangle audio.
    Mmc3A12,
    /// `VRC7a` (`FamicomRf`) scanline IRQs + active 2A03 + 6-channel OPLL expansion audio.
    Mmc3A12ExpAudio,
}

/// Minimal two-pass 6502 assembler for self-contained NROM-256 fixtures.
#[derive(Default)]
struct Asm {
    code: Vec<u8>,
    labels: Vec<(&'static str, u16)>,
    fixups: Vec<(usize, &'static str, bool)>,
}

impl Asm {
    fn here(&self) -> u16 {
        ORIGIN + u16::try_from(self.code.len()).expect("fixture code fits in PRG-ROM")
    }

    fn label(&mut self, name: &'static str) {
        assert!(
            !self.labels.iter().any(|&(existing, _)| existing == name),
            "duplicate 6502 label {name}"
        );
        let at = self.here();
        self.labels.push((name, at));
    }

    fn op(&mut self, opcode: u8) -> &mut Self {
        self.code.push(opcode);
        self
    }

    fn imm(&mut self, opcode: u8, value: u8) -> &mut Self {
        self.code.extend_from_slice(&[opcode, value]);
        self
    }

    fn zp(&mut self, opcode: u8, addr: u8) -> &mut Self {
        self.code.extend_from_slice(&[opcode, addr]);
        self
    }

    fn abs(&mut self, opcode: u8, addr: u16) -> &mut Self {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend_from_slice(&[opcode, lo, hi]);
        self
    }

    fn branch(&mut self, opcode: u8, label: &'static str) -> &mut Self {
        self.fixups.push((self.code.len() + 1, label, true));
        self.code.extend_from_slice(&[opcode, 0x00]);
        self
    }

    fn jmp(&mut self, label: &'static str) -> &mut Self {
        self.fixups.push((self.code.len() + 1, label, false));
        self.code.extend_from_slice(&[0x4c, 0x00, 0x00]);
        self
    }

    fn lda_imm(&mut self, value: u8) -> &mut Self {
        self.imm(0xa9, value) // LDA #imm
    }

    fn ldx_imm(&mut self, value: u8) -> &mut Self {
        self.imm(0xa2, value) // LDX #imm
    }

    fn ldy_imm(&mut self, value: u8) -> &mut Self {
        self.imm(0xa0, value) // LDY #imm
    }

    fn lda_zp(&mut self, addr: u8) -> &mut Self {
        self.zp(0xa5, addr) // LDA zp
    }

    fn sta_zp(&mut self, addr: u8) -> &mut Self {
        self.zp(0x85, addr) // STA zp
    }

    fn sta_abs(&mut self, addr: u16) -> &mut Self {
        self.abs(0x8d, addr) // STA abs
    }

    fn stx_abs(&mut self, addr: u16) -> &mut Self {
        self.abs(0x8e, addr) // STX abs
    }

    fn bit_abs(&mut self, addr: u16) -> &mut Self {
        self.abs(0x2c, addr) // BIT abs
    }

    fn finish(mut self) -> (Vec<u8>, Vec<(&'static str, u16)>) {
        for (at, name, relative) in std::mem::take(&mut self.fixups) {
            let target = self
                .labels
                .iter()
                .find(|&&(label, _)| label == name)
                .unwrap_or_else(|| panic!("missing 6502 label {name}"))
                .1;
            if relative {
                let next_pc = ORIGIN + u16::try_from(at + 1).expect("branch site fits in u16");
                let delta = i32::from(target) - i32::from(next_pc);
                let disp = i8::try_from(delta)
                    .unwrap_or_else(|_| panic!("branch to {name} out of range ({delta})"));
                self.code[at] = disp.to_le_bytes()[0];
            } else {
                self.code[at..at + 2].copy_from_slice(&target.to_le_bytes());
            }
        }
        (self.code, self.labels)
    }
}

fn find_label(labels: &[(&'static str, u16)], name: &str) -> u16 {
    labels
        .iter()
        .find(|&&(label, _)| label == name)
        .unwrap_or_else(|| panic!("missing 6502 vector label {name}"))
        .1
}

/// Emit `label: BIT $2002 / BPL label` to wait for the next `VBlank` flag.
fn emit_wait_vblank(asm: &mut Asm, label: &'static str) {
    asm.label(label);
    asm.bit_abs(PPUSTATUS) // BIT $2002
        .branch(0x10, label); // BPL label
}

/// Standard NES cold-boot preamble: mask IRQs, initialize stack, silence APU,
/// disable rendering, and wait two `VBlank`s so PPU warm-up ends cleanly.
fn emit_boot_preamble(asm: &mut Asm) {
    asm.op(0x78) // SEI
        .op(0xd8) // CLD
        .ldx_imm(0xff)
        .op(0x9a) // TXS
        .lda_imm(0x40)
        .sta_abs(JOY2_APU_FC) // Disable APU Frame IRQ
        .lda_imm(0x00)
        .sta_abs(APU_STATUS) // Disable all APU channels
        .sta_abs(PPUCTRL) // NMI off, increment +1
        .sta_abs(PPUMASK) // Rendering off
        .bit_abs(PPUSTATUS); // Clear stale VBlank latch before first wait
    emit_wait_vblank(asm, "wait_vbl1");
    emit_wait_vblank(asm, "wait_vbl2");
}

/// Copy 32 palette bytes from `PALETTE_TABLE_ADDR` into PPU `$3F00–$3F1F`.
fn emit_load_palette(asm: &mut Asm) {
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x3f)
        .sta_abs(PPUADDR)
        .lda_imm(0x00)
        .sta_abs(PPUADDR)
        .ldx_imm(0x00);
    asm.label("pal_loop");
    asm.abs(0xbd, PALETTE_TABLE_ADDR) // LDA PALETTE_TABLE,X
        .sta_abs(PPUDATA)
        .op(0xe8) // INX
        .imm(0xe0, 0x20) // CPX #$20
        .branch(0xd0, "pal_loop"); // BNE pal_loop
}

/// Fill nametables 0 and 1 (`$2000–$27FF`, 8 × 256 bytes) from
/// `BG_TILE_TABLE_ADDR`, then write attribute tables `$23C0–$23FF` and
/// `$27C0–$27FF`.
fn emit_load_nametables(asm: &mut Asm, two_screens: bool) {
    let pages = if two_screens { 8 } else { 4 };
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x20)
        .sta_abs(PPUADDR)
        .lda_imm(0x00)
        .sta_abs(PPUADDR)
        .ldy_imm(pages)
        .ldx_imm(0x00);
    asm.label("nt_loop");
    asm.abs(0xbd, BG_TILE_TABLE_ADDR) // LDA BG_TILE_TABLE,X
        .sta_abs(PPUDATA)
        .op(0xe8) // INX
        .branch(0xd0, "nt_loop") // BNE nt_loop
        .op(0x88) // DEY
        .branch(0xd0, "nt_loop"); // BNE nt_loop

    // Clear nametable 0 attribute table ($23C0–$23FF) to palette 0.
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x23)
        .sta_abs(PPUADDR)
        .lda_imm(0xc0)
        .sta_abs(PPUADDR)
        .lda_imm(0x00)
        .ldx_imm(0x40);
    asm.label("attr0_loop");
    asm.sta_abs(PPUDATA)
        .op(0xca) // DEX
        .branch(0xd0, "attr0_loop"); // BNE attr0_loop

    if two_screens {
        // Set nametable 1 attribute table ($27C0–$27FF) to palette 1 ($55).
        asm.bit_abs(PPUSTATUS)
            .lda_imm(0x27)
            .sta_abs(PPUADDR)
            .lda_imm(0xc0)
            .sta_abs(PPUADDR)
            .lda_imm(0x55)
            .ldx_imm(0x40);
        asm.label("attr1_loop");
        asm.sta_abs(PPUDATA)
            .op(0xca) // DEX
            .branch(0xd0, "attr1_loop"); // BNE attr1_loop
    }
}

/// Copy 256-byte OAM shadow table from `OAM_INIT_TABLE_ADDR` into WRAM
/// `$0200–$02FF`.
fn emit_load_oam_shadow(asm: &mut Asm) {
    asm.ldx_imm(0x00);
    asm.label("oam_copy");
    asm.abs(0xbd, OAM_INIT_TABLE_ADDR) // LDA OAM_INIT_TABLE,X
        .abs(0x9d, 0x0200) // STA $0200,X
        .op(0xe8) // INX
        .branch(0xd0, "oam_copy"); // BNE oam_copy
}

/// Emit one `$4014` OAM DMA upload from WRAM page `$02`.
fn emit_oam_dma(asm: &mut Asm) {
    asm.lda_imm(0x00)
        .sta_abs(OAMADDR)
        .lda_imm(0x02)
        .sta_abs(OAMDMA);
}

/// Assemble `nes-idle-nrom`: rendering enabled, quiet APU, infinite `JMP` loop.
fn assemble_idle_nrom() -> (Vec<u8>, u16, u16) {
    let mut asm = Asm::default();
    emit_boot_preamble(&mut asm);
    emit_load_palette(&mut asm);
    emit_load_nametables(&mut asm, false);
    emit_load_oam_shadow(&mut asm);
    emit_wait_vblank(&mut asm, "wait_vbl3");
    emit_oam_dma(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .lda_imm(0x08) // NMI off, BG $0000, Sprites $1000
        .sta_abs(PPUCTRL)
        .lda_imm(0x1e) // BG + Sprites + left-8 enabled
        .sta_abs(PPUMASK)
        .lda_imm(READY_MARKER_VALUE)
        .sta_zp(ZP_READY);

    asm.label("idle_loop");
    asm.jmp("idle_loop");

    asm.label("nmi");
    asm.op(0x40); // RTI

    asm.label("irq");
    asm.op(0x40); // RTI

    let (code, labels) = asm.finish();
    (code, find_label(&labels, "nmi"), find_label(&labels, "irq"))
}

/// Emit one classic NES mid-frame `$2006`/`$2005`/`$2005`/`$2006` scroll split
/// assuming `w == 0` on entry (leaving `w == 0` on exit and committing `t -> v`
/// after 3 PPU dots).
fn emit_midframe_split(asm: &mut Asm, nametable: u8, y: u8, zp_x: u8) {
    let y_low_bits = (y & 0x38) << 2;
    asm.lda_zp(zp_x)
        .op(0x4a) // LSR A
        .op(0x4a) // LSR A
        .op(0x4a); // LSR A
    if y_low_bits != 0 {
        asm.imm(0x09, y_low_bits); // ORA #((y & 0x38) << 2)
    }
    asm.op(0xaa) // TAX
        .lda_imm((nametable & 0x03) << 2) // Nametable << 2
        .sta_abs(PPUADDR) // $2006 write 1 (w: 0 -> 1)
        .lda_imm(y) // Y scroll
        .sta_abs(PPUSCROLL) // $2005 write 2 (w: 1 -> 0)
        .lda_zp(zp_x)
        .sta_abs(PPUSCROLL) // $2005 write 3 (w: 0 -> 1)
        .stx_abs(PPUADDR); // $2006 write 4 (w: 1 -> 0, commits t -> v)
}

/// Assemble `nes-scroll-sprites-midframe`: scrolling BG across two vertical-
/// mirrored nametables, 64 active sprites, per-frame sprite-0 hit wait, and
/// two mid-frame `$2006`/`$2005`/`$2005`/`$2006` scroll splits.
fn assemble_scroll_sprites_midframe() -> (Vec<u8>, u16, u16) {
    let mut asm = Asm::default();
    emit_boot_preamble(&mut asm);
    emit_load_palette(&mut asm);
    emit_load_nametables(&mut asm, true);
    emit_load_oam_shadow(&mut asm);

    // Clear frame variables in zero page.
    asm.lda_imm(0x00)
        .sta_zp(ZP_SCROLL_X)
        .sta_zp(ZP_NMI_FLAG)
        .sta_zp(ZP_SPLIT_X);

    emit_wait_vblank(&mut asm, "wait_vbl3");
    emit_oam_dma(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .lda_imm(0x1e) // Enable BG + Sprites + left-8
        .sta_abs(PPUMASK)
        .lda_imm(0x88) // Enable NMI, BG $0000, Sprites $1000
        .sta_abs(PPUCTRL)
        .lda_imm(READY_MARKER_VALUE)
        .sta_zp(ZP_READY);

    // Main loop: wait for NMI, synchronize on sprite-0 hit, run two mid-frame
    // $2006/$2005/$2005/$2006 splits, and nudge eight sprite X coordinates.
    asm.label("wait_nmi");
    asm.lda_zp(ZP_NMI_FLAG)
        .branch(0xf0, "wait_nmi") // BEQ wait_nmi
        .lda_imm(0x00)
        .sta_zp(ZP_NMI_FLAG);

    // Wait for pre-render dot 1 to clear the previous frame's sprite-0 hit flag.
    asm.label("wait_s0_clear");
    asm.bit_abs(PPUSTATUS).branch(0x70, "wait_s0_clear"); // BVS wait_s0_clear

    // Wait for opaque sprite 0 at (x=16, y=40) to hit opaque BG on scanline 41.
    asm.label("wait_s0_set");
    asm.bit_abs(PPUSTATUS).branch(0x50, "wait_s0_set"); // BVC wait_s0_set

    // Mid-frame split #1 (scanline ~42): nametable 1, Y=$30 (48), X=split_x.
    emit_midframe_split(&mut asm, 1, 0x30, ZP_SPLIT_X);

    // Bounded ~80-scanline delay (~9,170 CPU cycles) to reach scanline ~122.
    asm.ldy_imm(70);
    asm.label("split_delay_outer");
    asm.ldx_imm(25);
    asm.label("split_delay_inner");
    asm.op(0xca) // DEX
        .branch(0xd0, "split_delay_inner") // BNE split_delay_inner
        .op(0x88) // DEY
        .branch(0xd0, "split_delay_outer"); // BNE split_delay_outer

    // Mid-frame split #2 (scanline ~122): nametable 0, Y=$80 (128), X=scroll_x.
    emit_midframe_split(&mut asm, 0, 0x80, ZP_SCROLL_X);

    // Advance eight non-sprite-0 X positions in the OAM shadow page.
    for sprite in 1..=8u16 {
        asm.abs(0xee, 0x0200 + sprite * 4 + 3); // INC $0203 + 4*sprite
    }
    asm.jmp("wait_nmi");

    // NMI handler: refresh all 64 sprites via OAM DMA, advance scroll, restore top scroll.
    asm.label("nmi");
    asm.op(0x48) // PHA
        .op(0x8a) // TXA
        .op(0x48) // PHA
        .zp(0xe6, ZP_SCROLL_X) // INC scroll_x
        .lda_zp(ZP_SCROLL_X)
        .op(0x0a) // ASL A (split_x = scroll_x * 2)
        .sta_zp(ZP_SPLIT_X);
    emit_oam_dma(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_zp(ZP_SCROLL_X)
        .sta_abs(PPUSCROLL) // Top-of-frame X scroll
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL) // Top-of-frame Y scroll = 0
        .lda_imm(0x88) // Nametable 0, NMI on, Sprites $1000
        .sta_abs(PPUCTRL)
        .lda_imm(0x01)
        .sta_zp(ZP_NMI_FLAG)
        .op(0x68) // PLA
        .op(0xaa) // TAX
        .op(0x68) // PLA
        .op(0x40); // RTI

    asm.label("irq");
    asm.op(0x40); // RTI

    let (code, labels) = asm.finish();
    (code, find_label(&labels, "nmi"), find_label(&labels, "irq"))
}

/// Assemble `nes-heavy-oam-dmc-dma`: continuous looping rate-`$F` (54-cycle)
/// DMC DMA overlapping per-frame `$4014` OAM DMA and repeated `$4016`/`$4017`
/// controller polls.
fn assemble_heavy_oam_dmc_dma() -> (Vec<u8>, u16, u16) {
    let mut asm = Asm::default();
    emit_boot_preamble(&mut asm);
    emit_load_palette(&mut asm);
    emit_load_nametables(&mut asm, false);
    emit_load_oam_shadow(&mut asm);

    asm.lda_imm(0x00)
        .sta_zp(ZP_NMI_FLAG)
        .sta_zp(ZP_PAD1_BITS)
        .sta_zp(ZP_PAD2_BITS);

    emit_wait_vblank(&mut asm, "wait_vbl3");
    emit_oam_dma(&mut asm);

    // Start continuous looping rate-$F (54 CPU cycles/bit, 432 cycles/byte) DMC
    // reading the 4,081-byte authored sample at $C000.
    asm.lda_imm(0x4f) // IRQ off, loop on, rate $F
        .sta_abs(DMC_CTRL)
        .lda_imm(0x40) // Midpoint initial DAC level
        .sta_abs(DMC_DAC)
        .lda_imm(0x00) // Sample start $C000
        .sta_abs(DMC_ADDR)
        .lda_imm(0xff) // Length = ($FF << 4) | 1 = 4,081 bytes
        .sta_abs(DMC_LEN)
        .lda_imm(0x10) // Enable DMC channel
        .sta_abs(APU_STATUS);

    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .lda_imm(0x1e) // Enable BG + Sprites + left-8
        .sta_abs(PPUMASK)
        .lda_imm(0x88) // Enable NMI, BG $0000, Sprites $1000
        .sta_abs(PPUCTRL)
        .lda_imm(READY_MARKER_VALUE)
        .sta_zp(ZP_READY);

    // Main loop: after each NMI, run 16 full 8-bit strobe/shift polls of $4016
    // and $4017 (~3,745 cycles) so rate-$F DMC DMA overlaps controller reads
    // multiple times per frame.
    asm.label("wait_nmi");
    asm.lda_zp(ZP_NMI_FLAG)
        .branch(0xf0, "wait_nmi") // BEQ wait_nmi
        .lda_imm(0x00)
        .sta_zp(ZP_NMI_FLAG)
        .ldy_imm(16);

    asm.label("poll_outer");
    asm.lda_imm(0x01)
        .sta_abs(JOY1) // OUT0 = 1 (parallel load)
        .lda_imm(0x00)
        .sta_abs(JOY1) // OUT0 = 0 (serial shift)
        .ldx_imm(8);

    asm.label("poll_bits");
    asm.abs(0xad, JOY1) // LDA $4016
        .op(0x4a) // LSR A
        .zp(0x26, ZP_PAD1_BITS) // ROL pad1_bits
        .abs(0xad, JOY2_APU_FC) // LDA $4017
        .op(0x4a) // LSR A
        .zp(0x26, ZP_PAD2_BITS) // ROL pad2_bits
        .op(0xca) // DEX
        .branch(0xd0, "poll_bits") // BNE poll_bits
        .op(0x88) // DEY
        .branch(0xd0, "poll_outer"); // BNE poll_outer

    // Advance sprite 0 X coordinate in shadow OAM each frame.
    asm.abs(0xee, 0x0203) // INC $0203
        .jmp("wait_nmi");

    // NMI handler: trigger $4014 OAM DMA (513–514 cycles > 432-cycle DMC period,
    // guaranteeing DMC > OAM overlap on every frame) and reset scroll.
    asm.label("nmi");
    asm.op(0x48) // PHA
        .op(0x8a) // TXA
        .op(0x48); // PHA
    emit_oam_dma(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .lda_imm(0x01)
        .sta_zp(ZP_NMI_FLAG)
        .op(0x68) // PLA
        .op(0xaa) // TAX
        .op(0x68) // PLA
        .op(0x40); // RTI

    asm.label("irq");
    asm.op(0x40); // RTI

    let (code, labels) = asm.finish();
    (code, find_label(&labels, "nmi"), find_label(&labels, "irq"))
}

/// Enable steady 2A03 Pulse 1 (~440 Hz) and Triangle (~130 Hz) tones so
/// canonical 48 kHz `AUD1` output is active and non-silent.
fn emit_active_apu(asm: &mut Asm) {
    asm.lda_imm(0x05)
        .sta_abs(APU_STATUS) // Enable Pulse 1 + Triangle
        .lda_imm(0xbf) // 50% duty, constant vol 15, halt length
        .sta_abs(PULSE1_VOL)
        .lda_imm(0x08) // Sweep disabled (negate so low period stays unmuted)
        .sta_abs(PULSE1_SWEEP)
        .lda_imm(0xfd)
        .sta_abs(PULSE1_LO)
        .lda_imm(0x00)
        .sta_abs(PULSE1_HI)
        .lda_imm(0xff) // Triangle linear halt + max load
        .sta_abs(TRI_LINEAR)
        .lda_imm(0xab)
        .sta_abs(TRI_LO)
        .lda_imm(0x01)
        .sta_abs(TRI_HI);
}

/// Build the small fixed-bank reset trampoline at `$FE00` for MMC3 so all
/// shared initialization code can remain mapped at `$8000–$BFFF`.
fn mmc3_reset_trampoline() -> Vec<u8> {
    let mut code = Vec::with_capacity(64);
    let pairs: [(u8, u8); 8] = [
        (0, 0),
        (1, 2),
        (2, 4),
        (3, 5),
        (4, 6),
        (5, 7),
        (6, 0),
        (7, 1),
    ];
    for (sel, bank) in pairs {
        code.extend_from_slice(&[0xa9, sel, 0x8d]);
        code.extend_from_slice(&MMC3_BANK_SELECT.to_le_bytes());
        code.extend_from_slice(&[0xa9, bank, 0x8d]);
        code.extend_from_slice(&MMC3_BANK_DATA.to_le_bytes());
    }
    code.extend_from_slice(&[0xa9, 0x00, 0x8d]);
    code.extend_from_slice(&MMC3_MIRRORING.to_le_bytes());
    code.extend_from_slice(&[0x8d]);
    code.extend_from_slice(&MMC3_IRQ_DISABLE.to_le_bytes());
    code.push(0x4c); // JMP $8000
    code.extend_from_slice(&ORIGIN.to_le_bytes());
    code
}

/// Build the small fixed-bank reset trampoline at `$FE00` for `VRC7a`.
fn vrc7_reset_trampoline() -> Vec<u8> {
    let mut code = Vec::with_capacity(80);
    let writes: [(u16, u8); 12] = [
        (VRC7_PRG0, 0),
        (VRC7_PRG1, 1),
        (VRC7_PRG2, 2),
        (VRC7_CHR0, 0),
        (VRC7_CHR0 + 0x0010, 1),
        (VRC7_CHR0 + 0x1000, 2),
        (VRC7_CHR0 + 0x1010, 3),
        (VRC7_CHR0 + 0x2000, 4),
        (VRC7_CHR0 + 0x2010, 5),
        (VRC7_CHR0 + 0x3000, 6),
        (VRC7_CHR0 + 0x3010, 7),
        (VRC7_CTRL, 0x00), // Vertical mirroring, expansion audio enabled, WRAM off
    ];
    for (reg, val) in writes {
        code.extend_from_slice(&[0xa9, val, 0x8d]);
        code.extend_from_slice(&reg.to_le_bytes());
    }
    code.push(0x4c); // JMP $8000
    code.extend_from_slice(&ORIGIN.to_le_bytes());
    code
}

/// Assemble `nes-mmc3-a12`: MMC3 `A12`-filtered scanline IRQs (every 64 lines),
/// 64 active sprites, and active 2A03 Pulse 1 + Triangle audio.
fn assemble_mmc3_a12() -> (Vec<u8>, u16, u16) {
    let mut asm = Asm::default();
    emit_boot_preamble(&mut asm);
    emit_load_palette(&mut asm);
    emit_load_nametables(&mut asm, true);
    emit_load_oam_shadow(&mut asm);
    asm.lda_imm(0x00).sta_zp(ZP_NMI_FLAG).sta_zp(ZP_IRQ_COUNT);
    emit_wait_vblank(&mut asm, "wait_vbl3");
    emit_oam_dma(&mut asm);
    emit_active_apu(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .lda_imm(0x1e) // Enable BG + Sprites + left-8
        .sta_abs(PPUMASK)
        .lda_imm(0x88) // NMI on, BG $0000, Sprites $1000 (A12 edges each line)
        .sta_abs(PPUCTRL)
        .lda_imm(READY_MARKER_VALUE)
        .sta_zp(ZP_READY)
        .op(0x58); // CLI

    asm.label("wait_nmi");
    asm.lda_zp(ZP_NMI_FLAG)
        .branch(0xf0, "wait_nmi")
        .lda_imm(0x00)
        .sta_zp(ZP_NMI_FLAG);
    for sprite in 1..=8u16 {
        asm.abs(0xee, 0x0200 + sprite * 4 + 3);
    }
    asm.jmp("wait_nmi");

    asm.label("nmi");
    asm.op(0x48).op(0x8a).op(0x48);
    emit_oam_dma(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .sta_abs(MMC3_IRQ_DISABLE)
        .lda_imm(63)
        .sta_abs(MMC3_IRQ_LATCH)
        .lda_imm(0x00)
        .sta_abs(MMC3_IRQ_RELOAD)
        .sta_abs(MMC3_IRQ_ENABLE)
        .lda_imm(0x01)
        .sta_zp(ZP_NMI_FLAG)
        .op(0x68)
        .op(0xaa)
        .op(0x68)
        .op(0x40);

    asm.label("irq");
    asm.op(0x48)
        .lda_imm(0x00)
        .sta_abs(MMC3_IRQ_DISABLE)
        .zp(0xe6, ZP_IRQ_COUNT)
        .sta_abs(MMC3_IRQ_ENABLE)
        .op(0x68)
        .op(0x40);

    let (code, labels) = asm.finish();
    (code, find_label(&labels, "nmi"), find_label(&labels, "irq"))
}

/// Emit the 6-channel VRC7 OPLL register-init loop respecting 6/42 M2 waits.
fn emit_vrc7_audio_init(asm: &mut Asm) {
    let table_len = u8::try_from(VRC7_INIT_PAIRS.len()).expect("VRC7 init table fits in u8");
    asm.ldy_imm(0x00);
    asm.label("vrc7_init");
    asm.abs(0xb9, VRC7_INIT_TABLE_ADDR) // LDA table,Y
        .sta_abs(VRC7_AUDIO_ADDR)
        .op(0xea) // 4x NOP (18 M2 cycles before $9030 write >= 6)
        .op(0xea)
        .op(0xea)
        .op(0xea)
        .op(0xc8) // INY
        .abs(0xb9, VRC7_INIT_TABLE_ADDR) // LDA table,Y
        .sta_abs(VRC7_AUDIO_DATA)
        .ldx_imm(10); // >= 42 M2 cycles before next $9010 write
    asm.label("vrc7_wait");
    asm.op(0xca) // DEX
        .branch(0xd0, "vrc7_wait")
        .op(0xc8) // INY
        .imm(0xc0, table_len) // CPY #table_len
        .branch(0xd0, "vrc7_init");
}

/// Assemble `nes-mmc3-a12-exp-audio`: `VRC7a` (`FamicomRf`) scanline IRQs,
/// active 2A03 Pulse 1 + Triangle, and 6-channel OPLL expansion audio.
fn assemble_vrc7a_exp_audio() -> (Vec<u8>, u16, u16) {
    let mut asm = Asm::default();
    emit_boot_preamble(&mut asm);
    emit_load_palette(&mut asm);
    emit_load_nametables(&mut asm, true);
    emit_load_oam_shadow(&mut asm);
    asm.lda_imm(0x00).sta_zp(ZP_NMI_FLAG).sta_zp(ZP_IRQ_COUNT);
    emit_vrc7_audio_init(&mut asm);
    emit_wait_vblank(&mut asm, "wait_vbl3");
    emit_oam_dma(&mut asm);
    emit_active_apu(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .lda_imm(0x1e)
        .sta_abs(PPUMASK)
        .lda_imm(0x88)
        .sta_abs(PPUCTRL)
        .lda_imm(0xc0) // 64-scanline IRQ interval (counts $C0..=$FF)
        .sta_abs(VRC7_IRQ_RELOAD)
        .lda_imm(0x03) // IRQ_ENABLE | IRQ_AFTER_ACK (scanline mode)
        .sta_abs(VRC7_IRQ_CTRL)
        .lda_imm(READY_MARKER_VALUE)
        .sta_zp(ZP_READY)
        .op(0x58); // CLI

    asm.label("wait_nmi");
    asm.lda_zp(ZP_NMI_FLAG)
        .branch(0xf0, "wait_nmi")
        .lda_imm(0x00)
        .sta_zp(ZP_NMI_FLAG);
    for sprite in 1..=8u16 {
        asm.abs(0xee, 0x0200 + sprite * 4 + 3);
    }
    asm.jmp("wait_nmi");

    asm.label("nmi");
    asm.op(0x48).op(0x8a).op(0x48);
    emit_oam_dma(&mut asm);
    asm.bit_abs(PPUSTATUS)
        .lda_imm(0x00)
        .sta_abs(PPUSCROLL)
        .sta_abs(PPUSCROLL)
        .lda_imm(0x01)
        .sta_zp(ZP_NMI_FLAG)
        .op(0x68)
        .op(0xaa)
        .op(0x68)
        .op(0x40);

    asm.label("irq");
    asm.op(0x48)
        .lda_imm(0x00)
        .sta_abs(VRC7_IRQ_ACK)
        .zp(0xe6, ZP_IRQ_COUNT)
        .op(0x68)
        .op(0x40);

    let (code, labels) = asm.finish();
    (code, find_label(&labels, "nmi"), find_label(&labels, "irq"))
}

fn fill_tables(prg: &mut [u8], scene: Scene) {
    // 32-byte palette table at $B000.
    let pal_off = usize::from(PALETTE_TABLE_ADDR - ORIGIN);
    let palette: [u8; 32] = [
        // Background palettes 0..=3
        0x0f, 0x11, 0x21, 0x30, 0x0f, 0x1a, 0x2a, 0x39, 0x0f, 0x16, 0x27, 0x37, 0x0f, 0x13, 0x24,
        0x34, // Sprite palettes 0..=3
        0x0f, 0x16, 0x27, 0x30, 0x0f, 0x12, 0x22, 0x32, 0x0f, 0x19, 0x29, 0x39, 0x0f, 0x15, 0x25,
        0x35,
    ];
    prg[pal_off..pal_off + palette.len()].copy_from_slice(&palette);

    // 256-byte nametable pattern table at $B100.
    // Every tile index is 1, 2, or 3 (all 100% opaque in CHR-ROM) so sprite-0
    // hit is guaranteed on every frame regardless of scroll position.
    let bg_off = usize::from(BG_TILE_TABLE_ADDR - ORIGIN);
    for i in 0..256usize {
        prg[bg_off + i] = match scene {
            Scene::IdleNrom => 1,
            Scene::ScrollSpritesMidframe
            | Scene::HeavyOamDmcDma
            | Scene::Mmc3A12
            | Scene::Mmc3A12ExpAudio => u8::try_from((i % 3) + 1).expect("tile index fits in u8"),
        };
    }

    // 256-byte OAM initialization table at $B200.
    let oam_off = usize::from(OAM_INIT_TABLE_ADDR - ORIGIN);
    match scene {
        Scene::IdleNrom => {
            prg[oam_off..oam_off + 256].fill(0xff);
        }
        Scene::ScrollSpritesMidframe
        | Scene::HeavyOamDmcDma
        | Scene::Mmc3A12
        | Scene::Mmc3A12ExpAudio => {
            // Sprite 0: opaque 8x8 tile 1 at (x=16, y=40) -> rendered on lines 41..=48.
            prg[oam_off..oam_off + 4].copy_from_slice(&[40, 1, 0x00, 16]);
            // Sprites 1..=63: 8 sprites across 7 bands + 7 sprites on band 8 = 64 active sprites.
            for sprite in 1..64usize {
                let band = (sprite - 1) / 8;
                let slot = (sprite - 1) % 8;
                let y = u8::try_from(56 + band * 20).expect("sprite Y fits in u8");
                let attr = u8::try_from(sprite & 3).expect("palette bits fit in u8");
                let x = u8::try_from(8 + slot * 30).expect("sprite X fits in u8");
                let base = oam_off + sprite * 4;
                prg[base..base + 4].copy_from_slice(&[y, 2, attr, x]);
            }
        }
    }

    if scene == Scene::Mmc3A12ExpAudio {
        let vrc7_off = usize::from(VRC7_INIT_TABLE_ADDR - ORIGIN);
        prg[vrc7_off..vrc7_off + VRC7_INIT_PAIRS.len()].copy_from_slice(&VRC7_INIT_PAIRS);
    }

    // Looping 4 KiB DPCM waveform at $C000–$CFFF. Alternating bit runs oscillate
    // the 7-bit DMC DAC around midpoint so canonical 48 kHz PCM is non-silent.
    let waveform: [u8; 8] = [0xaa, 0xcc, 0xf0, 0x33, 0x55, 0x0f, 0x99, 0x66];
    for (i, byte) in prg[DMC_SAMPLE_OFFSET..DMC_SAMPLE_OFFSET + DMC_SAMPLE_LEN]
        .iter_mut()
        .enumerate()
    {
        *byte = waveform[i & 7];
    }
}

fn build_chr_rom() -> Vec<u8> {
    let mut chr = vec![0u8; CHR_ROM_LEN];

    // BG pattern table ($0000–$0FFF):
    // Tile 1 ($0010): solid color 1 (plane 0 = $FF, plane 1 = $00).
    for row in 0..8usize {
        chr[0x0010 + row] = 0xff;
    }
    // Tile 2 ($0020): 100% opaque checkerboard color 2/3 (plane 0 = $AA/$55, plane 1 = $FF).
    for row in 0..8usize {
        chr[0x0020 + row] = if (row & 1) == 0 { 0xaa } else { 0x55 };
        chr[0x0028 + row] = 0xff;
    }
    // Tile 3 ($0030): 100% opaque diagonal stripe color 1/3 (plane 0 = $FF, plane 1 rotated).
    for row in 0..8usize {
        chr[0x0030 + row] = 0xff;
        chr[0x0038 + row] = 0x0f_u8.rotate_left(u32::try_from(row).expect("row in 0..8"));
    }

    // Sprite pattern table ($1000–$1FFF):
    // Tile 1 ($1010): solid 8x8 color 3 (plane 0 = $FF, plane 1 = $FF) for sprite 0.
    for row in 0..8usize {
        chr[0x1010 + row] = 0xff;
        chr[0x1018 + row] = 0xff;
    }
    // Tile 2 ($1020): diamond/cross sprite pattern for sprites 1..=63.
    let diamond: [u8; 8] = [0x18, 0x3c, 0x7e, 0xff, 0xff, 0x7e, 0x3c, 0x18];
    for row in 0..8usize {
        chr[0x1020 + row] = diamond[row];
        chr[0x1028 + row] = 0x3c;
    }

    chr
}

/// Build the complete 40,976-byte `iNES` / NES 2.0 cartridge for `scene`.
#[must_use]
pub(super) fn cartridge(scene: Scene) -> Vec<u8> {
    let (code, nmi_vec, irq_vec) = match scene {
        Scene::IdleNrom => assemble_idle_nrom(),
        Scene::ScrollSpritesMidframe => assemble_scroll_sprites_midframe(),
        Scene::HeavyOamDmcDma => assemble_heavy_oam_dmc_dma(),
        Scene::Mmc3A12 => assemble_mmc3_a12(),
        Scene::Mmc3A12ExpAudio => assemble_vrc7a_exp_audio(),
    };
    assert!(
        code.len() <= usize::from(PALETTE_TABLE_ADDR - ORIGIN),
        "fixture code ({} B) overlapped ROM data tables",
        code.len()
    );

    let mut prg = vec![0xea_u8; PRG_ROM_LEN]; // NOP fill
    prg[..code.len()].copy_from_slice(&code);
    fill_tables(&mut prg, scene);

    let reset_vec = match scene {
        Scene::Mmc3A12 => {
            let boot = mmc3_reset_trampoline();
            prg[TRAMPOLINE_OFFSET..TRAMPOLINE_OFFSET + boot.len()].copy_from_slice(&boot);
            TRAMPOLINE_ADDR
        }
        Scene::Mmc3A12ExpAudio => {
            let boot = vrc7_reset_trampoline();
            prg[TRAMPOLINE_OFFSET..TRAMPOLINE_OFFSET + boot.len()].copy_from_slice(&boot);
            TRAMPOLINE_ADDR
        }
        Scene::IdleNrom | Scene::ScrollSpritesMidframe | Scene::HeavyOamDmcDma => ORIGIN,
    };

    // 6502 hardware vectors at $FFFA (NMI), $FFFC (RESET), $FFFE (IRQ/BRK).
    prg[0x7ffa..0x7ffc].copy_from_slice(&nmi_vec.to_le_bytes());
    prg[0x7ffc..0x7ffe].copy_from_slice(&reset_vec.to_le_bytes());
    prg[0x7ffe..0x8000].copy_from_slice(&irq_vec.to_le_bytes());

    let chr = build_chr_rom();

    let mut header = [0u8; INES_HEADER_LEN];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 2; // 2 x 16 KiB = 32 KiB PRG-ROM
    header[5] = 1; // 1 x 8 KiB = 8 KiB CHR-ROM
    match scene {
        Scene::IdleNrom | Scene::ScrollSpritesMidframe | Scene::HeavyOamDmcDma => {
            header[6] = 0x01; // Vertical mirroring, mapper 0 (NROM)
        }
        Scene::Mmc3A12 => {
            header[6] = 0x41; // Vertical mirroring, mapper 4 (MMC3)
            header[7] = 0x08; // NES 2.0, submapper 0
        }
        Scene::Mmc3A12ExpAudio => {
            header[6] = 0x51; // Vertical mirroring, mapper 85 (VRC7) low nibble
            header[7] = 0x58; // NES 2.0, mapper 85 high nibble
            header[8] = 0x20; // Submapper 2 (VRC7a, audio populated)
        }
    }

    let mut image = Vec::with_capacity(INES_HEADER_LEN + PRG_ROM_LEN + CHR_ROM_LEN);
    image.extend_from_slice(&header);
    image.extend_from_slice(&prg);
    image.extend_from_slice(&chr);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nes_fixtures_have_valid_headers_and_vectors() {
        for (scene, byte6, byte7, byte8, expected_reset) in [
            (Scene::IdleNrom, 0x01, 0x00, 0x00, ORIGIN),
            (Scene::ScrollSpritesMidframe, 0x01, 0x00, 0x00, ORIGIN),
            (Scene::HeavyOamDmcDma, 0x01, 0x00, 0x00, ORIGIN),
            (Scene::Mmc3A12, 0x41, 0x08, 0x00, TRAMPOLINE_ADDR),
            (Scene::Mmc3A12ExpAudio, 0x51, 0x58, 0x20, TRAMPOLINE_ADDR),
        ] {
            let rom = cartridge(scene);
            assert_eq!(rom.len(), INES_HEADER_LEN + PRG_ROM_LEN + CHR_ROM_LEN);
            assert_eq!(&rom[..4], b"NES\x1a");
            assert_eq!(rom[4], 2);
            assert_eq!(rom[5], 1);
            assert_eq!(rom[6], byte6);
            assert_eq!(rom[7], byte7);
            assert_eq!(rom[8], byte8);

            let prg = &rom[INES_HEADER_LEN..INES_HEADER_LEN + PRG_ROM_LEN];
            let nmi = u16::from_le_bytes([prg[0x7ffa], prg[0x7ffb]]);
            let reset = u16::from_le_bytes([prg[0x7ffc], prg[0x7ffd]]);
            let irq = u16::from_le_bytes([prg[0x7ffe], prg[0x7fff]]);
            assert_eq!(reset, expected_reset);
            assert!((ORIGIN..PALETTE_TABLE_ADDR).contains(&nmi));
            assert!((ORIGIN..PALETTE_TABLE_ADDR).contains(&irq));
        }
    }
}
