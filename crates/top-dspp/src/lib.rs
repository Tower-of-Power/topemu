// SPDX-License-Identifier: MPL-2.0
//! 3DO DSPP (Don's Super Performing Processor) — 16/20-bit fractional audio
//! DSP core embedded in CLIO (`Blue`, `Red`, `Green` / `MN7A02IUDB`, `Preen`,
//! and `Anvil`).
//!
//! # Used in
//!
//! All 3DO Interactive Multiplayer retail and development consoles (Panasonic
//! FZ-1, FZ-10, `GoldStar` GDO-101M, Sanyo IMP-21J Try, Creative 3DO Blaster).
//! Note: the later 3DO M2 `Bulldog` ASIC uses an expanded, free-running DSPP
//! variant with a 4-deep PC stack, 32 DMA channels, hardware oscillators, and
//! relocated I/O space; this specification covers the **Opera / CLIO DSPP**
//! only and notes where MAME's shared DSPP core carries Bulldog traits
//! (official \[1]\[2]\[3]\[4], comparison \[5]\[6]).
//!
//! Provenance and clean-room policy: this specification was authored from
//! the 3DO DSPP architecture patent (`WO 94/16383`) \[1], period 3DO Opera
//! hardware specifications \[2]\[3], and the Panasonic FZ-1 Technical Guide
//! \[4], cross-checked against pinned Opera libretro \[5] and MAME \[6]
//! sources. Per M-3DO decision D1 (`docs/process/CLEAN-ROOM.md`), where Opera
//! libretro simplifies DSPP timing, ALU width, or FIFOs, period vendor
//! documentation takes precedence. Every encoding table and behavioural
//! contract is written in `TopEmu`'s own words without copying code, comments,
//! or emulator-private identifiers. Per `docs/process/CLEAN-ROOM.md`, the
//! research author of this specification may also implement `top-clio` or
//! `top-dspp`.
//!
//! # Overview
//!
//! DSPP is a 16-bit-word, 20-bit-datapath, fixed-point fractional (Q19 in
//! `[-1.0, +1.0)`) digital signal processor clocked by the system `X25M` clock
//! (**25.000 MHz**, 40 ns/tick = `50.000 MHz / 2`). It executes a cyclic
//! sample-frame audio synthesis, mixing, interpolation, 3D spatialization, and
//! reverb/effects program stored in on-chip 16-bit instruction RAM (`N-mem`),
//! exchanging PCM streams with DRAM through 13 input and 4 output DMA-backed
//! 8-sample FIFOs, and emitting stereo 16-bit signed PCM to CLIO's serial I2S
//! DAC serializer at **44,100 Hz** (official \[1] pp. 10–25, \[2] §3.13
//! pp. 73–76, \[4] §3-1-8 p. 3-5).
//!
//! Key architectural properties:
//!
//! - **Datapath**: `16 x 16 -> 20` signed fractional multiplier (`bits 30:11`
//!   of the 32-bit product), 20-bit ALU (`16` arithmetic/logical functions),
//!   20-bit barrel shifter with overflow saturation/clipping, 20-bit
//!   accumulator `ACC[19:0]` (top 16 bits `ACC[19:4]` carry the 16-bit sample
//!   value; low 4 bits `ACC[3:0]` are guard/precision bits), and 5 status
//!   flags (`N`, `V`, `C`, `Z`, `X`) (official \[1] pp. 10–15, 28).
//! - **Memories**:
//!   - `N-mem` (instruction RAM): **512 x 16-bit** (10-bit PC space `0x000..0x3FF`;
//!     host write-only via CLIO `0x1800..0x2FFF`).
//!   - `EI` (external input): **128 x 16-bit** (`0x000..0x07F`, mirrored at
//!     `0x080..0x0FF`, DSPP read-only; overlaid with FIFO peek/pop/status and
//!     control reads).
//!   - `I` (internal scratch RAM): **256 x 16-bit** (`0x100..0x1FF`, mirrored
//!     at `0x200..0x2FF`, DSPP read/write).
//!   - `EO` (external output): `0x300..0x3FF` (DSPP write-only; quick-out
//!     latches `0x300..0x30F`, control/interrupt/semaphore/reload registers,
//!     4 output FIFOs `0x3F0..0x3F3`, and stereo DAC registers `0x3FE..0x3FF`).
//! - **Subroutine linkage**: single 10-bit `SUBR` register (**1 level** of
//!   subroutine nesting, not a multi-entry stack), supplemented by the `BFM`
//!   branch-slot mechanism for 1-instruction remote calls (official \[1] pp.
//!   29–35).
//! - **Two frame-restart modes** (selected by `AUDLOCK` at `0x3EB`):
//!   - **`AUDLOCK = 1` (DAC-locked, normal audio mode)**: frame restarts on
//!     the falling (`right -> left`) edge of `AUDWS` derived from the external
//!     **16.9344 MHz** crystal (`16,934,400 / 384 = 44,100.000 Hz`, averaging
//!     `25,000,000 / 44,100 = 250,000 / 441 ~= 566.8934` `X25M` ticks/frame).
//!   - **`AUDLOCK = 0` (internal counter / free-running mode)**: frame
//!     restarts on underflow of the `X25M`-clocked down-counter `DSPPCNT`
//!     (`0x0EF`), reloaded from `DSPPRLD` (`0x3EF`, default **565** yielding
//!     `565 + 3 = 568` `X25M` ticks ~= `44,014.0845 Hz`). Setting `DSPPRLD = 0`
//!     disables cyclic restart (linear execution) (official \[1] pp. 19–21,
//!     \[2] §3.13.1 pp. 73–74).
//!
//! # Register / port map
//!
//! ## DSPP internal 10-bit data space (`0x000..=0x3FF`)
//!
//! ```text
//! Addr         Space  DSPP  Host (CLIO)          Function
//! 0x000..06F   EI     R     W 0x3000/3400        CPU coefficient RAM (112 words)
//! 0x070..07C   EI     R     W (head override)    Non-destructive peek of EI FIFO 0..12
//! 0x07D..07E   EI     R     -                    AudIn FIFO 13..14 peek (unimpl)
//! 0x080..0CF   EI     R     -                    Mirror of 0x000..04F
//! 0x0D0..0DC   EI     R     R 0x0380..03B0       EI FIFO 0..12 status words
//! 0x0DD..0DE   EI     R     R 0x03B4..03B8       AudIn FIFO 13..14 status (unimpl)
//! 0x0E0..0E3   EI     R     R 0x03C0..03CC       EO FIFO 0..3 status words
//! 0x0EA        EI     R     R 0x17F0             White-noise PRNG (16-bit)
//! 0x0EB        EI     R     R 0x39D6/3FAC        AudioOut status (AUDLOCK, LFTFULL,
//!                                                RGTFULL; exact bit layout: U-1054)
//! 0x0EC        EI     R     R 0x17D0[19:16]      Semaphore status (b3=ARM_WR,
//!                                                b2=DSP_WR, b1=ARM_ACK, b0=DSP_ACK)
//! 0x0ED        EI     R     R/W 0x17D0[15:0]     Semaphore data word
//! 0x0EE        EI     R     R 0x17F4             Program Counter (PC[9:0])
//! 0x0EF        EI     R     -                    DSPP clock down-counter (DSPPCNT)
//! 0x0F0..0FC   EI     R     (MADAM CRC 0..12)    EI FIFO 0..12 pop (consumes sample)
//! 0x0FD..0FE   EI     R     -                    AudIn FIFO 13..14 pop (unimpl)
//! 0x100..1FF   I      R/W   -                    Internal scratch RAM (256 words)
//! 0x200..2FF   I      R/W   -                    Mirror of 0x100..1FF
//! 0x300..30F   EO     W     R 0x3800/3C00        Quick-out latches (16 words)
//! 0x3EB        EO     W     R 0x39D6/3FAC        AUDLOCK write (bit 15 sets/clears)
//! 0x3EC        EO     W     -                    DSP semaphore ACK (sets b0)
//! 0x3ED        EO     W     R 0x17D0[15:0]       DSP semaphore write (sets b2, clr rest)
//! 0x3EE        EO     W     R 0x39DC[31:16]/3FB8 CPU interrupt word (raises DSPPINT)
//! 0x3EF        EO     W     R 0x39DC[15:0]/3FBC  Clock counter reload (DSPPRLD; direct
//!                                                writes only; takes effect next reload)
//! 0x3F0..3F3   EO     W     (MADAM CRC 16..19)   EO FIFO 0..3 push (DSPP->RAM DMA)
//! 0x3FD        EO     W     -                    Flush EO FIFOs (bits 3:0 -> ch 3:0)
//! 0x3FE        EO     W     (I2S DAC)            Stereo DAC Left channel (signed 16-bit)
//! 0x3FF        EO     W     (I2S DAC)            Stereo DAC Right channel (signed 16-bit)
//! ```
//!
//! Host-side memory windows (`0x0340_17D0..=0x0340_3FFF`), FIFO init/DMA
//! enables (`0x0340_0300..=0x0340_03FF`), and MADAM DMA address/length stacks
//! (`0x0330_0400..=0x0330_053C`) are mapped in `crates/top-clio/src/lib.rs`
//! and S-MADAM (`#439`). Note the `Sema4Status` bit order in `0x0EC` /
//! `0x17D0[19:16]`: `b3 = ARM wrote`, `b2 = DSP wrote`, `b1 = ARM ACK`,
//! `b0 = DSP ACK` (official \[3] p. 33, consensus \[5]\[6]; community wiki
//! \[7] accidentally reverses bits 3..0).
//!
//! # Behaviour and quirks
//!
//! ## 1. Binary instruction and operand encoding (assembler contract)
//!
//! Every word in `N-mem` is 16 bits wide. Word 0 after reset is always an
//! instruction word; each instruction specifies how many operand words follow
//! it, after which the next word is again an instruction word. Bit 15
//! partitions instruction words into **Arithmetic (`bit 15 = 0`)** and
//! **Control (`bit 15 = 1`)** (official \[1] pp. 27–45 & Fig. 7 p. 95).
//!
//! ### Word formats (formats A through F)
//!
//! ```text
//! Format A — Control instruction (bit 15 = 1):
//!   [15]    = 1
//!   [14:13] = MODE        (00=special, 01=cond-true, 10=cond-false, 11=complex)
//!   [12]    = FLG_SEL     (or SPECIAL_OP[2] when MODE=00)
//!   [11:10] = FLAG_MASK   (or SPECIAL_OP[1:0] when MODE=00)
//!   [9:0]   = BCH_ADDRESS (10-bit N-mem target, EO/I/EI addr, or sub-op)
//!
//! Format B — Arithmetic instruction (bit 15 = 0):
//!   [15]    = 0
//!   [14:13] = NUM_OPS     (00=0 or 4 [see below], 01=1, 10=2, 11=3)
//!   [12]    = M2_SEL      (0=ACC[19:4] or C<<15; 1=MULT2 operand)
//!   [11:10] = ALU_MUX_A   (00=ACC, 01=ALU1, 10=ALU2, 11=MULT_OUT)
//!   [9:8]   = ALU_MUX_B   (00=ACC, 01=ALU1, 10=ALU2, 11=MULT_OUT)
//!   [7:4]   = ASEL        (ALU op; bit 7=0 arithmetic, bit 7=1 logical)
//!   [3:0]   = BSEL        (barrel shift; 1000 loads extra shift operand)
//!
//! Format C — Immediate operand (bits 15:14 = 11):
//!   [15:14] = 11
//!   [13]    = JUSTIFY     (0=right-justified sign-extended from bit 12;
//!                          1=left-justified, bits 12:0 << 3, low 3 bits 0)
//!   [12:0]  = IMM13       (13-bit immediate value)
//!
//! Format D — Non-registered address operand (bits 15:13 = 100):
//!   [15:13] = 100
//!   [12]    = reserved (0)
//!   [11]    = WB1         (1=write result back to resolved operand address)
//!   [10]    = D_I         (0=direct [OP_ADDR], 1=indirect @[OP_ADDR])
//!   [9:0]   = OP_ADDR     (10-bit data-space address)
//!
//! Format E — Registered 1- or 2-operand word (bits 15:13 = 101):
//!   [15:13] = 101
//!   [12]    = WB2         (1=write back to R2 when NUM_RGS=1)
//!   [11]    = WB1         (1=write back to R1)
//!   [10]    = NUM_RGS     (0=1 reg [R1 only]; 1=2 regs [R2 first, then R1])
//!   [9]     = R2_D_I      (0=direct, 1=indirect for R2)
//!   [8:5]   = R2          (4-bit register index 0..15)
//!   [4]     = R1_D_I      (0=direct, 1=indirect for R1)
//!   [3:0]   = R1          (4-bit register index 0..15)
//!
//! Format F — Registered 3-operand word (bit 15 = 0; no write-back bits):
//!   [15]    = 0
//!   [14]    = R3_D_I      (0=direct, 1=indirect for R3; fetched 1st)
//!   [13:10] = R3          (4-bit register index 0..15)
//!   [9]     = R2_D_I      (0=direct, 1=indirect for R2; fetched 2nd)
//!   [8:5]   = R2          (4-bit register index 0..15)
//!   [4]     = R1_D_I      (0=direct, 1=indirect for R1; fetched 3rd)
//!   [3:0]   = R1          (4-bit register index 0..15)
//! ```
//!
//! ### Control instructions (`bit 15 = 1`)
//!
//! 1. **Special control instructions (`MODE = 00`, bits `15:13 = 100`).**
//!    Decoded by `SPECIAL_OP = bits 12:10`; when `SPECIAL_OP = 000`, decoded
//!    further by `SUPER_SPECIAL = bits 9:7` (official \[1] pp. 29–36, App. I
//!    p. 51):
//!
//! ```text
//! Bits 15..0                Mnemonic  Operands / Effect
//! 100 000 000 xxxxxxx       NOP       No operation (1 tick)
//! 100 000 001 xxxxxxx       BAC       PC = ACC[13:4] (waits for compute)
//! 100 000 010 x rrrrrr      RBASE     RBASE[5:0] = bits 5:0 (1 tick)
//! 100 000 011 xxxx mmm      RMAP      RMAP[2:0] = bits 2:0 (1 tick)
//! 100 000 100 xxxxxxx       RTS       PC = SUBR (1 tick; single nesting level)
//! 100 000 101 xx mmmmm      OP_MASK   OP_MASK[4:0] = bits 4:0 (1 tick)
//! 100 000 110 xxxxxxx       (unused)  No operation
//! 100 000 111 xxxxxxx       SLEEP     Halt fetches until cyclic/external reset
//! 100 001 aaaaaaaaaa        JUMP      PC = a[9:0] (1 tick)
//! 100 010 aaaaaaaaaa        JSR       SUBR = next PC; PC = a[9:0] (1 tick)
//! 100 011 aaaaaaaaaa        BFM       If JUST_BRANCHED, PC = a[9:0]; else NOP
//! 100 100 xxxxx d rrrr      MOVEREG   Move 1 following operand (C/D/1-reg E) to
//!                                     reg r[3:0] (d=0 direct, d=1 indirect)
//! 100 101 xxxxxxxxxx        (unused)  Not used on Opera (Bulldog uses RBASE4)
//! 100 110 aaaaaaaaaa        MOVED     Move 1 following operand to direct [a]
//! 100 111 aaaaaaaaaa        MOVEI     Move 1 following operand to indirect @[a]
//! ```
//!
//!    `MOVEREG`, `MOVED`, and `MOVEI` execute in the operand-load/write path
//!    without disturbing an arithmetic calculation currently in the compute
//!    engine (they stall only if both write latches are occupied or indirection
//!    is active) (official \[1] pp. 33–35).
//! 2. **Conditional branch instructions (`MODE = 01, 10, 11`).** All 24
//!    conditional branches test the 5 ALU flags (`N` negative, `V` overflow,
//!    `C` carry, `Z` zero, `X` exact) after waiting for any in-flight compute
//!    to finish, and jump to `bits 9:0` when true (official \[1] pp. 28–29,
//!    App. I pp. 50–51, consensus \[5]):
//!
//! ```text
//! Bits 15..10   Condition                        Boolean predicate
//! 101 0 00      Branch if all 20 bits zero       Z & X
//! 101 0 01      Branch if overflow               V
//! 101 0 10      Branch if negative               N
//! 101 0 11      Branch if negative & overflow    N & V
//! 101 1 00      Branch if not all 20 bits zero   !(Z & X)
//! 101 1 01      Branch if zero (BEQ)             Z
//! 101 1 10      Branch if carry (BCS)            C
//! 101 1 11      Branch if carry & zero           C & Z
//! 110 0 00      (never / super-duper unused)     false  [see note below]
//! 110 0 01      Branch if not overflow (BVC)     !V
//! 110 0 10      Branch if positive (BPL)         !N
//! 110 0 11      Branch if !N & !V                !N & !V
//! 110 1 00      (never / super-duper unused)     false  [see note below]
//! 110 1 01      Branch if not zero (BNE)         !Z
//! 110 1 10      Branch if carry clear (BCC)      !C
//! 110 1 11      Branch if !C & !Z                !C & !Z
//! 111 0 00      Branch if signed < (BLT)         N ^ V
//! 111 0 01      Branch if signed <= (BLE)        (N ^ V) | Z
//! 111 0 10      Branch if signed >= (BGE)        !(N ^ V)
//! 111 0 11      Branch if signed > (BGT)         !(N ^ V) & !Z
//! 111 1 00      Branch if unsigned > (BHI)       C & !Z
//! 111 1 01      Branch if unsigned <= (BLS)      !C | Z
//! 111 1 10      Branch if exact (BXS)            X
//! 111 1 11      Branch if not exact (BXC)        !X
//! ```
//!
//!    *Note on `110 0 00` / `110 1 00` and `111 0 10`:* In patent Appendix I
//!    (p. 51 lines 4–25) and Opera (`opera_dsp.c:966-995`), `FLAG_MASK = 00`
//!    in `MODE = 10` (`110_0_00`, `110_1_00`) sets `Really_Dcare = 1` so
//!    `Md12_Success = 0`, and only `MODE = 01` implements `Super_Duper0/1`
//!    (`Z & X` and `!(Z & X)`). For `111 0 10` (`BGE`), Appendix I evaluates
//!    `!((N ^ V) | 0) = !(N ^ V)` (matching MAME `dspp.cpp:1173`), whereas the
//!    3dodev wiki table \[7] prints `!(N ^ V) | Z` (a transcription typo).
//!    MAME's `exec_branch()` (`dspp.cpp:1126-1152`) also omits the `MODE = 01`,
//!    `FLAG_MASK = 00` `Z & X` / `!(Z & X)` special cases. `TopEmu` adopts the
//!    exact patent Appendix I equations (official \[1] pp. 50–51, corroborated
//!    by Opera \[5]).
//!
//! ### Arithmetic instructions (`bit 15 = 0`)
//!
//! 3. **ALU operations (`ASEL`, bits `7:4`) and status flags.** All ALU math
//!    operates on 20-bit values `A[19:0]` and `B[19:0]`. 16-bit operands from
//!    `ALU1`/`ALU2` are left-justified into bits `19:4` with bits `3:0 = 0`;
//!    `ACC` supplies all 20 bits `ACC[19:0]`. When `ASEL` is `0011` (`ADDC`)
//!    or `0101` (`SUBB`), signal `ACSBU = 1` replaces the ALU `B` input with
//!    `C << 4` (`0x00010` if `C = 1`, `0` otherwise) and replaces the
//!    accumulator input to the multiplier (`M2_SEL = 0`) with `C << 15`
//!    (`0x8000` if `C = 1`, `0` otherwise) (official \[1] pp. 11–13, App. III
//!    p. 70):
//!
//! ```text
//! ASEL  Type        Result Y (20-bit)    Notes
//! 0000  Arithmetic  A                    Arithmetic shift type for BS
//! 0001  Arithmetic  -B                   0 - B
//! 0010  Arithmetic  A + B
//! 0011  Arithmetic  A + (C << 4)         ACSBU=1 (16-bit multi-precision add)
//! 0100  Arithmetic  A - B
//! 0101  Arithmetic  A - (C << 4)         ACSBU=1 (16-bit multi-precision sub)
//! 0110  Arithmetic  A + 1                +1 at bit 0 (LSB of 20-bit word)
//! 0111  Arithmetic  A - 1                -1 at bit 0 (LSB of 20-bit word)
//! 1000  Logical     A                    Logical shift type for BS
//! 1001  Logical     ~A                   20-bit bitwise NOT
//! 1010  Logical     A & B
//! 1011  Logical     ~(A & B)
//! 1100  Logical     A | B
//! 1101  Logical     ~(A | B)
//! 1110  Logical     A ^ B
//! 1111  Logical     ~(A ^ B)
//! ```
//!
//!    Status flags are latched from the **pre-barrel-shifter** 20-bit ALU
//!    output `Y[19:0]`:
//!    - `N`: `Y[19]` (sign bit).
//!    - `V`: signed 20-bit overflow (`add`: inputs same sign, output opposite;
//!      `sub`: inputs opposite sign, output same sign as subtrahend; `0` on
//!      logical ops).
//!    - `C`: carry-out of bit 19 (`0` on logical ops; note `U-1053` on
//!      Opera vs MAME carry/overflow differences for `NEG`, `ADDC`, `SUBB`,
//!      `A+1`, `A-1`).
//!    - `Z`: `Y[19:4] == 0` (high 16 bits zero).
//!    - `X`: `Y[3:0] == 0` (low 4 guard bits zero; all 20 bits zero iff
//!      `Z && X`) (official \[1] p. 28).
//! 4. **Multiplier (`16 x 16 -> 20`).** Invoked whenever `ALU_MUX_A == 11` or
//!    `ALU_MUX_B == 11`. Input 1 is always signed 16-bit `MULT1`; input 2 is
//!    signed 16-bit `MULT2` when `M2_SEL = 1`, or `ACC[19:4]` (or `C << 15`
//!    when `ACSBU = 1`) when `M2_SEL = 0`. The 32-bit signed product has a
//!    replicated sign bit in bits `31:30`; bit 31 is dropped and bits `30:11`
//!    form the 20-bit fractional output (`(m1 * m2) >> 11` masked to 20 bits)
//!    (official \[1] pp. 11–12, consensus \[5]\[6]; `-1.0 * -1.0` edge case
//!    tracked in `U-1053`).
//! 5. **Barrel shifter (`BSEL`, bits `3:0`) and saturation.** Operates on the
//!    20-bit ALU output `Y[19:0]` before latching `ACC[19:0]`. Shift type is
//!    arithmetic when `ASEL[3] = 0` and logical when `ASEL[3] = 1`, except
//!    when `BSEL = 1000`, which consumes a dynamic shift operand where
//!    `OP[4]` explicitly selects shift type (`0 = arithmetic`, `1 = logical`)
//!    and `OP[3:0]` supplies the new `BSEL` (official \[1] pp. 10, 13–14):
//!
//! ```text
//! BSEL  Operation
//! 0000  No shift
//! 0001  Left shift 1
//! 0010  Left shift 2
//! 0011  Left shift 3
//! 0100  Left shift 4
//! 0101  Left shift 5
//! 0110  Left shift 8
//! 0111  Clip on overflow: if V=1, output 0x7FFFF if N=1 else 0x80000; else Y
//! 1000  Load operand (OP[4]=type, OP[3:0]=new BSEL; if new BSEL==1000,
//!       1-bit left rotate of Y[19:4] with Y[19] into Carry; see U-1053)
//! 1001  Right shift 16 (arith sign-ext / logical zero-fill)
//! 1010  Right shift 8
//! 1011  Right shift 5
//! 1100  Right shift 4
//! 1101  Right shift 3
//! 1110  Right shift 2
//! 1111  Right shift 1
//! ```
//!
//! 6. **Operand count, request priority, `OP_MASK`, and write-back.**
//!    An arithmetic instruction infers up to five operand requests in fixed
//!    consumption order: **(1) `MULT1`**, **(2) `MULT2`**, **(3) `ALU1`**,
//!    **(4) `ALU2`**, **(5) `BS`** (only if `BSEL = 1000`). Any request whose
//!    corresponding bit in the 5-bit `OP_MASK` register is set is suppressed,
//!    reusing the previous value in that double latch. The first request
//!    corresponds to bit 4 and the last to bit 0 (single-source Opera
//!    \[5], U-1053). For example, mask 0x10 keeps the first multiplier
//!    input, so the next operand supplies the second input and a following
//!    destination is still a write. The total operand count
//!    passed after the instruction word is determined by `NUM_OPS` (`bits
//!    14:13`): `01 -> 1`, `10 -> 2`, `11 -> 3`; **`00` means `0`** if no
//!    unmasked `ALU1`/`ALU2` operand is requested, or **`4`** if an unmasked
//!    ALU operand is requested (plus an extra operand if `BSEL = 1000` is
//!    unmasked, which is tracked separately from `NUM_OPS`) (official \[1]
//!    pp. 37–38, App. I pp. 49–50). Multi-register words (formats E/F) unpack
//!    multiple operands from a single N-mem word (`R3 -> R2 -> R1` in format F,
//!    `R2 -> R1` in 2-reg format E). If more operands remain after all active
//!    input requests are filled, the final operand supplies a **destination
//!    write address** (written with `ACC[19:4]` upon completion). Alternatively,
//!    `WB1`/`WB2` on a Format D or E input operand captures that operand's
//!    resolved address for automatic write-back without spending an extra
//!    operand slot (at most one write-back bit may be set per instruction)
//!    (official \[1] pp. 38–45, App. II pp. 57–63; `OP_MASK` bit ordering
//!    tracked in `U-1053`; because `NUM_OPS = 00` resolves dynamically as
//!    `0` vs `4` from runtime `OP_MASK`, synthetic fixtures must initialize
//!    `OP_MASK` explicitly before relying on `NUM_OPS = 00`).
//! 7. **Register addressing (`RBASE` and `RMAP` twiddle logic).** A 4-bit
//!    register index `r[3:0]` translates to a 10-bit data-space address
//!    `addr[9:0]` using 6-bit `RBASE[5:0]` and 3-bit `RMAP[2:0]` (both `0`
//!    after reset). Let `x = r[2]` and `y = r[3]`:
//!
//! ```text
//! addr[9]   = y
//! addr[8]   = twiddle(RMAP, x, y)
//! addr[7:3] = RBASE[5:1]
//! addr[2]   = x ^ RBASE[0]
//! addr[1:0] = r[1:0]
//!
//! RMAP  twiddle(x,y)  Regs in EI / I / EO  Default (RBASE=0) mapping
//! 0..3  x             4 EI, 8 I, 4 EO      R0..3=000..003, R4..7=104..107,
//!                                          R8..11=200..203, R12..15=304..307
//! 4     y             8 EI, 0 I, 8 EO      R0..7=000..007, R8..15=300..307
//! 5     !y            0 EI, 16 I, 0 EO     R0..7=100..107, R8..15=200..207
//! 6     x & y         8 EI, 4 I, 4 EO      R0..7=000..007, R8..11=200..203,
//!                                          R12..15=304..307
//! 7     x | y         4 EI, 4 I, 8 EO      R0..3=000..003, R4..7=104..107,
//!                                          R8..15=300..307
//! ```
//!
//!    Because `I` memory mirrors `0x100..0x1FF` at `0x200..0x2FF`, `R4..R11`
//!    under `RMAP = 0, RBASE = 0` address `I` words `0x104..0x107` and
//!    `0x100..0x103` (the first 8 words of `I`). Setting `RBASE[0] = 1` swaps
//!    the upper and lower 4-word halves within each 8-word block (official \[1]
//!    pp. 45–48, App. II p. 58, consensus \[5]\[6]).
//!
//! ## 2. Pipeline, cycle budget, branch slot (`BFM`) and overrun
//!
//! 8. **Three-FSM overlapped pipeline and `COMPUTE_WAIT`.** DSPP comprises
//!    three concurrent state machines clocked at `X25M` (25 MHz, 40 ns/tick):
//!    `N_FETCHER`, `OPERAND_LOADER`, and `CRUNCHER`, decoupled by double
//!    buffers (`BUF1` -> `BUF2`) and two write-address latches (`WRITE0`,
//!    `WRITE1`). Operand loading for instruction `k + 1` overlaps the
//!    combinational execution of instruction `k` (official \[1] pp. 24–26,
//!    App. I–III pp. 49–71):
//!    - **Fetch / operand ticks**: 1 tick per N-mem word fetched; multi-reg
//!      operand words stall `N_FETCHER` for 1 tick per extra register (`2`
//!      ticks for 2-reg, `3` ticks for 3-reg); each indirect operand (`D_I=1`)
//!      adds 1 `INDIRECTION` tick.
//!    - **Compute propagation (`COMPUTE_WAIT`)**:
//!      - `1` tick (40 ns): pure transfer (`ASEL[2:0] == 000`) with no multiply.
//!      - `2` ticks (80 ns): multiply + pure transfer, OR non-transfer ALU with
//!        no multiply.
//!      - `3` ticks (120 ns): multiply + non-transfer ALU.
//!    - **Write-back**: `ACC[19:4]` writes to `IRAM`/`EO` on the tick
//!      following `COMPUTE_DONE`, overlapping the start of the next compute
//!      unless a `MOVE`/`MOVEREG` write occupies the write port (in which case
//!      the arithmetic write yields by 1 tick).
//!    - **Branch/control stalls**: conditional branches and `BAC` stall until
//!      any active `CRUNCHER` computation finishes so status flags and `ACC`
//!      are valid; `JUMP`, `JSR`, `RTS`, `RBASE`, `RMAP`, `OP_MASK`, `NOP`,
//!      and `SLEEP` do not wait for `CRUNCHER` (official \[1] pp. 29–36,
//!      App. I pp. 52–54; `U-1052`).
//! 9. **1-tick branch delay slot (`JUST_BRANCHED`) and `BFM`.** Because
//!    `N_FETCHER` pre-fetches the word at `PC + 1` into `NR` while decoding a
//!    taken branch (`JUMP`, `JSR`, `RTS`, `BAC`, taken conditional branch, or
//!    taken `BFM`), it raises `JUST_BRANCHED` for the immediately following
//!    word:
//!    - `RBASE`, `RMAP`, `OP_MASK`, `RTS`, `NOP`, and **`BFM`** still execute
//!      when `JUST_BRANCHED` is set (`BFM` redirects `PC` to its own target
//!      after the single-tick instruction at the first branch target executes,
//!      enabling 1-instruction remote calls without touching `SUBR`).
//!    - All other instructions (arithmetic, `MOVE`/`MOVEREG`, `SLEEP`, `JUMP`,
//!      `JSR`, `BAC`, conditional branches) are suppressed as NOPs when
//!      `JUST_BRANCHED` is set (official \[1] pp. 30–33, App. I pp. 52–54).
//!    - *Divergence:* Neither Opera libretro (`opera_dsp.c:1049-1054`, which
//!      treats `BFM` as an unconditional `JUMP`) nor MAME (`dspp.cpp:1079`,
//!      which treats `BFM` as a `NOP`) models `JUST_BRANCHED`. `TopEmu` adopts
//!      the patent Appendix I state machine.
//! 10. **Sample-frame cycle budget, `SLEEP`, and watchdog/overrun.**
//!     - Under `AUDLOCK = 1`, each 44.1 kHz frame lasts `25,000,000 / 44,100`
//!       `X25M` ticks (`566` or `567` ticks, mean `566.8934`). Under
//!       `AUDLOCK = 0`, each frame lasts `DSPPRLD + 3` `X25M` ticks (default
//!       `565 + 3 = 568` ticks = 22.72 µs; `DSPPRLD = 0` disables cyclic
//!       restart).
//!     - Well-formed audio programs terminate with `SLEEP`, which stops
//!       instruction fetches while letting any in-flight computation and
//!       write-back complete. Reading `DSPPCNT` (`0x0EF`) before `SLEEP`
//!       meters remaining tick headroom (Portfolio writes `0x4000` to `0x3EF`
//!       when measuring under `AUDLOCK = 1` so `DSPPCNT` never underflows
//!       mid-frame) (official \[1] pp. 19–21, 35–36).
//!     - **Overrun / watchdog behaviour**: if a program has not reached
//!       `SLEEP` when the frame-restart event (`AUDWS` right->left edge under
//!       `AUDLOCK = 1`, or `DSPPCNT` underflow under `AUDLOCK = 0`) arrives,
//!       hardware **hard-restarts** the DSPP: all sequential pipeline state
//!       (PC, `RBASE`, `RMAP`, `OP_MASK`, `JUST_BRANCHED`, compute/write
//!       latches) is zeroed and execution restarts at `PC = 0` (`N-mem`,
//!       `I-mem`, and `EI` contents survive, except a write straddling the
//!       reset edge is undefined) (official \[1] pp. 20–21; `U-1054`).
//!
//! ## 3. Audio DMA, FIFOs, and EIRAM refill timing
//!
//! 11. **13 input FIFOs and 4 output FIFOs.** Each of the 13 RAM-to-DSPP
//!     input channels (`CRC 0..=12`, MADAM `0x0330_0400..=0x0330_04CC`) and
//!     4 DSPP-to-RAM output channels (`CRC 16..=19`, MADAM
//!     `0x0330_0500..=0x0330_053C`) has an **8-sample (16-byte) hardware
//!     FIFO** in CLIO (official \[1] pp. 22–23, \[2] §3.13.4 p. 75, §3.18.1
//!     p. 93). Address and length registers in MADAM are 22-bit (`bits 23:2`,
//!     forced 4-byte aligned); length stores **`byte_count - 4`** (4-byte
//!     word count minus 1, decrementing by 4 bytes per transferred word;
//!     decrementing past `0` to negative sets MSB = underflow).
//!     Writing `CurAddr` automatically zeroes `NextAddr` on the next tick, and
//!     writing `CurLen` automatically zeroes `NextLen` on the next tick. When
//!     `CurLen` reaches `0` on the final word of a burst, MADAM tests
//!     `NextAddr`: if non-zero, it reloads `(CurAddr, CurLen) <- (NextAddr,
//!     NextLen)` and signals `EOL`; if zero, it signals `EOD` (no loop).
//!     Requesting a channel whose `CurLen` is already negative raises `DMANFW`
//!     in `BADBITS` and disables that channel (official \[2] §3.18.2–3.18.3
//!     pp. 94–96).
//! 12. **EIRAM head-slot refill, consecutive-read hazard, and underrun.**
//!     Input FIFOs `0..=12` present their head sample in `EIRAM` at
//!     `0x070..=0x07C` (non-destructive peek) and `0x0F0..=0x0FC` (pop). When
//!     DSPP reads `0x0F0 + ch`, `EIFIFO` control pops the next word from the
//!     8-deep FIFO into `EIRAM[0x070 + ch]` on the **following tick**; reading
//!     the same FIFO on two consecutive ticks therefore returns the same word
//!     twice. If the FIFO is empty on a pop, the last sample remains in place
//!     (repeat-last), and CLIO sets the channel's underflow flag in FIFO
//!     status (`bit 4`), `BADBITS[ch]`, and `INT1[9]` (`DSPPUNDER`). Direct
//!     CPU writes to `EI` share a 2-halfword holding buffer in the `EIFIFO`
//!     controller; dense consecutive DSPP FIFO reads can stall CPU `EI`
//!     updates (official \[1] pp. 23–24, \[2] §3.13.4 p. 75; `U-1055`).
//! 13. **EO FIFOs, `FLUSH` (`0x3FD`), and overrun.** Writing `0x3F0..=0x3F3`
//!     pushes 16-bit words into the 4 output FIFOs (8 samples each) for
//!     reverb/delay lines or DRAM capture; writing bits `3:0` of `0x3FD`
//!     asserts `FLUSH` to force DMA bursts until the chosen FIFO empties
//!     (`FLUSH` clears on `FIFOINIT` or `DMANFW`). Writing a full EO FIFO sets
//!     FIFO status overflow (`bit 4`), `BADBITS[16 + ch]`, and `INT1[10]`
//!     (`DSPPOVER`). MADAM transfers CLIO audio FIFOs in **3-word (12-byte =
//!     6-sample) bursts** with a 14-tick non-double-buffered inter-burst gap
//!     (official \[2] §3.13.4 p. 75, §3.18 p. 93; `U-1051`, `U-1055`).
//!     *Divergence:* Opera libretro models zero-depth FIFOs with direct DRAM
//!     reads/writes (`opera_clio.c:1145-1208`), omits `0x3FD`, and returns
//!     hardcoded status `2`/`1`; MAME uses 4-sample bursts at depth `<=4`/`>=4`
//!     (`dspp.cpp:1632-1713`) and omits `0x3FD`.
//!
//! ## 4. Audio output path, CD-DA routing verdict, and ADR-0005 resampling
//!
//! 14. **CD-DA audio routing verdict: CD-DA passes through DSPP (NO external
//!     analog mixer).** Confirmed by four independent primary sources:
//!     - **Panasonic FZ-1 Technical Guide** (official \[4] §4-3-1 p. 4-6):
//!       explicitly specifies **"No direct audio conversion capability is
//!       available"** on the 3DO CD-ROM drive and **"Supports transfer of
//!       audio information and sub-code information over digital 3DO IM
//!       Expansion Port."** The drive harness (§4-3-2 pp. 4-6–4-7) carries
//!       only power/LED/eject and digital XBUS signals — zero analog or I2S
//!       audio pins.
//!     - **Panasonic FZ-1 Audio Circuit & FMV Connector** (official \[4]
//!       §3-1-8 p. 3-5, §4-5 p. 4-12, §5-1-7 p. 5-6): the sole audio source
//!       feeding the board's stereo 16-bit DAC (AK4316, IC200) is CLIO's
//!       serial I2S bus (`AUDDAT`, `AUDBCK`, `AUDWS`). Even the optional FMV
//!       MPEG-1 cartridge (`UNCLE` / Woody) has no analog audio pins and moves
//!       audio via DMA (`EXTREQW`/`EXTREQR`) through DRAM and DSPP.
//!     - **Opera Hardware Specification** (official \[2] §3.13.6 p. 76):
//!       confirms there is only one stereo DAC feeding all three outputs (RCA
//!       line-out, controller-port headphone amplifier, and mono-summed RF
//!       modulator).
//!     - **Opera libretro** (\[5] `opera_cdrom.c`, `opera_3do.c`): streams
//!       2,352-byte Red Book CD-DA sectors digitally over XBUS into DRAM for
//!       Portfolio's audio driver to feed into DSPP EI DMA channels; all host
//!       audio comes solely from DSPP `0x3FE`/`0x3FF`.
//!     - *Divergence noted:* MAME `src/mame/misc/3do.cpp:546-548` routes the
//!       generic `CR560B` PC CD-ROM device's analog stereo outputs directly to
//!       `speaker` alongside CLIO's DACs (`3do.cpp:562-563`). That extra
//!       analog path does **not** exist on 3DO hardware and must **not** be
//!       modeled in `TopEmu`.
//! 15. **DAC format, gain, and board analog stage.** DSPP writes signed 16-bit
//!     two's-complement stereo samples to `0x3FE` (Left) and `0x3FF` (Right),
//!     which feed a **64-bit (2 stereo pairs) double-buffered output stack**
//!     (`AudioOutStatus` at `0x0EB` reports `AUDLOCK`, `LFTFULL`, `RGTFULL`)
//!     into CLIO's I2S serializer (`AUDOUT` at `0x0024`). On FZ-1, `XACLK =
//!     16.9344 MHz = 384 * 44,100 Hz`. The boot word (`BITCLKR = 5`,
//!     `WRDREL = 15`) gives `AUDWS = 44,100.000 Hz` and 64 bit clocks per
//!     frame, `AUDBCK = 2.8224 MHz`. The specification's `(BITCLKR + 1) * 2`
//!     reaches that `AUDBCK` only from a 33.8688 MHz input, which stays open
//!     (`top-clio` quirk 16, U-1058). `AUDWS` and the data go into an
//!     AK4316 16-bit 8x-oversampling stereo DAC (1.4 Vrms / 1 Vpp @ 600 Ohm, 3-pole analog
//!     LPF). There is **no hardware master volume**: all channel and master
//!     gain scaling occurs digitally inside DSPP, and hardware `ADBIO` bit 1
//!     controls only the analog output mute transistor (official \[2]
//!     §3.13.5–3.13.8 pp. 76–77, \[4] §3-1-8 p. 3-5; analog board profiles
//!     tracked in `U-1057`).
//! 16. **Resampling contract to `TopEmu` canonical 48 kHz stream (ADR-0005).**
//!     Per `docs/adr/0005-presentation-enhancement-integrity.md` §4, `TopEmu`'s
//!     canonical core audio stream is signed 16-bit stereo PCM on a fixed
//!     **48,000 Hz** grid anchored at power-on, using purely deterministic
//!     integer arithmetic (no `f32`/`f64`, `#![deny(clippy::float_arithmetic)]`)
//!     whose filter/phase history is persisted in savestate:
//!     - Native DSPP DAC sample cadence is exact rational **44,100 Hz** (when
//!       `AUDOUT` is enabled at standard FZ-1 `16.9344 MHz / 384` dividers;
//!       generalize via `XACLK / (4 * (BITCLKR + 1) * (WRDREL + 1))` when
//!       enabled, outputting silence while `AUDOUT.ENABLE = 0` or `ADBIO`
//!       mute is active).
//!     - The native-to-canonical ratio is the exact rational `44,100 / 48,000
//!       = 147 / 160`, tracked as an exact integer phase accumulator in the
//!       ADR-0002 timebase across frame cuts (so per-field sample counts vary
//!       by at most one and never drift).
//!     - Convert the held signed 16-bit stereo sequence (`0x3FE` L, `0x3FF` R)
//!       to 48,000 Hz using a deterministic integer polyphase / windowed-sinc
//!       FIR resampler in Q15/Q24 fixed-point (unity DC gain, symmetric
//!       anti-imaging cutoff below 22.05 kHz, single round-to-nearest-even and
//!       saturate at the final `i16` conversion). All tap history, held L/R
//!       DAC latches, and phase accumulator belong to machine state. Analog
//!       LPF coloring, headphone vs line-out gain, and mono RF downmix remain
//!       presentation-only profiles.
//!
//! ## 5. Batching boundaries (exact synchronization contract)
//!
//! When `TopEmu` batches DSPP execution across multiple `X25M` ticks (e.g., to
//! avoid per-tick scheduler overhead between ARM60 and DSPP), execution
//! **MUST** flush/synchronize at exact cycle boundaries for every one of the
//! following observable cross-device events:
//!
//! 1. **Frame-sync boundaries**: `AUDWS` right-to-left edge (`AUDLOCK = 1`,
//!    every `16.9344 MHz / 384` = 44.1 kHz) and `DSPPCNT` underflow
//!    (`AUDLOCK = 0`) — triggers cyclic reset (`PC = 0`) and DAC latch pop.
//! 2. **CPU accesses to DSPP host registers (`0x17D0..=0x17FC`)**:
//!    `SEMAPHORE` read/write, `SEMAACK` write, `DSPPDMA` write, `DSPPRST0`/
//!    `DSPPRST1` reset writes, `NOISE` read, `DSPPPC`/`DSPPNR` reads, and
//!    `DSPPGW` run/step/clear writes.
//! 3. **CPU writes to `N-mem` (`0x1800..=0x2FFF`) or `EI` (`0x3000..=0x37FF`)**:
//!    self-modifying DSPP code or live coefficient / FIFO-head updates must
//!    become visible at the exact `X25M` tick of the ARM write.
//! 4. **CPU reads of `EO` (`0x3800..=0x3FFF`) or CLIO FIFO status
//!    (`0x0380..=0x03FF`)**: quick-out latches (`0x300..=0x30F`), interrupt
//!    word (`0x39DC`/`0x3FB8`), reload readback (`0x3FBC`), and live FIFO
//!    depths/flags.
//! 5. **CLIO/MADAM audio DMA control writes**: `FIFOINIT` (`0x0300`),
//!    `DMAREQEN`/`DMAREQDIS` (`0x0304`/`0x0308`), `SetMode`/`ClrMode`
//!    (`0x0050`/`0x0054`), `AUDOUT`/`AUDIN` (`0x0024`/`0x0020`), and MADAM
//!    DMA stack writes (`0x0330_0400..=0x0330_053C`).
//! 6. **DSPP-initiated FIFO pops/pushes and DMA events**: `0x0F0..=0x0FC` pop
//!    crossing a refill watermark or emptying a FIFO (`EOD` mode-0 IRQ or
//!    `DSPPUNDER`), `0x3F0..=0x3F3` push crossing a drain watermark or
//!    overflowing (`DSPPOVER`), `0x3FD` EO flush, MADAM DMA burst completion,
//!    auto-loop reload (`EOL` / `DRDINT*` / `DDRINT*`), and `DMANFW`.
//! 7. **DSPP interrupt generation**: any DSPP write to `0x3EE` raises
//!    `DSPPINT` (`INT0` bit 11) and latches the interrupt word at that exact
//!    instruction's write-back tick.
//!
//! Between consecutive boundaries (for example, straight-line arithmetic over
//! `I-mem` while `SLEEP` or no DMA/CPU touch is pending), DSPP may advance in
//! a single deterministic burst up to the earliest pending boundary tick.
//!
//! ## 6. Reference comparison summary
//!
//! ```text
//! Topic              Patent / Spec [1][2][3]   Opera libretro [5]         MAME [6]
//! ALU width          20-bit Q19 (16+4 guard)   32-bit (ALUSIZEMASK=F..F)  20-bit
//! Execution timing   3-FSM, 1/2/3-tick crunch  Instantaneous per sample   1 tick/word, no crunch wait
//! Frame rate         AUDLOCK 44.1k / cnt 568   Fixed 12.5M/44.1k + 568    44.1k DAC + 568 counter
//! Subroutine stack   1-deep SUBR register      1-deep RBSR                4-deep stack (Bulldog)
//! BFM / delay slot   JUST_BRANCHED 1-tick slot Unconditional JUMP         NOP
//! OP_MASK            5-bit operand reuse mask  Implemented (b4..b0)       TODO (unimplemented)
//! BSEL=1000 rotate   1-bit rot of 19:4 -> C    Rotates b19 to b4 and C    Omitted
//! EI/EO FIFOs        8-sample + 3-word bursts  Zero-depth direct DRAM     8-sample + 4-sample bursts
//! CD-DA routing      Digital XBUS->DRAM->DSPP  Digital XBUS->DRAM->DSPP   Extra analog CR560B route
//! ```
//!
//! # Known unknowns
//!
//! - U-1052 — DSPP `COMPUTE_WAIT` exact pipeline stalls, `MOVE`/write-back hazards, and Blue/Red silicon bug fixes on Green/Anvil.
//! - U-1053 — DSPP `OP_MASK` bit ordering, `BSEL=1000` rotate-left-1 carry injection, `0x8000 * 0x8000` multiply edge, and ALU `C`/`V` flags on `NEG`/`ADDC`/`SUBB`/`A±1`.
//! - U-1054 — DSPP `AudioOutStatus` (`0x0EB`) bit positions, 64-bit DAC buffer overflow/underflow behaviour, and overrun `DSPPError` latching.
//! - U-1055 — DSPP FIFO DMA request watermarks, consecutive-tick EI read refill timing, CPU EI write queue contention, and `0x3FD` flush timing.
//! - U-1056 — DSPP host memory window mirroring (`0x1800..=0x3FFF`), `DSPPDMA` (`0x17E0` / CRC 15), `DSPPGW-step` (`0x17FC` b1), and semaphore synchronization latency.
//! - U-1057 — Board-level analog audio filter response, AK4316 oversampling delay, `ADBIO` mute ramp, and revision gain calibration.
//!
//! # References
//!
//! 1. Donald Gray / The 3DO Company, *Digital Signal Processor Architecture*
//!    (PCT/US93/00119, `WO 94/16383`), archived at
//!    [3dodev.com](https://3dodev.com/_media/documentation/patents/wo09416383a1_-_digital_signal_processor_architecture.pdf):
//!    pp. 10–48 (datapath, RAM/IO, clock/AUDLOCK, FIFOs, ISA, RBASE/RMAP),
//!    Appendix I pp. 49–55 (`N_FETCHER`), Appendix II pp. 56–64 (`OPERAND_LOADER`),
//!    Appendix III pp. 65–71 (`CRUNCHER`), Fig. 7 p. 95 (formats), Fig. 10 (RMAP).
//! 2. The 3DO Company, *Opera Hardware Specification* (1993-08-18 / rev 1993-11-16),
//!    archived at [3dodev.com](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf):
//!    §3.13 (audio clocks, DSPP, FIFOs, DAC, volume pp. 73–77), §3.18 (DMA
//!    requesters, looping, `DMANFW`, termination pp. 92–96).
//! 3. The 3DO Company, *Opera Hardware Addresses* (1993-10-20 / rev 1993-11-16),
//!    archived at [3dodev.com](https://3dodev.com/_media/documentation/hardware/opera/opera_-_hardware_addresses_1993-10-20_.pdf):
//!    §2.3 MADAM DMA stack (p. 17), §2.4 CLIO `AUDIN`/`AUDOUT` (p. 22),
//!    FIFO init/enable/status (pp. 29–30), DSPP host interface (pp. 33–34).
//! 4. Matsushita / Panasonic & The 3DO Company, *Panasonic FZ-1 Technical Guide (US)*,
//!    archived at [3dodev.com](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf):
//!    §2 specs (p. 2-2), §3-1-8 audio circuit & AK4316 DAC (p. 3-5),
//!    §4-3-1–4-3-2 CD-ROM drive no-DAC digital XBUS transfer (pp. 4-6–4-7),
//!    §4-5 FMV connector DMA-only audio (pp. 4-11–4-12), §5-1-7 audio check (p. 5-6).
//! 5. Opera libretro contributors, [opera-libretro](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2)
//!    at `ad9d717a44076282f059830ddf52f716bbd844d2`:
//!    `libopera/opera_dsp.c:42-1520` (operand mask at 161-168, 826-841 and
//!    1091-1092), `libopera/opera_clio.c:663-752,1102-1280`,
//!    `libopera/opera_cdrom.c:565,923-991`, `libopera/opera_3do.c:175-210`.
//! 6. MAME contributors, [MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663)
//!    at `043dda967f580d5d926124c2f866b9e5ce46f663`:
//!    `src/devices/cpu/dspp/dspp.h:1-468`, `src/devices/cpu/dspp/dspp.cpp:54-2240`,
//!    `src/devices/cpu/dspp/dsppdasm.cpp:1-600`, `src/mame/misc/3do_clio.cpp:52-75,675-810,915-922`,
//!    `src/mame/misc/3do.cpp:545-565`.
//! 7. 3dodev.com community hardware documentation:
//!    [Opera DSP](https://3dodev.com/documentation/hardware/opera/dsp),
//!    [Opera CD-ROM](https://3dodev.com/documentation/hardware/opera/cdrom).
//! 8. `TopEmu` `docs/adr/0005-presentation-enhancement-integrity.md` §4
//!    (canonical 48 kHz integer stereo audio stream and resampling contract).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod device;
mod fifo;
mod memory;
mod pipeline;
mod state;

#[cfg(test)]
mod tests;

pub use device::{Dspp, Frame, TickEvents, TickRun};
pub use fifo::{DAC_CHANNELS, EI_CHANNELS, EO_CHANNELS, FIFO_DEPTH};
pub use state::{DsppState, PipelineState};

/// Savestate chunk tag.
pub const CHUNK: [u8; 4] = *b"DSPP";
/// Savestate chunk version.
pub const VERSION: u16 = 1;

/// Optional pipeline observations. The ordinary tick specializes this away.
pub trait DsppObserver {
    const ENABLED: bool = true;

    fn instruction(&mut self, _pc: u16, _word: u16, _delay_slot: bool, _subr: u16) {}
    fn program_read(&mut self, _address: u16, _word: u16) {}
    fn data_read(&mut self, _address: u16, _word: u16) {}
    fn data_write(&mut self, _address: u16, _word: u16) {}
    fn frame(&mut self, _overrun: bool) {}
}

impl DsppObserver for () {
    const ENABLED: bool = false;
}
