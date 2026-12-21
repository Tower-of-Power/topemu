// SPDX-License-Identifier: MPL-2.0
//! Pocket Camera / Game Boy Camera — `MAC-GBD` controller and Mitsubishi `M64282FP` artificial retina sensor.
//!
//! # Used in
//!
//! Game Boy Camera / Pocket Camera retail and promo cartridges (`$FC`, PCBs
//! `MGB-MGBD-10` / `MGB-MGBD-X2`: `U1 MAC-GBD`, `U2 1 MiB Mask ROM`, `U3
//! 128 KiB SRAM`, CR2025 battery, and `M64282FP` CMOS sensor board) \[1]\[2]\[4].
//!
//! # Overview
//!
//! The `MAC-GBD` ASIC combines an MBC-style 6-bit ROM / 4-bit SRAM banking
//! controller (1 MiB ROM, 128 KiB battery-backed SRAM) with a hardware bridge
//! to the Mitsubishi `M64282FP` 128×128 (128×112 cropped output) analog image
//! sensor and a 4×4×3 threshold dithering unit. The controller is clocked by
//! the cartridge `PHI` signal divided by 2 (524.288 kHz normal speed,
//! 1.048576 MHz CGB double speed; paused during `HALT` and `STOP`). Upon
//! capture completion, the processed 128×112 2bpp tile image (224 tiles =
//! 3,584 bytes) is stored in SRAM bank 0 at `$A100–$AEFF` \[1]\[2]\[3].
//!
//! # Register / port map
//!
//! ## Mapper control registers (`$0000–$5FFF`, write-only)
//!
//! ```text
//! CPU window    Dir  Name       Bits  Reset  Function
//! $0000-$1FFF   W    RAMG       3..0  $0     RAM write enable: (val & $0F) == $0A allows SRAM writes
//!                                            (SRAM reads and CAM register R/W are ALWAYS enabled)
//! $2000-$3FFF   W    ROMB       5..0  $01    ROM bank for $4000-$7FFF ($00-$3F; 0 maps bank 0)
//! $4000-$5FFF   W    RAMB/CAM   4..0  $00    Bit 4 = 0: map SRAM bank (val & $0F) at $A000-$BFFF
//!                                            Bit 4 = 1: map CAM registers at $A000-$BFFF (mirrored / $80)
//! ```
//!
//! ## `MAC-GBD` / `M64282FP` I/O registers (`$A000–$BFFF` when bit 4 of `$4000` is 1, mirrored every `$80` bytes)
//!
//! ```text
//! Offset (&$7F) Dir  Name       Reset  M64282FP / MAC-GBD fields
//! $00           R/W  CAPTURE    $00    Bit 0: 1 = start capture / busy, 0 = idle (ONLY readable reg!)
//!                                      Bits 2..1: 1-D filter P/M select (M64282FP regs 4-6)
//!                                      Bits 7..3: always 0 on read
//! $01           W    GAIN_EDGE  $00    Reg 1: Bit 7=N (excl. V edge), Bits 6..5=VH, Bits 4..0=G (gain 0..31)
//! $02           W    EXP_HI     $00    Reg 2: Exposure steps high byte (MSB)
//! $03           W    EXP_LO     $00    Reg 3: Exposure steps low byte (LSB; 16 PHI cycles/step)
//! $04           W    EDGE_INV   $00    Reg 7: Bit 7=E3, Bits 6..4=edge ratio idx, Bit 3=I (invert), Bits 2..0=Vref
//! $05           W    ZERO_CAL   $00    Reg 0: Zero-point calibration (Z) & voltage reference offset (O)
//! $06-$35       W    DITHER     $00    48-byte 4x4x3 dithering matrix: base = 6 + ((x&3) + (y&3)*4)*3
//! $36-$7F       -    Unused     -      Writes ignored; reads return $00
//! ```
//!
//! All CAM registers `$01–$7F` are write-only and return `$00` on read; only
//! offset `$00` returns its lower 3 bits (`val & $07`) (consensus \[1]\[2]\[3]).
//!
//! # Behaviour and quirks
//!
//! 1. **RAM/register conflict while capturing.**
//!    - Reading SRAM and reading/writing CAM registers do **not** require
//!      `RAMG == $xA`; `RAMG` gates only CPU writes to SRAM (consensus \[1]\[2]).
//!    - While capture is active (`CAPTURE` bit 0 == `1`), the `MAC-GBD` owns
//!      the SRAM bus: **CPU reads from ANY SRAM bank (`$A000–$BFFF` when
//!      registers are not mapped) return `$00`**, and **CPU writes to SRAM are
//!      silently ignored**. Meanwhile, `CAPTURE` (`$A000` in register mode)
//!      remains readable so software can poll bit 0 for completion (consensus
//!      \[1]\[2]).
//!
//! 2. **Capture timing (`PHI` clock domain).**
//!    The `MAC-GBD` divides `PHI` by 2; because `PHI` stops during `HALT` and
//!    `STOP` and doubles in CGB double speed, capture duration scales with CPU
//!    speed and pauses while halted/stopped \[1]\[2]:
//!    - Sensor clocks: `16223 + (N ? 0 : 256) + 8 * exposure` \[2] (`Gameboy_Camera.md:191-214`).
//!    - Normal-speed T-cycles (`SameBoy` contract `Core/camera.c:155`,
//!      `Core/timing.c:507-526`):
//!      `T = 129792 + (N ? 0 : 2048) + 64 * exposure + (phi_align & 4)`
//!      (equivalent to `4 * (32448 + (N ? 0 : 512) + 16 * exposure)` plus 4-T
//!      half-`PHI` phase alignment; Pan Docs lists `32446` M-cycles, a 2 M-cycle
//!      difference). `TopEmu` adopts `SameBoy`'s exact `PHI`-clocked countdown so
//!      timing tests and game wait loops match `SameBoy` (`single-source (SameBoy)`).
//!    - **Mid-capture cancellation:** Pan Docs reports that clearing bit 0 of
//!      `$A000` pauses capture on real hardware and writing `1` resumes with the
//!      original parameters; `SameBoy` ignores cancellation and keeps bit 0 set
//!      (`Core/camera.c:158-163`). `TopEmu` follows `SameBoy` (ignore cancel while
//!      capturing) and tracks pause/resume behavior in U-2058.
//!
//! 3. **M64282FP sensor processing pipeline.**
//!    Given the latched 128×112 8-bit linear greyscale input frame `I[x, y]`:
//!    - **Gain and exposure (`$A001[4:0]`, `$A002–$A003`):**
//!      `SameBoy` scales `I[x, y]` by the 32-entry analog gain LUT
//!      (`0.8809390 .. 1.6669808`) and multiplies by `exposure / 0x1000`
//!      (\[1] `Core/camera.c:41-61`). Note `exposure` ranges `0..65535` (typical
//!      indoor lighting `$0800`; sunlight `$0030`).
//!    - **Edge enhancement and inversion (`$A000[2:1]`, `$A001[7:5]`, `$A004[7:3]`):**
//!      Edge enhancement ratio `alpha` from `$A004[6:4]` is `{0.5, 0.75, 1.0,
//!      1.25, 2.0, 3.0, 4.0, 5.0}` (consensus \[1]\[2]).
//!      - 2D enhancement mode (`(A001 & $E0) == $E0`, i.e. `N=1, VH=11` with
//!        `E3=0`): `P' = P + alpha * (4*P - P_W - P_E - P_N - P_S)`, clamping
//!        out-of-bounds neighbor coordinates to frame edges (`0` or `127`/`111`)
//!        \[1]\[2].
//!      - 1D filtering / horizontal enhancement (`N=0`) and image inversion
//!        (`$A004` bit 3 `I = 1`) follow the M64282FP mode table in Pan Docs
//!        `Gameboy_Camera.md:369-456` \[2].
//!      - `A005` zero-point calibration and analog voltage offset are currently
//!        unmodeled in `SameBoy` and mGBA (U-2058).
//!    - **4×4×3 threshold dithering (`$A006–$A035`):**
//!      For pixel `(x, y)`, `base = 6 + ((x & 3) + (y & 3) * 4) * 3`; comparing
//!      the processed value against `reg[base+0]`, `reg[base+1]`, `reg[base+2]`
//!      yields 2-bit Game Boy shade `3` (`< r0`), `2` (`< r1`), `1` (`< r2`),
//!      or `0` (`>= r2`), packed into 2bpp Game Boy tiles (16 tiles/row × 14
//!      tile rows = 224 tiles = 3,584 bytes) at SRAM bank 0 `$A100–$AEFF`
//!      (consensus \[1]\[2]\[3]).
//!    - *Divergence (commit vs lazy read):* `SameBoy` (`Core/memory.c:442-444`,
//!      `Core/camera.c:64-109`) re-evaluates the camera image lazily on reads of
//!      SRAM bank 0 `$A100–$AEFF`, whereas real hardware and mGBA commit the
//!      2bpp tile bytes into SRAM bank 0 upon capture completion (`battery_dirty = true`)
//!      \[2]\[3]. `TopEmu` commits the 3,584-byte tile buffer into SRAM bank 0
//!      when the capture countdown expires so subsequent CPU edits to
//!      `$A100–$AEFF` and later register changes match real hardware.
//!
//! 4. **Canonical camera input specification (deterministic session contract).**
//!    Sessions and movie/replay logs record camera input frames in this exact
//!    canonical format so replays are bit-identical across hosts:
//!    - **Dimensions:** `128 × 112` pixels (width `128`, height `112`),
//!      representing the cropped 14×16-tile window of the M64282FP sensor
//!      (row-major, top-to-bottom, left-to-right; neighbor taps for edge
//!      filtering clamp to `[0, 127] × [0, 111]`).
//!    - **Pixel format:** 8-bit unsigned linear greyscale (`L8`, 1 byte/pixel;
//!      `$00` = black, `$FF` = white). Total frame payload = **14,336 bytes**.
//!      Host RGB/YUV webcam frames are converted to `L8` in the host layer
//!      before crossing into `top-core`.
//!    - **Input limits:** Exactly 14,336 bytes per latched frame; at most one
//!      frame is consumed per capture-start edge (`CAPTURE` bit 0 transitioning
//!      `0 -> 1`). Frames submitted while no capture is starting are buffered
//!      as the host's latest preview image and are not visible inside `top-core`
//!      until the next `0 -> 1` edge. When no host source is attached, the core
//!      uses a **deterministic** synthetic fallback pattern (e.g. deterministic
//!      hash of `(x, y, capture_seq)` — NEVER host RNG or wall-clock time).
//!    - **Capture-latch timing:** The 128×112 `L8` frame is sampled and
//!      latched atomically at the exact CPU write cycle where `CAPTURE` bit 0
//!      transitions `0 -> 1`. `top-core` never blocks on asynchronous webcam
//!      callbacks; the deterministic `PHI`-clocked countdown runs to zero, then
//!      writes the 3,584-byte 2bpp tile result to SRAM bank 0 `$A100–$AEFF`,
//!      marks `battery_dirty = true`, and clears `CAPTURE` bit 0.
//!
//! # Known unknowns
//!
//! - `U-2058` — Pocket Camera mid-capture pause/resume semantics, `A005` calibration curve, and progressive pixel write visibility during capture.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/camera.c:1-179`, `Core/camera.h:1-26`, `Core/memory.c:432-445,877-880,1246-1249,1287-1290`,
//!    `Core/timing.c:507-526`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/Gameboy_Camera.md:1-566` (compiled from Antonio Niño Díaz `gbcam-rev-engineer`).
//! 3. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc/pocket-cam.c:1-142`, `include/mgba/internal/gb/mbc.h:27-30`.
//! 4. MAME 0.289 software list (`gameboy.xml`, CC0-1.0), `gboycam`, `pockcam`, `gboycamg`, `debagame`.

use alloc::vec;
use top_state::{MemBlock, Pod};

/// Canonical sensor frame width in pixels (cropped 16-tile window).
pub const FRAME_WIDTH: usize = 128;
/// Canonical sensor frame height in pixels (cropped 14-tile window).
pub const FRAME_HEIGHT: usize = 112;
/// Canonical `128 × 112` 8-bit linear greyscale (`L8`) frame size in bytes.
pub const FRAME_PIXELS: usize = FRAME_WIDTH * FRAME_HEIGHT;
/// Volatile sensor staging stored after SRAM in the cartridge `MemBlock`:
/// `[0..FRAME_PIXELS)` = latest host preview frame,
/// `[FRAME_PIXELS..2*FRAME_PIXELS)` = frame latched at the active capture edge.
pub const EXTRA_BLOCK_BYTES: usize = FRAME_PIXELS * 2;

const OUTPUT_OFFSET: usize = 0x0100;
const OUTPUT_BYTES: usize = 3584;
const CAM_REG_COUNT: usize = 0x36;
const MAX_CAPTURE_M_CYCLES: u32 = 32_448 + 512 + 16 * 65_535 + 1;

/// 32-entry Q16 (`1.0 = 65_536`) analog gain curve spanning `0.8809390 .. 1.6669808`.
const GAIN_Q16: [u32; 32] = [
    57_733, 58_933, 60_158, 61_409, 62_685, 63_988, 65_318, 66_676, 68_062, 69_477, 70_921, 72_395,
    73_900, 75_436, 77_004, 78_605, 80_239, 81_907, 83_610, 85_347, 87_122, 88_933, 90_781, 92_668,
    94_594, 96_561, 98_568, 100_617, 102_708, 104_843, 107_023, 109_247,
];

/// Edge enhancement ratios `alpha` in Q2 (`1.0 = 4`): `{0.5, 0.75, 1.0, 1.25, 2.0, 3.0, 4.0, 5.0}`.
const ALPHA_Q2: [i32; 8] = [2, 3, 4, 5, 8, 12, 16, 20];

/// Mutable `MAC-GBD` mapper and `M64282FP` sensor register state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CameraRegs {
    /// `ROMB` (`$2000–$3FFF`): 6-bit ROM bank (`0..64`, bank 0 maps bank 0).
    #[id(1)]
    pub rom_bank: u8,
    /// `RAMB` (`$4000–$5FFF` bits 3..0 when bit 4 == 0): 4-bit SRAM bank (`0..16`).
    #[id(2)]
    pub ram_bank: u8,
    /// `RAMG` (`$0000–$1FFF`): `(value & 0x0F) == 0x0A` enables CPU writes to SRAM.
    #[id(3)]
    pub ram_write_enable: bool,
    /// `$4000–$5FFF` bit 4: `true` maps CAM registers at `$A000–$BFFF`, `false` maps SRAM.
    #[id(4)]
    pub regs_mapped: bool,
    /// `MAC-GBD` / `M64282FP` registers `$00–$35` (`$00` capture/status, `$01–$05` sensor, `$06–$35` dither).
    #[id(5)]
    cam_regs: [u8; CAM_REG_COUNT],
    /// Remaining `PHI` M-cycles until the active capture commits to SRAM bank 0.
    #[id(6)]
    capture_m_cycles: u32,
    /// Half-`PHI` divider phase (`0` or `1`) for 4-T capture start alignment.
    #[id(7)]
    phi_half: u8,
    /// Whether the host has supplied at least one canonical `128 × 112` `L8` preview frame.
    #[id(8)]
    pub has_host_frame: bool,
    /// Monotonic capture sequence counter used by the deterministic fallback pattern.
    #[id(9)]
    capture_seq: u32,
}

impl CameraRegs {
    /// Deterministic power-on defaults (`ROMB = 1`, `RAMB = 0`, `RAMG = 0`, SRAM mapped, idle).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            rom_bank: 1,
            ram_bank: 0,
            ram_write_enable: false,
            regs_mapped: false,
            cam_regs: [0; CAM_REG_COUNT],
            capture_m_cycles: 0,
            phi_half: 0,
            has_host_frame: false,
            capture_seq: 0,
        }
    }

    /// Validate register domains and capture invariants for savestate restore.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.rom_bank < 64
            && self.ram_bank < 16
            && self.cam_regs[0] < 8
            && self.phi_half < 2
            && self.capture_m_cycles <= MAX_CAPTURE_M_CYCLES
            && ((self.cam_regs[0] & 1) != 0) == (self.capture_m_cycles > 0)
    }

    /// Reset mapper and sensor registers on console reset while preserving external host preview state.
    pub const fn reset(&mut self) {
        let has_host_frame = self.has_host_frame;
        *self = Self::cold();
        self.has_host_frame = has_host_frame;
    }

    /// Whether a sensor capture is currently in flight (`CAPTURE` bit 0 == `1`).
    #[must_use]
    pub const fn capturing(&self) -> bool {
        (self.cam_regs[0] & 1) != 0
    }

    /// Remaining `PHI` M-cycles in the current capture (`0` when idle).
    #[must_use]
    pub const fn capture_m_cycles(&self) -> u32 {
        self.capture_m_cycles
    }

    /// Inspect raw camera register `$00..=$35` (for diagnostics and tests).
    #[must_use]
    pub fn cam_reg(&self, index: usize) -> Option<u8> {
        self.cam_regs.as_slice().get(index).copied()
    }

    /// Decode and latch a mapper control write in `$0000–$5FFF`.
    pub const fn write_rom(&mut self, addr: u16, value: u8) {
        match addr {
            0x0000..=0x1fff => self.ram_write_enable = (value & 0x0f) == 0x0a,
            0x2000..=0x3fff => self.rom_bank = value & 0x3f,
            0x4000..=0x5fff => {
                if (value & 0x10) != 0 {
                    self.regs_mapped = true;
                } else {
                    self.regs_mapped = false;
                    self.ram_bank = value & 0x0f;
                }
            }
            _ => {}
        }
    }

    /// Read `$A000–$BFFF` when `MAC-GBD` actively drives the bus (register mode or busy SRAM).
    #[must_use]
    pub const fn read_mapped(&self, addr: u16) -> Option<u8> {
        if self.regs_mapped {
            Some(self.read_reg(addr))
        } else if self.capturing() {
            // While capturing, MAC-GBD owns the SRAM bus and drives $00 on CPU reads.
            Some(0x00)
        } else {
            None
        }
    }

    /// Read a camera register at `$A000–$BFFF` (mirrored every `$80` bytes).
    /// Only offset `$00` (`CAPTURE`) is readable (`val & $07`); all others return `$00`.
    #[must_use]
    pub const fn read_reg(&self, addr: u16) -> u8 {
        if addr.trailing_zeros() >= 7 {
            self.cam_regs[0] & 0x07
        } else {
            0x00
        }
    }

    /// Buffer the host's latest canonical `128 × 112` `L8` preview frame.
    /// Does not disturb an already latched in-flight capture.
    pub fn set_host_frame(
        &mut self,
        mem: &mut MemBlock,
        ram_bytes: usize,
        frame: &[u8; FRAME_PIXELS],
    ) {
        if mem.write(ram_bytes, frame) {
            self.has_host_frame = true;
        }
    }

    /// Write a camera register at `$A000–$BFFF` (mirrored every `$80` bytes).
    pub fn write_reg(&mut self, mem: &mut MemBlock, ram_bytes: usize, addr: u16, value: u8) {
        let offset = usize::from(addr & 0x7f);
        if offset >= CAM_REG_COUNT {
            return;
        }
        if offset == 0 {
            if self.capturing() {
                // Mid-capture cancellation is ignored per SameBoy contract (U-2058).
                self.cam_regs[0] = (value & 0x06) | 1;
                return;
            }
            self.cam_regs[0] = value & 0x07;
            if (value & 1) != 0 {
                self.start_capture(mem, ram_bytes);
            }
        } else {
            self.cam_regs[offset] = value;
        }
    }

    fn start_capture(&mut self, mem: &mut MemBlock, ram_bytes: usize) {
        let n_flag = (self.cam_regs[1] & 0x80) != 0;
        let exposure = u32::from(u16::from_be_bytes([self.cam_regs[2], self.cam_regs[3]]));
        self.capture_m_cycles =
            32_448 + if n_flag { 0 } else { 512 } + 16 * exposure + u32::from(self.phi_half);

        let latched_offset = ram_bytes + FRAME_PIXELS;
        if self.has_host_frame {
            let copy = mem
                .bytes()
                .get(ram_bytes..latched_offset)
                .map(<[u8]>::to_vec);
            if let Some(copy) = copy {
                let _ = mem.write(latched_offset, &copy);
            }
        } else {
            let synth = synthesize_fallback_frame(self.capture_seq);
            let _ = mem.write(latched_offset, &synth);
        }
        self.capture_seq = self.capture_seq.wrapping_add(1);
    }

    /// Advance the `PHI`-clocked capture countdown by `m_cycles` (paused during `HALT`/`STOP`).
    /// Returns `true` if a capture finished and committed tile data into SRAM bank 0.
    pub fn clock_phi(&mut self, mem: &mut MemBlock, ram_bytes: usize, m_cycles: u32) -> bool {
        if m_cycles == 0 {
            return false;
        }
        self.phi_half ^= u8::try_from(m_cycles & 1).unwrap_or(0);
        if !self.capturing() {
            return false;
        }
        self.capture_m_cycles = self.capture_m_cycles.saturating_sub(m_cycles);
        if self.capture_m_cycles == 0 {
            self.cam_regs[0] &= !1;
            return self.commit_capture(mem, ram_bytes);
        }
        false
    }

    fn commit_capture(&self, mem: &mut MemBlock, ram_bytes: usize) -> bool {
        let latched_start = ram_bytes + FRAME_PIXELS;
        let latched_end = latched_start + FRAME_PIXELS;
        let Some(latched) = mem.bytes().get(latched_start..latched_end) else {
            return false;
        };

        let exposed = self.apply_gain_and_exposure(latched);
        let tiles = self.filter_and_dither_tiles(&exposed);
        let writable = ram_bytes.saturating_sub(OUTPUT_OFFSET).min(OUTPUT_BYTES);
        writable > 0 && mem.write(OUTPUT_OFFSET, &tiles[..writable])
    }

    fn apply_gain_and_exposure(&self, latched: &[u8]) -> alloc::vec::Vec<u8> {
        let gain_q16 = u64::from(GAIN_Q16[usize::from(self.cam_regs[1] & 0x1f)]);
        let exposure = u64::from(u16::from_be_bytes([self.cam_regs[2], self.cam_regs[3]]));
        let mut out = vec![0u8; FRAME_PIXELS];
        for (dst, &pixel) in out.iter_mut().zip(latched) {
            let scaled = (u64::from(pixel) * gain_q16 * exposure + (1 << 27)) >> 28;
            *dst = u8::try_from(scaled.min(255)).unwrap_or(255);
        }
        out
    }

    fn filter_and_dither_tiles(&self, exposed: &[u8]) -> [u8; OUTPUT_BYTES] {
        let cfg = FilterConfig::from_regs(&self.cam_regs);
        let mut tiles = [0u8; OUTPUT_BYTES];
        for tile_y in 0..14usize {
            for tile_x in 0..16usize {
                let tile_base = (tile_y * 16 + tile_x) * 16;
                for row in 0..8usize {
                    let y = tile_y * 8 + row;
                    let mut lo = 0u8;
                    let mut hi = 0u8;
                    for col in 0..8usize {
                        let x = tile_x * 8 + col;
                        let processed = filter_pixel(exposed, x, y, cfg);
                        let dither_base = 6 + ((x & 3) + (y & 3) * 4) * 3;
                        let shade = dither_shade(
                            processed,
                            self.cam_regs[dither_base],
                            self.cam_regs[dither_base + 1],
                            self.cam_regs[dither_base + 2],
                        );
                        let shift = 7 - col;
                        lo |= (shade & 1) << shift;
                        hi |= ((shade >> 1) & 1) << shift;
                    }
                    tiles[tile_base + row * 2] = lo;
                    tiles[tile_base + row * 2 + 1] = hi;
                }
            }
        }
        tiles
    }
}

#[derive(Clone, Copy)]
enum EdgeMode {
    TwoD,
    OneD { vh: u8, pm: u8, n_flag: bool },
}

#[derive(Clone, Copy)]
struct FilterConfig {
    mode: EdgeMode,
    alpha_q2: i32,
    e3: bool,
    invert: bool,
}

impl FilterConfig {
    fn from_regs(cam_regs: &[u8; CAM_REG_COUNT]) -> Self {
        let mode = if (cam_regs[1] & 0xe0) == 0xe0 {
            EdgeMode::TwoD
        } else {
            EdgeMode::OneD {
                vh: (cam_regs[1] >> 5) & 0x03,
                pm: (cam_regs[0] >> 1) & 0x03,
                n_flag: (cam_regs[1] & 0x80) != 0,
            }
        };
        Self {
            mode,
            alpha_q2: ALPHA_Q2[usize::from((cam_regs[4] >> 4) & 0x07)],
            e3: (cam_regs[4] & 0x80) != 0,
            invert: (cam_regs[4] & 0x08) != 0,
        }
    }
}

fn filter_pixel(buf: &[u8], x: usize, y: usize, cfg: FilterConfig) -> u8 {
    let p = i32::from(buf[y * FRAME_WIDTH + x]);
    let p_w = i32::from(buf[y * FRAME_WIDTH + x.saturating_sub(1)]);
    let p_e = i32::from(buf[y * FRAME_WIDTH + (x + 1).min(FRAME_WIDTH - 1)]);
    let p_n = i32::from(buf[y.saturating_sub(1) * FRAME_WIDTH + x]);
    let p_s = i32::from(buf[(y + 1).min(FRAME_HEIGHT - 1) * FRAME_WIDTH + x]);

    let edge = match cfg.mode {
        EdgeMode::TwoD => 4 * p - p_w - p_e - p_n - p_s,
        EdgeMode::OneD { vh, pm, n_flag } => {
            let edge_h = if (vh & 1) != 0 { 2 * p - p_w - p_e } else { 0 };
            let edge_v = if (vh & 2) != 0 || (!n_flag && pm != 0) {
                match pm {
                    1 => p - p_n,
                    2 => p - p_s,
                    _ => 2 * p - p_n - p_s,
                }
            } else {
                0
            };
            edge_h + edge_v
        }
    };

    let delta = (cfg.alpha_q2 * edge) / 4;
    let combined = if cfg.e3 { 128 + delta } else { p + delta };
    let clamped = u8::try_from(combined.clamp(0, 255)).unwrap_or(0);
    if cfg.invert { 255 - clamped } else { clamped }
}

const fn dither_shade(value: u8, r0: u8, r1: u8, r2: u8) -> u8 {
    if value < r0 {
        3
    } else if value < r1 {
        2
    } else if value < r2 {
        1
    } else {
        0
    }
}

fn synthesize_fallback_frame(seq: u32) -> alloc::vec::Vec<u8> {
    let mut out = vec![0u8; FRAME_PIXELS];
    for y in 0..112u8 {
        for x in 0..128u8 {
            let mut h = u32::from(x).wrapping_mul(0x9e37_79b1)
                ^ u32::from(y).wrapping_mul(0x85eb_ca77)
                ^ seq.wrapping_mul(0xc2b2_ae3d);
            h ^= h >> 16;
            h = h.wrapping_mul(0x7feb_352d);
            h ^= h >> 15;
            let gradient = (u32::from(x) * 2 + u32::from(y) * 2) / 3;
            let pixel = (gradient + (h & 0x1f)).min(255);
            out[usize::from(y) * FRAME_WIDTH + usize::from(x)] = u8::try_from(pixel).unwrap_or(255);
        }
    }
    out
}
