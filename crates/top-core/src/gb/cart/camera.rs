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
//!    - Normal-speed T-cycles (SameBoy contract `Core/camera.c:155`,
//!      `Core/timing.c:507-526`):
//!      `T = 129792 + (N ? 0 : 2048) + 64 * exposure + (phi_align & 4)`
//!      (equivalent to `4 * (32448 + (N ? 0 : 512) + 16 * exposure)` plus 4-T
//!      half-`PHI` phase alignment; Pan Docs lists `32446` M-cycles, a 2 M-cycle
//!      difference). TopEmu adopts SameBoy's exact `PHI`-clocked countdown so
//!      timing tests and game wait loops match SameBoy (`single-source (SameBoy)`).
//!    - **Mid-capture cancellation:** Pan Docs reports that clearing bit 0 of
//!      `$A000` pauses capture on real hardware and writing `1` resumes with the
//!      original parameters; SameBoy ignores cancellation and keeps bit 0 set
//!      (`Core/camera.c:158-163`). TopEmu follows SameBoy (ignore cancel while
//!      capturing) and tracks pause/resume behavior in U-2058.
//!
//! 3. **M64282FP sensor processing pipeline.**
//!    Given the latched 128×112 8-bit linear greyscale input frame `I[x, y]`:
//!    - **Gain and exposure (`$A001[4:0]`, `$A002–$A003`):**
//!      SameBoy scales `I[x, y]` by the 32-entry analog gain LUT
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
//!        unmodeled in SameBoy and mGBA (U-2058).
//!    - **4×4×3 threshold dithering (`$A006–$A035`):**
//!      For pixel `(x, y)`, `base = 6 + ((x & 3) + (y & 3) * 4) * 3`; comparing
//!      the processed value against `reg[base+0]`, `reg[base+1]`, `reg[base+2]`
//!      yields 2-bit Game Boy shade `3` (`< r0`), `2` (`< r1`), `1` (`< r2`),
//!      or `0` (`>= r2`), packed into 2bpp Game Boy tiles (16 tiles/row × 14
//!      tile rows = 224 tiles = 3,584 bytes) at SRAM bank 0 `$A100–$AEFF`
//!      (consensus \[1]\[2]\[3]).
//!    - *Divergence (commit vs lazy read):* SameBoy (`Core/memory.c:442-444`,
//!      `Core/camera.c:64-109`) re-evaluates the camera image lazily on reads of
//!      SRAM bank 0 `$A100–$AEFF`, whereas real hardware and mGBA commit the
//!      2bpp tile bytes into SRAM bank 0 upon capture completion (`battery_dirty = true`)
//!      \[2]\[3]. TopEmu commits the 3,584-byte tile buffer into SRAM bank 0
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
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/Gameboy_Camera.md:1-566` (compiled from Antonio Niño Díaz `gbcam-rev-engineer`).
//! 3. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc/pocket-cam.c:1-142`, `include/mgba/internal/gb/mbc.h:27-30`.
//! 4. MAME 0.289 software list (`gameboy.xml`, CC0-1.0), `gboycam`, `pockcam`, `gboycamg`, `debagame`.
