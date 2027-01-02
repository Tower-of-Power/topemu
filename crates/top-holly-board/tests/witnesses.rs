// SPDX-License-Identifier: MPL-2.0
//! End-to-end synthetic SH-4 witnesses for `top-holly-board`:
//!
//! 1. **Atomiswave `16/8/2` profile:** SH-4 reset boot from boot ROM ->
//!    first/last byte access across 16 MiB main RAM, 8 MiB VRAM (wide & narrow),
//!    2 MiB wave RAM -> G1 DMA with pending retry -> TA opaque polygon via SH-4
//!    store queue -> `top-pvr2` render & scanline readout -> AICA/ARM audio &
//!    deterministic save/restore round-trip.
//! 2. **NAOMI `32/16/8` profile:** SH-4 reset boot -> upper 16 MiB main RAM,
//!    upper 8 MiB VRAM (wide & narrow) and upper 6 MiB wave RAM -> G1 DMA into
//!    upper 16 MiB RAM -> TA scene into upper VRAM rendered via
//!    `frame::render_with(..., VramGeometry::NAOMI)` -> Maple raw vendor command
//!    (`0x86`) multi-chunk round-trip -> ARM7DI upper wave RAM access &
//!    deterministic save/restore round-trip.
//! 3. **Dreamcast vs. Atomiswave parity (`R3`):** identical SH-4 + TA + AICA
//!    program run on `BoardProfile::DREAMCAST` and `BoardProfile::ATOMISWAVE`,
//!    verifying identical memory, pixels and audio.

use top_aica::common::{ARM_RESET, MASTER};
use top_holly::bus_dma::{
    Channel, G1Poll, G1StepOutcome, G1TransferState, GDAPRO_KEY, ProtectionRange, SB_GDAPRO,
    SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDST, SB_GDSTAR,
};
use top_holly::core_regs as reg;
use top_holly::maple::{
    MapleStepOutcome, RawHeader, SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR, SB_MSYS,
};
use top_holly::render::Duration;
use top_holly::sb::{SB_ISTERR, SB_ISTNRM, normal};
use top_holly_board::{
    BoardClocks, BoardProfile, HollyBoard, HollyBoardState, MapleScriptStep, SyntheticEndpoints,
    SyntheticG1,
};
use top_pvr2::frame::render_with;
use top_pvr2::readout::Output;
use top_pvr2_format::VramGeometry;
use top_state::StateError;

/// Compact clean-room SH-4 little-endian instruction assembler for synthetic
/// boot ROM programs (Hitachi SH7750 instruction set).
struct Sh4Asm {
    code: Vec<u16>,
    /// Deferred `(instruction_index, literal_value)` fixups for `MOV.L @(disp,PC), Rn`.
    literals: Vec<(usize, u32)>,
}

impl Sh4Asm {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            literals: Vec::new(),
        }
    }

    fn emit(&mut self, word: u16) {
        self.code.push(word);
    }

    /// `MOV.L @(disp, PC), Rn` — loads a 32-bit constant from the literal pool.
    fn mov_l_imm(&mut self, rn: u8, value: u32) {
        let idx = self.code.len();
        self.emit(0xD000 | (u16::from(rn & 0xF) << 8));
        self.literals.push((idx, value));
    }

    /// `MOV.B Rm, @Rn`
    fn store8(&mut self, rn: u8, rm: u8) {
        self.emit(0x2000 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    /// `MOV.W Rm, @Rn`
    fn store16(&mut self, rn: u8, rm: u8) {
        self.emit(0x2001 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    /// `MOV.L Rm, @Rn`
    fn store32(&mut self, rn: u8, rm: u8) {
        self.emit(0x2002 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    /// `MOV.L Rm, @(disp4*4, Rn)`
    fn store32_disp(&mut self, rn: u8, disp4: u8, rm: u8) {
        self.emit(
            0x1000
                | (u16::from(rn & 0xF) << 8)
                | (u16::from(rm & 0xF) << 4)
                | u16::from(disp4 & 0xF),
        );
    }

    /// `MOV.B @Rm, Rn`
    fn load8(&mut self, rn: u8, rm: u8) {
        self.emit(0x6000 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    /// `MOV.W @Rm, Rn`
    fn load16(&mut self, rn: u8, rm: u8) {
        self.emit(0x6001 | (u16::from(rn & 0xF) << 8) | (u16::from(rm & 0xF) << 4));
    }

    /// `PREF @Rn` (flushes the 32-byte store queue selected by `Rn`).
    fn pref(&mut self, rn: u8) {
        self.emit(0x0083 | (u16::from(rn & 0xF) << 8));
    }

    /// `JMP @Rn` (delayed branch to register `Rn`).
    fn jmp(&mut self, rn: u8) {
        self.emit(0x402B | (u16::from(rn & 0xF) << 8));
    }

    /// `NOP`
    fn nop(&mut self) {
        self.emit(0x0009);
    }

    /// Writes a tiny main-RAM trampoline at `ram_addr` (`MOV.L r1, @r0; BRA .; NOP`)
    /// and jumps to it with `r0 = target_reg` and `r1 = value`. Used to write
    /// `SB_GDST = 1` from main RAM so Boot ROM is never fetched while G1 DMA
    /// holds the G1 bus (Holly quirk 4). Returns the halt PC (`ram_addr + 2`).
    fn write32_from_ram_and_halt(&mut self, ram_addr: u32, target_reg: u32, value: u32) -> u32 {
        // 0x2012 = MOV.L r1, @r0 ; 0xAFFE = BRA -2 ; 0x0009 = NOP
        self.write16(ram_addr, 0x2012);
        self.write16(ram_addr + 2, 0xAFFE);
        self.write16(ram_addr + 4, 0x0009);
        self.mov_l_imm(0, target_reg);
        self.mov_l_imm(1, value);
        self.mov_l_imm(4, ram_addr);
        self.jmp(4);
        self.nop();
        ram_addr + 2
    }

    /// Emits `BRA .` + `NOP` and returns the byte offset (relative to boot
    /// base `0xA000_0000`) of the halt loop.
    fn halt_loop(&mut self) -> u32 {
        let halt_offset = u32::try_from(self.code.len() * 2).expect("code offset fits");
        // BRA -2 (0xAFFE): target = (PC + 4) + (-2 * 2) = PC
        self.emit(0xAFFE);
        self.nop();
        halt_offset
    }

    /// Convenience: writes 32-bit `value` to physical/P2 address `addr` using
    /// `r0` (addr) and `r1` (value).
    fn write32(&mut self, addr: u32, value: u32) {
        self.mov_l_imm(0, addr);
        self.mov_l_imm(1, value);
        self.store32(0, 1);
    }

    /// Convenience: writes 16-bit `value` to `addr` using `r0` and `r1`.
    fn write16(&mut self, addr: u32, value: u16) {
        self.mov_l_imm(0, addr);
        self.mov_l_imm(1, u32::from(value));
        self.store16(0, 1);
    }

    /// Convenience: writes 8-bit `value` to `addr` using `r0` and `r1`.
    fn write8(&mut self, addr: u32, value: u8) {
        self.mov_l_imm(0, addr);
        self.mov_l_imm(1, u32::from(value));
        self.store8(0, 1);
    }

    /// Convenience: emits one 32-byte store-queue burst (`8` words) via SQ0
    /// (`0xE000_0000`) after `QACR0` has been programmed. Uses `r2 = 0xE000_0000`
    /// and `r1` as scratch.
    fn sq0_burst(&mut self, words: [u32; 8]) {
        self.mov_l_imm(2, 0xE000_0000);
        for (i, word) in words.into_iter().enumerate() {
            self.mov_l_imm(1, word);
            self.store32_disp(2, u8::try_from(i).expect("word index < 8"), 1);
        }
        self.pref(2);
    }

    /// Finalizes the code stream and appends the 4-byte-aligned literal pool,
    /// returning raw little-endian bytes to load at boot ROM offset 0.
    fn finish(mut self) -> Vec<u8> {
        if self.code.len() % 2 != 0 {
            self.nop();
        }
        let mut pool_base_bytes = self.code.len() * 2;
        let mut pool: Vec<u32> = Vec::new();
        for (inst_idx, value) in self.literals {
            // Reuse existing identical literal if within range to keep boot ROM compact.
            let inst_pc = inst_idx * 2;
            let base_pc = (inst_pc & !3) + 4;
            let mut chosen_disp = None;
            for (slot, &existing) in pool.iter().enumerate() {
                if existing == value {
                    let target = pool_base_bytes + slot * 4;
                    if target >= base_pc {
                        let disp = (target - base_pc) / 4;
                        if disp <= 255 {
                            chosen_disp = Some(disp);
                            break;
                        }
                    }
                }
            }
            let disp = if let Some(d) = chosen_disp {
                d
            } else {
                let target = pool_base_bytes + pool.len() * 4;
                let disp = (target - base_pc) / 4;
                assert!(
                    disp <= 255,
                    "MOV.L PC-relative literal out of range (disp={disp}); add an intermediate pool"
                );
                pool.push(value);
                disp
            };
            self.code[inst_idx] |= u16::try_from(disp).expect("disp <= 255");
        }
        pool_base_bytes = self.code.len() * 2;
        let mut out = Vec::with_capacity(pool_base_bytes + pool.len() * 4);
        for word in self.code {
            out.extend_from_slice(&word.to_le_bytes());
        }
        for lit in pool {
            out.extend_from_slice(&lit.to_le_bytes());
        }
        out
    }
}

/// Runs the SH-4 until it reaches `halt_pc`, asserting a bounded step budget.
fn run_until_halt(board: &mut HollyBoard, ep: &mut SyntheticEndpoints, halt_pc: u32, limit: usize) {
    for _ in 0..limit {
        if board.sh4().cpu.regs.pc == halt_pc {
            return;
        }
        let _ = board.step_cpu(ep);
    }
    panic!(
        "SH-4 did not reach halt PC {halt_pc:#010X} within {limit} steps (stopped at {:#010X})",
        board.sh4().cpu.regs.pc
    );
}

/// Helper: programs a 64x32 two-tile RGB565 scene into CORE registers + narrow
/// VRAM (background + region array) and submits an orange triangle covering
/// the right tile via SH-4 store queue bursts (`QACR0 = 0x10 -> 0x1000_0000`).
struct SceneLayout {
    parameters: u32,
    lists: u32,
    regions: u32,
    frame: u32,
}

fn emit_scene_setup_and_ta_polygon(asm: &mut Sh4Asm, layout: &SceneLayout) {
    const P2_CORE: u32 = 0xA05F_8000;
    const P2_VRAM32: u32 = 0xA500_0000;
    const TSP: u32 = (1 << 29) | (2 << 22);
    const ISP: u32 = 7 << 29;
    const NO_LIST: u32 = 1 << 31;
    // IEEE-754 bit patterns (no host float arithmetic):
    // 0.0, 0.5, 32.0, 64.0, 96.0, 128.0.
    const F0: u32 = 0x0000_0000;
    const F0_5: u32 = 0x3F00_0000;
    const F32: u32 = 0x4200_0000;
    const F64: u32 = 0x4280_0000;
    const F96: u32 = 0x42C0_0000;
    const F128: u32 = 0x4300_0000;

    // 1. Release CORE/TA/SDRAM from power-on SOFTRESET (= 7), then program
    // CORE and TA registers via SH-4 P2 uncached writes.
    for (offset, value) in [
        (reg::SOFTRESET, 0),
        (reg::TA_GLOB_TILE_CLIP, 1),
        (reg::TA_ALLOC_CTRL, 1),
        (reg::TA_ISP_BASE, layout.parameters),
        (reg::TA_ISP_LIMIT, layout.parameters + 0x1_0000),
        (reg::TA_OL_BASE, layout.lists),
        (reg::TA_OL_LIMIT, layout.lists + 0x1_0000),
        (reg::TA_NEXT_OPB_INIT, layout.lists + 0x1000),
        (reg::PARAM_BASE, layout.parameters),
        (reg::REGION_BASE, layout.regions),
        (reg::FPU_PARAM_CFG, 0),
        (reg::ISP_BACKGND_T, (1 << 24) | (0x1000 << 1)),
        (reg::ISP_BACKGND_D, 0),
        (reg::FB_W_CTRL, 1), // RGB565
        (reg::FB_W_LINESTRIDE, 16),
        (reg::FB_W_SOF1, layout.frame),
        (reg::FB_X_CLIP, 63 << 16),
        (reg::FB_Y_CLIP, 31 << 16),
        (reg::FB_R_CTRL, (1 << 2) | 1), // RGB565 + enable
        (reg::FB_R_SOF1, layout.frame),
        (reg::FB_R_SIZE, (1 << 20) | (31 << 10) | 31), // 64 px wide, 32 lines
        (reg::VO_STARTY, 20),
        (reg::TA_LIST_INIT, 1 << 31),
    ] {
        asm.write32(P2_CORE + offset, value);
    }

    // 2. Write blue background strip at `parameters + 0x1000` (narrow VRAM).
    let bg_words: [u32; 15] = [
        0,
        TSP,
        0,
        F0,
        F0,
        F0_5,
        0x0000_00FF, // blue
        F64,
        F0,
        F0_5,
        0x0000_00FF,
        F0,
        F64,
        F0_5,
        0x0000_00FF,
    ];
    let bg_base = P2_VRAM32 + layout.parameters + 0x1000;
    for (i, &w) in bg_words.iter().enumerate() {
        asm.write32(bg_base + u32::try_from(i * 4).unwrap(), w);
    }

    // 3. Write two 5-word region array entries (left tile x=0, right tile x=1).
    let reg_words: [u32; 10] = [
        0,
        layout.lists,
        NO_LIST,
        NO_LIST,
        NO_LIST,
        (1 << 31) | (1 << 2),
        layout.lists + 32,
        NO_LIST,
        NO_LIST,
        NO_LIST,
    ];
    let reg_base = P2_VRAM32 + layout.regions;
    for (i, &w) in reg_words.iter().enumerate() {
        asm.write32(reg_base + u32::try_from(i * 4).unwrap(), w);
    }

    // 4. Configure QACR0 = 0x10 (area 4 -> physical 0x1000_0000 TA parameter FIFO)
    // and submit an opaque orange triangle over the right tile (x in 32..64).
    asm.write32(0xFF00_0038, 0x10);
    asm.sq0_burst([0x8080_0000, ISP, TSP, 0, 0, 0, 0, 0]);
    asm.sq0_burst([0xE000_0000, F32, F0, F0_5, 0, 0, 0x00FF_8000, 0]);
    asm.sq0_burst([0xE000_0000, F128, F0, F0_5, 0, 0, 0x00FF_8000, 0]);
    asm.sq0_burst([0xF000_0000, F32, F96, F0_5, 0, 0, 0x00FF_8000, 0]);
    asm.sq0_burst([0; 8]); // End-of-list

    // 5. Trigger STARTRENDER.
    asm.write32(P2_CORE + reg::STARTRENDER, 1);
}

/// Installs an ARM7DI counter program at wave RAM `0x0000` (writing to
/// `result_addr` in wave RAM) and a constant 16-bit PCM tone in slot 0.
fn install_arm_and_pcm_slot(
    board: &mut HollyBoard,
    ep: &mut SyntheticEndpoints,
    result_addr: u32,
    pcm_addr: u32,
) {
    const AICA: u32 = 0x0070_0000;
    // Tiny ARM7DI loop:
    //   LDR r0, [pc, #8]   ; load result_addr from literal at 0x10
    //   ADD r1, r1, #1     ; increment counter
    //   STR r1, [r0]       ; store to wave RAM[result_addr]
    //   B .-8              ; loop back to ADD
    //   .word result_addr
    let arm_prog: [u32; 5] = [
        0xE59F_0008, // LDR r0, [pc, #8] -> [0x00 + 8 + 8 = 0x10]
        0xE281_1001, // ADD r1, r1, #1
        0xE580_1000, // STR r1, [r0]
        0xEAFF_FFFC, // B 0x04
        result_addr,
    ];
    for (i, &word) in arm_prog.iter().enumerate() {
        board.write32(0x0080_0000 + u32::try_from(i * 4).unwrap(), word, ep);
    }

    // Write a 64-sample 16-bit PCM ramp at `pcm_addr` in wave RAM.
    for i in 0..64u32 {
        let sample: i16 = 4096 + i16::try_from(i * 64).unwrap();
        let bytes = sample.to_le_bytes();
        board.write16(
            0x0080_0000 + pcm_addr + i * 2,
            u16::from_le_bytes(bytes),
            ep,
        );
    }

    // Program AICA slot 0 (offset 0x0000): 16-bit PCM (PCMS=0), looping
    // 0..64 samples, full level, unity pitch, center pan, master volume 15.
    board.write32(AICA + MASTER, 0x000F, ep);
    // Slot 0 registers:
    // +0x00: SA[22:16] | LPCTL(bit 9) | KYONB(bit 14) | KYONEX(bit 15)
    // +0x04: SA[15:0]
    // +0x08: LSA = 0
    // +0x0C: LEA = 64
    // +0x10: AR = 31 (instant attack)
    // +0x18: OCT=0, FNS=0 (unity pitch)
    // +0x24: DISDL = 15 (bits 11:8 = 0xF), DIPAN = 0 (center)
    // +0x28: TL = 0 (full volume), bit 5 = filter bypass, resonance = 4
    board.write32(AICA + 0x04, pcm_addr & 0xFFFF, ep);
    board.write32(AICA + 0x08, 0, ep);
    board.write32(AICA + 0x0C, 64, ep);
    board.write32(AICA + 0x10, 0x001F, ep);
    board.write32(AICA + 0x18, 0x0000, ep);
    board.write32(AICA + 0x24, 0x0F00, ep);
    board.write32(AICA + 0x28, 0x0024, ep);
    let sa_hi = (pcm_addr >> 16) & 0x7F;
    board.write32(AICA, 0xC200 | sa_hi, ep); // KYONEX | KYONB | LPCTL | SA_HI
    // Release ARM7DI from reset.
    board.write32(AICA + ARM_RESET, 0, ep);
}

fn build_atomiswave_boot_rom() -> (Vec<u8>, u32) {
    const P2_G1: u32 = 0xA05F_7400;
    let mut asm = Sh4Asm::new();

    // 1. Write & read first and last bytes of 16 MiB main RAM, store readbacks at 0xAC00_0100.
    asm.write8(0xAC00_0000, 0x5A);
    asm.write8(0xACFF_FFFF, 0xA5);
    asm.mov_l_imm(0, 0xAC00_0000);
    asm.load8(3, 0);
    asm.mov_l_imm(0, 0xAC00_0100);
    asm.store8(0, 3);
    asm.mov_l_imm(0, 0xACFF_FFFF);
    asm.load8(3, 0);
    asm.mov_l_imm(0, 0xAC00_0101);
    asm.store8(0, 3);
    // Verify 16 MiB mirror at 0xAD00_0000 reads back 0x5A.
    asm.mov_l_imm(0, 0xAD00_0000);
    asm.load8(3, 0);
    asm.mov_l_imm(0, 0xAC00_0102);
    asm.store8(0, 3);

    // 2. Write & read first and last 16-bit words of 8 MiB VRAM (wide & narrow).
    asm.write16(0xA400_0000, 0x1234); // wide first
    asm.write16(0xA47F_FFFE, 0xBEEF); // wide last (covers byte 0x007F_FFFF)
    asm.write16(0xA540_0000, 0x5678); // narrow bank 1 word 0 -> wide 0x0000_0004
    asm.write16(0xA57F_FFFC, 0xCAFE); // narrow bank 1 last word -> wide 0x007F_FFFC
    asm.mov_l_imm(0, 0xA400_0000);
    asm.load16(3, 0);
    asm.mov_l_imm(0, 0xAC00_0110);
    asm.store16(0, 3);
    asm.mov_l_imm(0, 0xA47F_FFFE);
    asm.load16(3, 0);
    asm.mov_l_imm(0, 0xAC00_0112);
    asm.store16(0, 3);
    asm.mov_l_imm(0, 0xA400_0004);
    asm.load16(3, 0);
    asm.mov_l_imm(0, 0xAC00_0114);
    asm.store16(0, 3);

    // 3. Write & read first and last bytes of 2 MiB wave RAM.
    asm.write8(0xA080_0000, 0x3C);
    asm.write8(0xA09F_FFFF, 0xC3);
    asm.mov_l_imm(0, 0xA080_0000);
    asm.load8(3, 0);
    asm.mov_l_imm(0, 0xAC00_0120);
    asm.store8(0, 3);
    asm.mov_l_imm(0, 0xA09F_FFFF);
    asm.load8(3, 0);
    asm.mov_l_imm(0, 0xAC00_0121);
    asm.store8(0, 3);

    // 4. Submit TA opaque orange polygon via SH-4 store queue and trigger STARTRENDER.
    let layout = SceneLayout {
        parameters: 0x0010_0000,
        lists: 0x0020_0000,
        regions: 0x0030_0000,
        frame: 0x0040_0000,
    };
    emit_scene_setup_and_ta_polygon(&mut asm, &layout);

    // 5. Arm Holly G1 DMA targeting 0x0C00_2000 for 64 bytes (device -> memory),
    // jumping into main RAM to assert SB_GDST = 1 so Boot ROM is never fetched
    // while G1 DMA holds the bus.
    asm.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x4F),
    );
    asm.write32(P2_G1 + SB_GDSTAR, 0x0C00_2000);
    asm.write32(P2_G1 + SB_GDLEN, 64);
    asm.write32(P2_G1 + SB_GDDIR, 1);
    asm.write32(P2_G1 + SB_GDEN, 1);
    let halt_pc = asm.write32_from_ram_and_halt(0xAC00_0800, P2_G1 + SB_GDST, 1);
    (asm.finish(), halt_pc)
}

fn verify_atomiswave_audio_and_roundtrip(
    board: &mut HollyBoard,
    ep: &mut SyntheticEndpoints,
    profile: BoardProfile,
) {
    install_arm_and_pcm_slot(board, ep, 0x0000_1000, 0x0000_4000);
    let mut native_before = Vec::new();
    for _ in 0..32 {
        native_before.push(board.step_sound_sample(ep, false));
    }
    let arm_count = board.peek32(0x0080_1000, ep);
    assert!(
        arm_count > 1_000,
        "ARM7DI should execute inside 32 samples, got {arm_count}"
    );
    assert!(
        native_before.iter().any(|&[l, r]| l != 0 || r != 0),
        "AICA PCM slot must emit non-silent audio"
    );

    let snap = board.save_snapshot();
    let wire = snap.state.to_wire();
    let decoded = HollyBoardState::from_wire(profile, &wire).expect("wire decode");
    assert_eq!(decoded, snap.state);
    let hash_at_cut = board.state_hash();

    let mut ref_native = Vec::new();
    let mut ref_host = Vec::new();
    for _ in 0..16 {
        ref_native.push(board.step_sound_sample(ep, false));
        ref_host.push(board.pull_host_audio_sample());
    }
    let hash_after = board.state_hash();
    assert_ne!(hash_after, hash_at_cut);

    let mut bad_state = *snap.state;
    bad_state.kind = top_holly_board::BoardKind::Naomi;
    assert_eq!(board.restore_state(&bad_state), Err(StateError::Identity));
    assert_eq!(board.state_hash(), hash_after);

    board.restore_snapshot(&snap).expect("restore snapshot");
    assert_eq!(board.state_hash(), hash_at_cut);

    // The fast path of the ARM7DI replays what the model did.
    let mut replay_native = Vec::new();
    let mut replay_host = Vec::new();
    for _ in 0..16 {
        replay_native.push(board.step_sound_sample(ep, true));
        replay_host.push(board.pull_host_audio_sample());
    }
    assert_eq!(replay_native, ref_native);
    assert_eq!(replay_host, ref_host);
    assert_eq!(board.state_hash(), hash_after);
}

fn assert_orange_blue_scanlines(board: &HollyBoard, label: &str) {
    let mut line = [Output::default(); 64];
    for y in [20u32, 35, 51] {
        assert!(board.read_scanline(false, y, &mut line));
        let colours = [0, 31, 32, 63].map(|x| line[x].colour);
        assert_eq!(
            colours,
            [[0, 0, 0xF8], [0, 0, 0xF8], [0xF8, 0x80, 0], [0xF8, 0x80, 0]],
            "{label} scanline {y}"
        );
    }
    assert!(!board.read_scanline(false, 19, &mut line));
    assert!(!board.read_scanline(false, 52, &mut line));
}

fn verify_atomiswave_g1_and_render(
    board: &mut HollyBoard,
    ep: &mut SyntheticEndpoints,
    g1_payload: &[u8],
) {
    assert_eq!(board.next_event_at(ep), Some(10_000));
    assert!(matches!(
        board.g1_readiness(ep),
        G1Poll::Pending {
            retry_at: Some(10_000),
            ..
        }
    ));
    assert!(matches!(
        board.step_g1_dma(ep),
        G1StepOutcome::Pending {
            retry_at: Some(10_000),
            ..
        }
    ));
    assert_eq!(ep.g1.commit_calls, 0);
    assert_eq!(ep.g1.cursor, 0);
    assert_eq!(board.main_ram().bytes()[0x2000..0x2040], [0u8; 64]);

    board.set_now(10_000, ep);
    assert!(matches!(
        board.step_g1_dma(ep),
        G1StepOutcome::Committed {
            valid_bytes: 32,
            state: G1TransferState::InProgress,
            ..
        }
    ));
    assert!(matches!(
        board.step_g1_dma(ep),
        G1StepOutcome::Committed {
            valid_bytes: 32,
            state: G1TransferState::Completed,
            ..
        }
    ));
    assert_eq!(ep.g1.commit_calls, 2);
    assert_eq!(&board.main_ram().bytes()[0x2000..0x2040], g1_payload);
    assert_ne!(
        board.irq().read(SB_ISTNRM).unwrap_or(0) & (1 << normal::G1_DMA_DONE),
        0
    );
    assert_eq!(board.irq().read(SB_ISTERR), Some(0));

    let req = board.take_requests();
    assert!(req.render);
    assert!(!req.reset);
    assert!(board.execute_render(
        Duration {
            isp: 100,
            tsp: 200,
            video: 300,
        },
        ep,
    ));
    board.advance_render(300, ep);
    let istnrm = board.irq().read(SB_ISTNRM).unwrap_or(0);
    assert_ne!(istnrm & (1 << normal::RENDER_DONE_ISP), 0);
    assert_ne!(istnrm & (1 << normal::RENDER_DONE_TSP), 0);
    assert_ne!(istnrm & (1 << normal::RENDER_DONE_VIDEO), 0);
    assert_orange_blue_scanlines(board, "Atomiswave");
}

#[test]
fn witness_1_atomiswave_16_8_2_end_to_end() {
    let profile = BoardProfile::ATOMISWAVE;
    let mut board = HollyBoard::power_on(profile);
    let mut ep = SyntheticEndpoints::new(
        profile.boot_window_len as usize,
        profile.backup_window_len as usize,
    );

    let g1_payload: Vec<u8> = (0u8..64)
        .map(|b| b.wrapping_mul(5).wrapping_add(0x11))
        .collect();
    ep.g1 = SyntheticG1::new(g1_payload.clone(), 500);
    ep.g1.stall_until = Some(10_000);

    let (boot_rom, halt_pc) = build_atomiswave_boot_rom();
    ep.load_boot_bytes(0, &boot_rom);

    assert_eq!(board.sh4().cpu.regs.pc, 0xA000_0000);
    run_until_halt(&mut board, &mut ep, halt_pc, 2_000);

    // Verify 16/8/2 boundary readbacks recorded by the SH-4 program.
    assert_eq!(board.peek8(0x0C00_0100, &ep), 0x5A);
    assert_eq!(board.peek8(0x0C00_0101, &ep), 0xA5);
    assert_eq!(board.peek8(0x0C00_0102, &ep), 0x5A);
    assert_eq!(board.peek16(0x0C00_0110, &ep), 0x1234);
    assert_eq!(board.peek16(0x0C00_0112, &ep), 0xBEEF);
    assert_eq!(board.peek16(0x0C00_0114, &ep), 0x5678);
    assert_eq!(board.peek16(0x057F_FFFC, &ep), 0xCAFE);
    assert_eq!(board.peek8(0x0C00_0120, &ep), 0x3C);
    assert_eq!(board.peek8(0x0C00_0121, &ep), 0xC3);

    verify_atomiswave_g1_and_render(&mut board, &mut ep, &g1_payload);
    verify_atomiswave_audio_and_roundtrip(&mut board, &mut ep, profile);
}

fn build_naomi_boot_rom(mie_cmd_hdr: RawHeader) -> (Vec<u8>, u32) {
    const TABLE: u32 = 0x0D20_0000;
    const REPLY: u32 = 0x0D20_0400;
    const P2_TABLE: u32 = 0xA000_0000 | TABLE;
    const P2_MAPLE: u32 = 0xA05F_6C00;
    const P2_G1: u32 = 0xA05F_7400;

    let mut asm = Sh4Asm::new();

    // 1. Distinct sentinels in lower vs. upper 16 MiB main RAM.
    asm.write8(0xAC00_0000, 0x11);
    asm.write8(0xACFF_FFFF, 0x22);
    asm.write8(0xAD00_0000, 0xAA);
    asm.write8(0xADFF_FFFF, 0xBB);

    // 2. Distinct sentinels in lower vs. upper 8 MiB VRAM (wide & narrow).
    asm.write16(0xA400_0000, 0x0101);
    asm.write16(0xA480_0000, 0x8080);
    asm.write16(0xA4FF_FFFE, 0xF1F1);
    asm.write16(0xA5C0_0000, 0xC0C0);
    asm.write16(0xA5FF_FFFC, 0xD0D0);

    // 3. Distinct sentinels in lower 2 MiB vs. upper 6 MiB wave RAM.
    asm.write8(0xA080_0000, 0x33);
    asm.write8(0xA09F_FFFF, 0x44);
    asm.write8(0xA0A0_0000, 0xCC);
    asm.write8(0xA0FF_FFFF, 0xDD);

    // 4. Build TA scene completely inside upper 8 MiB VRAM (> 0x0080_0000).
    let upper_scene = SceneLayout {
        parameters: 0x0090_0000,
        lists: 0x00A0_0000,
        regions: 0x00B0_0000,
        frame: 0x00C0_0000,
    };
    emit_scene_setup_and_ta_polygon(&mut asm, &upper_scene);

    // 5. Build Maple DMA table in upper 16 MiB RAM sending raw MIE command 0x86.
    asm.write32(P2_TABLE, (1 << 31) | 2);
    asm.write32(P2_TABLE + 4, REPLY);
    asm.write32(P2_TABLE + 8, mie_cmd_hdr.to_word());
    asm.write32(P2_TABLE + 12, 0xCAFE_0015);
    asm.write32(P2_TABLE + 16, 0x0000_0001);
    asm.write32(P2_MAPLE + SB_MDAPRO, 0x6155_407F);
    asm.write32(P2_MAPLE + SB_MSYS, 0xFFFF_0000);
    asm.write32(P2_MAPLE + SB_MDSTAR, TABLE);
    asm.write32(P2_MAPLE + SB_MDEN, 1);
    asm.write32(P2_MAPLE + SB_MDST, 1);

    // 6. Arm G1 DMA into upper 16 MiB main RAM from a main-RAM trampoline.
    asm.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x7F),
    );
    asm.write32(P2_G1 + SB_GDSTAR, 0x0D10_0000);
    asm.write32(P2_G1 + SB_GDLEN, 64);
    asm.write32(P2_G1 + SB_GDDIR, 1);
    asm.write32(P2_G1 + SB_GDEN, 1);
    let halt_pc = asm.write32_from_ram_and_halt(0xAC00_0800, P2_G1 + SB_GDST, 1);
    (asm.finish(), halt_pc)
}

fn verify_naomi_maple_audio_and_roundtrip(
    board: &mut HollyBoard,
    ep: &mut SyntheticEndpoints,
    profile: BoardProfile,
    mie_cmd_hdr: RawHeader,
    expected_reply: &[u32],
) {
    const REPLY: u32 = 0x0D20_0400;

    assert!(matches!(
        board.step_maple(ep),
        MapleStepOutcome::Pending {
            port: 0,
            retry_at: Some(20_000),
            ..
        }
    ));
    assert_eq!(ep.maple.submitted.len(), 1);
    assert_eq!(
        ep.maple.submitted[0],
        (0, vec![mie_cmd_hdr.to_word(), 0xCAFE_0015, 0x0000_0001])
    );

    board.set_now(20_000, ep);
    assert!(matches!(
        board.step_maple(ep),
        MapleStepOutcome::ChunkReceived {
            port: 0,
            chunk_words: 8,
            total_words: 8,
            ..
        }
    ));
    assert!(matches!(
        board.step_maple(ep),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 12,
        }
    ));
    assert_ne!(
        board.irq().read(SB_ISTNRM).unwrap_or(0) & (1 << normal::MAPLE_DMA_DONE),
        0
    );
    for (i, &word) in expected_reply.iter().enumerate() {
        let addr = REPLY + u32::try_from(i * 4).unwrap();
        assert_eq!(board.peek32(addr, ep), word, "Maple 0x86 reply word {i}");
    }

    // Exercise ARM7DI writing into upper 6 MiB wave RAM and playing PCM from it.
    install_arm_and_pcm_slot(board, ep, 0x0060_0000, 0x0050_0000);
    for _ in 0..24 {
        let _ = board.step_sound_sample(ep, false);
    }
    let upper_arm_count = board.peek32(0x0080_0000 + 0x0060_0000, ep);
    assert!(
        upper_arm_count > 500,
        "ARM7DI must write into 8 MiB wave RAM at 0x0060_0000, got {upper_arm_count}"
    );
    assert_eq!(
        board.peek32(0x0080_0000 + 0x0020_0000, ep) & 0xFFFF_FF00,
        0,
        "ARM7DI write to 0x0060_0000 must not alias 0x0020_0000"
    );

    // Deterministic save/restore round-trip on 32/16/8 MiB profile.
    let snap = board.save_snapshot();
    let wire = snap.state.to_wire();
    let decoded = HollyBoardState::from_wire(profile, &wire).expect("NAOMI wire decode");
    assert_eq!(decoded, snap.state);
    let hash_cut = board.state_hash();

    let mut ref_audio = Vec::new();
    for _ in 0..16 {
        ref_audio.push(board.step_sound_sample(ep, false));
    }
    assert!(
        ref_audio.iter().any(|&[l, r]| l != 0 || r != 0),
        "NAOMI upper-wave-RAM PCM slot must emit non-silent audio"
    );
    let hash_end = board.state_hash();
    assert_ne!(hash_end, hash_cut);

    board.restore_snapshot(&snap).expect("NAOMI restore");
    assert_eq!(board.state_hash(), hash_cut);

    // The fast path of the ARM7DI replays what the model did.
    let mut replay_audio = Vec::new();
    for _ in 0..16 {
        replay_audio.push(board.step_sound_sample(ep, true));
    }
    assert_eq!(replay_audio, ref_audio);
    assert_eq!(board.state_hash(), hash_end);
}

fn verify_naomi_g1_and_upper_vram_render(
    board: &mut HollyBoard,
    ep: &mut SyntheticEndpoints,
    g1_payload: &[u8],
) {
    assert!(matches!(
        board.step_g1_dma(ep),
        G1StepOutcome::Committed {
            valid_bytes: 32,
            state: G1TransferState::InProgress,
            ..
        }
    ));
    assert!(matches!(
        board.step_g1_dma(ep),
        G1StepOutcome::Committed {
            valid_bytes: 32,
            state: G1TransferState::Completed,
            ..
        }
    ));
    assert_eq!(
        &board.main_ram().bytes()[0x0110_0000..0x0110_0040],
        g1_payload
    );
    assert_eq!(
        &board.main_ram().bytes()[0x0010_0000..0x0010_0040],
        &[0u8; 64]
    );

    assert!(board.take_requests().render);
    let mut external_vram = board.vram().bytes().to_vec();
    render_with(
        &board.render_snapshot(),
        &mut external_vram,
        VramGeometry::NAOMI,
    );
    assert!(board.execute_render(
        Duration {
            isp: 100,
            tsp: 200,
            video: 300,
        },
        ep,
    ));
    assert_eq!(board.vram().bytes(), &external_vram[..]);
    assert_orange_blue_scanlines(board, "NAOMI upper-VRAM");
}

#[test]
fn witness_2_naomi_32_16_8_end_to_end() {
    let profile = BoardProfile::NAOMI;
    let mut board = HollyBoard::power_on(profile);
    let mut ep = SyntheticEndpoints::new(
        profile.boot_window_len as usize,
        profile.backup_window_len as usize,
    );

    let g1_payload: Vec<u8> = (0u8..64)
        .map(|b| b.wrapping_mul(7).wrapping_add(0x23))
        .collect();
    ep.g1 = SyntheticG1::new(g1_payload.clone(), 400);

    let mie_cmd_hdr = RawHeader {
        command: 0x86,
        recipient: 0x20,
        sender: 0x00,
        payload_words: 2,
    };
    let mie_reply_hdr = mie_cmd_hdr.reply(0x86, 11);
    let chunk1 = vec![
        mie_reply_hdr.to_word(),
        0x1111_0001,
        0x1111_0002,
        0x1111_0003,
        0x1111_0004,
        0x1111_0005,
        0x1111_0006,
        0x1111_0007,
    ];
    let chunk2 = vec![0x2222_0008, 0x2222_0009, 0x2222_000A, 0x2222_000B];
    ep.maple.push_script(vec![
        MapleScriptStep::PendingUntil(20_000),
        MapleScriptStep::Chunk {
            words: chunk1.clone(),
            is_final: false,
        },
        MapleScriptStep::Chunk {
            words: chunk2.clone(),
            is_final: true,
        },
    ]);

    let (boot_rom, halt_pc) = build_naomi_boot_rom(mie_cmd_hdr);
    ep.load_boot_bytes(0, &boot_rom);

    run_until_halt(&mut board, &mut ep, halt_pc, 3_000);

    // Assert zero aliasing across 32 MiB RAM, 16 MiB VRAM and 8 MiB wave RAM.
    assert_eq!(board.peek8(0x0C00_0000, &ep), 0x11);
    assert_eq!(board.peek8(0x0CFF_FFFF, &ep), 0x22);
    assert_eq!(board.peek8(0x0D00_0000, &ep), 0xAA);
    assert_eq!(board.peek8(0x0DFF_FFFF, &ep), 0xBB);
    assert_eq!(board.peek8(0x0E00_0000, &ep), 0x11);
    assert_eq!(board.peek8(0x0F00_0000, &ep), 0xAA);

    assert_eq!(board.peek16(0x0400_0000, &ep), 0x0101);
    assert_eq!(board.peek16(0x0480_0000, &ep), 0x8080);
    assert_eq!(board.peek16(0x04FF_FFFE, &ep), 0xF1F1);
    assert_eq!(board.peek16(0x0480_0004, &ep), 0xC0C0);
    assert_eq!(board.peek16(0x05FF_FFFC, &ep), 0xD0D0);
    assert_eq!(board.peek16(0x0400_0004, &ep), 0x0000);

    assert_eq!(board.peek8(0x0080_0000, &ep), 0x33);
    assert_eq!(board.peek8(0x009F_FFFF, &ep), 0x44);
    assert_eq!(board.peek8(0x00A0_0000, &ep), 0xCC);
    assert_eq!(board.peek8(0x00FF_FFFF, &ep), 0xDD);

    verify_naomi_g1_and_upper_vram_render(&mut board, &mut ep, &g1_payload);

    let mut expected_reply = chunk1;
    expected_reply.extend(chunk2);
    verify_naomi_maple_audio_and_roundtrip(
        &mut board,
        &mut ep,
        profile,
        mie_cmd_hdr,
        &expected_reply,
    );
}

struct ParityOutput {
    main_ram: Vec<u8>,
    vram: Vec<u8>,
    wave_ram: Vec<u8>,
    pixels: Vec<[u8; 3]>,
    native_audio: Vec<[i16; 2]>,
    host_audio: Vec<[i16; 2]>,
}

fn run_parity_program(profile: BoardProfile) -> ParityOutput {
    let mut board = HollyBoard::power_on(profile);
    let mut ep = SyntheticEndpoints::new(
        profile.boot_window_len as usize,
        profile.backup_window_len as usize,
    );

    let mut asm = Sh4Asm::new();
    // Write patterned words to main RAM, backup SRAM, VRAM wide & narrow, and wave RAM.
    asm.write32(0xAC00_0200, 0xDEAD_BEEF);
    asm.write32(0xACFF_FFFC, 0x1357_9BDF);
    asm.write32(0xA020_0000, 0xABCD_EF01);
    asm.write16(0xA400_0000, 0x4242);
    asm.write16(0xA57F_FFFC, 0x9999);
    asm.write32(0xA080_2000, 0x55AA_33CC);

    let layout = SceneLayout {
        parameters: 0x0010_0000,
        lists: 0x0020_0000,
        regions: 0x0030_0000,
        frame: 0x0040_0000,
    };
    emit_scene_setup_and_ta_polygon(&mut asm, &layout);
    let halt_off = asm.halt_loop();
    let boot_rom = asm.finish();
    ep.load_boot_bytes(0, &boot_rom);

    run_until_halt(&mut board, &mut ep, 0xA000_0000 + halt_off, 2_000);
    assert!(board.take_requests().render);
    assert!(board.execute_render(
        Duration {
            isp: 64,
            tsp: 128,
            video: 256,
        },
        &ep,
    ));
    board.advance_render(256, &ep);

    let mut pixels = Vec::with_capacity(32 * 64);
    let mut line = [Output::default(); 64];
    for y in 20..52 {
        assert!(board.read_scanline(false, y, &mut line));
        pixels.extend(line.iter().map(|out| out.colour));
    }

    install_arm_and_pcm_slot(&mut board, &mut ep, 0x0000_1000, 0x0000_4000);
    let mut native_audio = Vec::with_capacity(64);
    let mut host_audio = Vec::with_capacity(64);
    for _ in 0..64 {
        native_audio.push(board.step_sound_sample(&mut ep, false));
        host_audio.push(board.pull_host_audio_sample());
    }

    // Verify Channel::Graphics DMA works identically on both profiles.
    let _ = board.step_bus_dma(Channel::Graphics, &mut ep);

    ParityOutput {
        main_ram: board.main_ram().bytes().to_vec(),
        vram: board.vram().bytes().to_vec(),
        wave_ram: board.wave_ram().bytes().to_vec(),
        pixels,
        native_audio,
        host_audio,
    }
}

#[test]
fn witness_3_dreamcast_vs_atomiswave_parity_r3() {
    // 1. Compare DC 16/8/2 against AW 16/8/2 with equal clocks.
    let dc = run_parity_program(BoardProfile::DREAMCAST);
    let aw_same_clock =
        run_parity_program(BoardProfile::ATOMISWAVE.with_clocks(BoardClocks::DREAMCAST));
    assert!(
        dc.native_audio.iter().any(|&[l, r]| l != 0 || r != 0),
        "parity witness must produce non-silent native audio"
    );
    assert!(
        dc.host_audio.iter().any(|&[l, r]| l != 0 || r != 0),
        "parity witness must produce non-silent 48 kHz resampled audio"
    );
    assert_eq!(
        dc.main_ram, aw_same_clock.main_ram,
        "main RAM parity (equal clocks)"
    );
    assert_eq!(dc.vram, aw_same_clock.vram, "VRAM parity (equal clocks)");
    assert_eq!(
        dc.wave_ram, aw_same_clock.wave_ram,
        "wave RAM parity (equal clocks)"
    );
    assert_eq!(
        dc.pixels, aw_same_clock.pixels,
        "pixel parity (equal clocks)"
    );
    assert_eq!(
        dc.native_audio, aw_same_clock.native_audio,
        "native 44.1 kHz audio parity (equal clocks)"
    );
    assert_eq!(
        dc.host_audio, aw_same_clock.host_audio,
        "48 kHz resampled audio parity (equal clocks)"
    );

    // 2. Compare DC 16/8/2 against AW 16/8/2 with their native clock grids.
    let aw_native = run_parity_program(BoardProfile::ATOMISWAVE);
    assert_eq!(
        dc.main_ram, aw_native.main_ram,
        "main RAM parity (native clocks)"
    );
    assert_eq!(dc.vram, aw_native.vram, "VRAM parity (native clocks)");
    assert_eq!(
        dc.wave_ram, aw_native.wave_ram,
        "wave RAM parity (native clocks)"
    );
    assert_eq!(dc.pixels, aw_native.pixels, "pixel parity (native clocks)");
    assert_eq!(
        dc.native_audio, aw_native.native_audio,
        "native 44.1 kHz audio parity (native clocks)"
    );
    assert_eq!(
        dc.host_audio, aw_native.host_audio,
        "48 kHz resampled audio parity (native clocks)"
    );
}
