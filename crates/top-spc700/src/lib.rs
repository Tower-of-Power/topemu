// SPDX-License-Identifier: MPL-2.0
//! Sony S-SMP (SPC700) — 8-bit audio processor (`CXP1100Q-1` / integrated `S-APU`).
//!
//! # Used in
//!
//! Super Nintendo Entertainment System / Super Famicom (NTSC-J, NTSC-U and PAL)
//! across all hardware revisions (`consensus` \[1]\[2]\[4]\[5]):
//!
//! - Early multi-chip motherboards (`SHVC-CPU-01`) mount a discrete Sony S-SMP
//!   (`CXP1100Q-1`) alongside a discrete Sony S-DSP (`CXD1222Q-1`), two 32 KiB
//!   PSRAM chips (64 KiB ARAM), a stereo DAC, and an independent `24.576 MHz`
//!   nominal ceramic resonator inside the shielded `SHVC-SOUND` daughterboard
//!   module.
//! - Mid-revision motherboards (`SNS-CPU-GPM-01/02`, `SNS-CPU-RGB-01/02`) move
//!   the discrete S-SMP and S-DSP directly onto the main PCB with a board-mounted
//!   `24.576 MHz` ceramic resonator (`X2`).
//! - Late cost-reduced motherboards (`SNS-CPU-APU-01`, `SNS-CPU-1CHIP-01/02/03`,
//!   `SNS-101` / `SHVC-101` Junior) integrate the S-SMP, S-DSP, and boot ROM into
//!   a single monolithic Sony `S-APU` package still clocked by its own `24.576 MHz`
//!   nominal ceramic resonator (`X2`). Observable digital behaviour is identical
//!   across discrete and integrated revisions except for undocumented `TEST`
//!   (`$00F0`) RAM-disable readback (`$5A` vs `$FF`; see §2.1 and [U-1552]).
//!
//! # Overview
//!
//! The S-SMP is a custom 8-bit Sony microcontroller built around the SPC700 CPU
//! core. Together with the paired [Sony S-DSP](../../top-sdsp/src/lib.rs) and
//! 64 KiB of shared Audio RAM (ARAM), it forms a completely self-contained audio
//! subsystem driven by its own asynchronous clock domain (Epic #651 decision D3
//! \[8]). The S-SMP has no direct access to the SNES A-Bus, cartridge ROM, or
//! WRAM, and no external hardware IRQ or NMI pins are wired on the SNES; all
//! host communication crosses four bidirectional 8-bit I/O port latches mapped
//! at `$00F4–$00F7` on the S-SMP and `$2140–$2143` (mirrored across
//! `$2140–$217F`) on the S-CPU B-Bus (`consensus` \[1]\[2]\[5]\[6]).
//!
//! **Clock hierarchy and asynchronous time domain.** The S-DSP drives the S-SMP
//! input clock (`CPUK`) at one-twelfth of the APU ceramic resonator frequency
//! (`F_apu / 12`). At default `TEST` (`$00F0`) wait states (`0`), each S-SMP bus
//! cycle consumes `2` input clocks (`F_apu / 24`), yielding `32` normal S-SMP
//! cycles per stereo S-DSP output sample (`F_apu / 768`). The 64 KiB ARAM bus
//! runs at `F_apu / 8` (`3` bus slots per `F_apu / 24` cycle: `2` slots owned by
//! S-DSP and `1` slot owned by S-SMP), so S-DSP sample and echo DMA never stall
//! S-SMP execution (`consensus` \[1]\[2]\[5]\[6]).
//!
//! ```text
//! Signal / event                Divider      Nominal 24.576 MHz   Board-row default (32,040 Hz)
//! APU ceramic resonator (X2)    / 1          24,576,000 Hz        24,606,720 Hz
//! ARAM 3-slot multiplexed bus   / 8           3,072,000 Hz         3,075,840 Hz
//! S-SMP input clock (CPUK)      / 12          2,048,000 Hz         2,050,560 Hz
//! S-SMP normal bus cycle / DSP  / 24          1,024,000 Hz         1,025,280 Hz
//! Timer 2 Stage-1 clock (64k)   / 384            64,000 Hz            64,080 Hz
//! S-DSP stereo sample rate      / 768            32,000 Hz            32,040 Hz
//! Timer 0 / Timer 1 Stage-1     / 3,072           8,000 Hz             8,010 Hz
//! ```
//!
//! **Evidence tags** follow `docs/process/CLEAN-ROOM.md` \[8]: `hw-measured`,
//! `official`, `consensus` (≥ 2 independent accurate sources agree),
//! `single-source (<name>)` (pinned Mesen2 `20ba206c` decides SNES divergences),
//! and `unknown` (`U-1550..U-1569`).
//!
//! # Register / port map
//!
//! ## 1. SPC700 architectural registers
//!
//! ```text
//! Reg   Width  Power-on (Mesen2)   Power-on (ares)  Soft reset  Notes
//! A     8 b    $00                 $00              $00         Accumulator; low byte of YA
//! Y     8 b    $00                 $00              $00         Index Y; high byte of YA
//! X     8 b    $00                 $00              $00         Index X
//! SP    8 b    $FF                 $EF              $FF / $EF   Stack pointer in page 1 ($0100-$01FF)
//! PC    16 b   [$FFFE..$FFFF]      [$FFFE..$FFFF]   [$FFFE..]   Loaded from reset vector ($FFC0 via IPL)
//! PSW   8 b    $00                 $02 (Z=1)        $00         N(7) V(6) P(5) B(4) H(3) I(2) Z(1) C(0)
//! ```
//!
//! `P` (PSW bit 5, Direct Page) selects `$0000–$00FF` when `0` and `$0100–$01FF`
//! when `1`; it must be `0` on reset so IPL zero-page instructions access page 0
//! (`consensus` \[1]\[2]). `I` (bit 2) is stored and toggled by `EI`/`DI`/`BRK`/`PLP`
//! but gates no hardware IRQ on the SNES. `B` (bit 4) is set by `BRK` after the
//! pre-`BRK` PSW is pushed.
//!
//! ## 2. S-SMP 64 KiB address map
//!
//! ```text
//! Address        Read source                        Write target
//! $0000-$00EF    ARAM page 0                        ARAM page 0
//! $00F0-$00FF    S-SMP control / I/O registers      S-SMP control / I/O AND underlying ARAM*
//! $0100-$01FF    ARAM page 1 (stack page)           ARAM page 1 (stack page)
//! $0200-$FFBF    ARAM                               ARAM
//! $FFC0-$FFFF    64-byte IPL ROM if CONTROL.7 = 1   Always underlying ARAM (never ROM)*
//!                else underlying ARAM
//! ```
//!
//! `*` Writes to `$00F0–$00FF` and `$FFC0–$FFFF` always write through to
//! underlying ARAM whenever `TEST.1` (`ramWritable`) is `1` (and `TEST.2`
//! `ramDisable` is `0`), even while I/O or IPL ROM overlays reads (`consensus`
//! \[1]\[2]\[5]\[6]). Those underlying bytes are readable by the S-DSP (BRR/echo)
//! and, for `$FFC0–$FFFF`, by the S-SMP once `CONTROL.7` is cleared to `0`.
//!
//! ## 3. Control page `$00F0–$00FF`
//!
//! ```text
//! Addr   Name      Access  Read value  Power-on / Reset  Bit fields (MSB .. LSB)
//! $00F0  TEST      W*      $00         $0A (internal)    7..6:int wait  5..4:ext wait  3:tmr en
//!                                                        2:ram dis(U-1552)  1:ram wr en  0:tmr dis
//! $00F1  CONTROL   W       $00         $80 (IPL on)      7:IPL en  6:-  5:clr P2/3  4:clr P0/1
//!                                                        3:-  2:T2 en  1:T1 en  0:T0 en
//! $00F2  DSPADDR   R/W     latch       $00               7:RO mirror flag  6..0:DSP reg ($00-$7F)
//! $00F3  DSPDATA   R/W     DSP[a&$7F]  (DSP reg)         7..0:DSP reg data (write ignored if a>=80)
//! $00F4  CPUIO0    R/W     cpu->smp[0] $00 / $00         7..0:R=S-CPU $2140 latch, W=smp->cpu[0]
//! $00F5  CPUIO1    R/W     cpu->smp[1] $00 / $00         7..0:R=S-CPU $2141 latch, W=smp->cpu[1]
//! $00F6  CPUIO2    R/W     cpu->smp[2] $00 / $00         7..0:R=S-CPU $2142 latch, W=smp->cpu[2]
//! $00F7  CPUIO3    R/W     cpu->smp[3] $00 / $00         7..0:R=S-CPU $2143 latch, W=smp->cpu[3]
//! $00F8  AUXIO4    R/W     aux[0]      $00               7..0:internal R/W latch (not on B-Bus)
//! $00F9  AUXIO5    R/W     aux[1]      $00               7..0:internal R/W latch (not on B-Bus)
//! $00FA  T0TARGET  W       $00         $00 (=256)        7..0:Timer 0 Stage-2 divider (8 kHz base)
//! $00FB  T1TARGET  W       $00         $00 (=256)        7..0:Timer 1 Stage-2 divider (8 kHz base)
//! $00FC  T2TARGET  W       $00         $00 (=256)        7..0:Timer 2 Stage-2 divider (64 kHz base)
//! $00FD  T0OUT     R(clr)  0..15       $0F(pwr)/$00(rst) 7..4:0  3..0:Timer 0 4-bit counter (rc)
//! $00FE  T1OUT     R(clr)  0..15       $0F(pwr)/$00(rst) 7..4:0  3..0:Timer 1 4-bit counter (rc)
//! $00FF  T2OUT     R(clr)  0..15       $0F(pwr)/$00(rst) 7..4:0  3..0:Timer 2 4-bit counter (rc)
//! ```
//!
//! `*` `$00F0` (`TEST`) updates internal control latches only when `PSW.5` (`P`)
//! is `0` (`consensus` \[1]\[2]\[5]\[6]).
//!
//! ## 4. S-CPU B-Bus port map (`$2140–$217F`)
//!
//! ```text
//! S-CPU addr         Mirror mask   Read source        Write target
//! $2140 (+4*k)       addr & $03    smp_to_cpu[0]      cpu_to_smp[0]  (read at S-SMP $00F4)
//! $2141 (+4*k)       addr & $03    smp_to_cpu[1]      cpu_to_smp[1]  (read at S-SMP $00F5)
//! $2142 (+4*k)       addr & $03    smp_to_cpu[2]      cpu_to_smp[2]  (read at S-SMP $00F6)
//! $2143 (+4*k)       addr & $03    smp_to_cpu[3]      cpu_to_smp[3]  (read at S-SMP $00F7)
//! ```
//!
//! The 64-byte B-Bus range `$2140–$217F` mirrors the four ports 16 times
//! (`addr & 3`) for both S-CPU accesses and B-Bus DMA/HDMA transfers
//! (`consensus` \[1]\[2]\[5]\[6]).
//!
//! # Behaviour and quirks
//!
//! ## 1. SPC700 instruction set — all 256 opcodes and cycle-by-cycle bus sequences
//!
//! Every opcode byte `$00–$FF` is defined; there are no illegal or undefined
//! opcodes (`consensus` \[1]\[2]\[5]\[6]). All direct-page addresses wrap within
//! the active 256-byte page `(P << 8) | (offset & $FF)`, including `dp + X`,
//! `dp + Y`, indirect pointer high bytes `(dp + 1) & $FF`, and 16-bit word
//! operations (`MOVW`, `ADDW`, `SUBW`, `CMPW`, `INCW`, `DECW`). Stack pushes and
//! pulls wrap within `$0100–$01FF` (`SP` is 8-bit). Absolute 13-bit bit operands
//! (`m.b`) decode `addr = word & $1FFF` (`$0000–$1FFF`) and `bit = word >> 13`.
//!
//! ### 1.1 Complete 256-opcode matrix (mnemonic, addressing mode, bus cycles)
//!
//! Cycle counts are normal S-SMP bus cycles (`2` input clocks each at `TEST`
//! wait state `0`). Conditional branches list `not-taken / taken`.
//!
//! ```text
//! Op   x0              x1          x2          x3              x4             x5              x6             x7
//! 0x   NOP (2)         TCALL 0 (8) SET1 d.0(4) BBS d.0,r(5/7)  OR A,d (3)     OR A,!a (4)     OR A,(X) (3)   OR A,[d+X](6)
//! 1x   BPL r (2/4)     TCALL 1 (8) CLR1 d.0(4) BBC d.0,r(5/7)  OR A,d+X (4)   OR A,!a+X (5)   OR A,!a+Y (5)  OR A,[d]+Y(6)
//! 2x   CLRP (2)        TCALL 2 (8) SET1 d.1(4) BBS d.1,r(5/7)  AND A,d (3)    AND A,!a (4)    AND A,(X) (3)  AND A,[d+X](6)
//! 3x   BMI r (2/4)     TCALL 3 (8) CLR1 d.1(4) BBC d.1,r(5/7)  AND A,d+X (4)  AND A,!a+X (5)  AND A,!a+Y (5) AND A,[d]+Y(6)
//! 4x   SETP (2)        TCALL 4 (8) SET1 d.2(4) BBS d.2,r(5/7)  EOR A,d (3)    EOR A,!a (4)    EOR A,(X) (3)  EOR A,[d+X](6)
//! 5x   BVC r (2/4)     TCALL 5 (8) CLR1 d.2(4) BBC d.2,r(5/7)  EOR A,d+X (4)  EOR A,!a+X (5)  EOR A,!a+Y (5) EOR A,[d]+Y(6)
//! 6x   CLRC (2)        TCALL 6 (8) SET1 d.3(4) BBS d.3,r(5/7)  CMP A,d (3)    CMP A,!a (4)    CMP A,(X) (3)  CMP A,[d+X](6)
//! 7x   BVS r (2/4)     TCALL 7 (8) CLR1 d.3(4) BBC d.3,r(5/7)  CMP A,d+X (4)  CMP A,!a+X (5)  CMP A,!a+Y (5) CMP A,[d]+Y(6)
//! 8x   SETC (2)        TCALL 8 (8) SET1 d.4(4) BBS d.4,r(5/7)  ADC A,d (3)    ADC A,!a (4)    ADC A,(X) (3)  ADC A,[d+X](6)
//! 9x   BCC r (2/4)     TCALL 9 (8) CLR1 d.4(4) BBC d.4,r(5/7)  ADC A,d+X (4)  ADC A,!a+X (5)  ADC A,!a+Y (5) ADC A,[d]+Y(6)
//! Ax   EI (3)          TCALL A (8) SET1 d.5(4) BBS d.5,r(5/7)  SBC A,d (3)    SBC A,!a (4)    SBC A,(X) (3)  SBC A,[d+X](6)
//! Bx   BCS r (2/4)     TCALL B (8) CLR1 d.5(4) BBC d.5,r(5/7)  SBC A,d+X (4)  SBC A,!a+X (5)  SBC A,!a+Y (5) SBC A,[d]+Y(6)
//! Cx   DI (3)          TCALL C (8) SET1 d.6(4) BBS d.6,r(5/7)  MOV d,A (4)    MOV !a,A (5)    MOV (X),A (4)  MOV [d+X],A(7)
//! Dx   BNE r (2/4)     TCALL D (8) CLR1 d.6(4) BBC d.6,r(5/7)  MOV d+X,A (5)  MOV !a+X,A (6)  MOV !a+Y,A (6) MOV [d]+Y,A(7)
//! Ex   CLRV (2)        TCALL E (8) SET1 d.7(4) BBS d.7,r(5/7)  MOV A,d (3)    MOV A,!a (4)    MOV A,(X) (3)  MOV A,[d+X](6)
//! Fx   BEQ r (2/4)     TCALL F (8) CLR1 d.7(4) BBC d.7,r(5/7)  MOV A,d+X (4)  MOV A,!a+X (5)  MOV A,!a+Y (5) MOV A,[d]+Y(6)
//!
//! Op   x8              x9              xA              xB             xC             xD            xE              xF
//! 0x   OR A,#i (2)     OR dd,ds (6)    OR1 C,m.b (5)   ASL d (4)      ASL !a (5)     PUSH PSW (4)  TSET1 !a (6)    BRK (8)
//! 1x   OR d,#i (5)     OR (X),(Y)(5)   DECW d (6)      ASL d+X (5)    ASL A (2)      DEC X (2)     CMP X,!a (4)    JMP [!a+X](6)
//! 2x   AND A,#i (2)    AND dd,ds (6)   OR1 C,/m.b (5)  ROL d (4)      ROL !a (5)     PUSH A (4)    CBNE d,r(5/7)   BRA r (4)
//! 3x   AND d,#i (5)    AND (X),(Y)(5)  INCW d (6)      ROL d+X (5)    ROL A (2)      INC X (2)     CMP X,d (3)     CALL !a (8)
//! 4x   EOR A,#i (2)    EOR dd,ds (6)   AND1 C,m.b (4)  LSR d (4)      LSR !a (5)     PUSH X (4)    TCLR1 !a (6)    PCALL u (6)
//! 5x   EOR d,#i (5)    EOR (X),(Y)(5)  CMPW YA,d (4)   LSR d+X (5)    LSR A (2)      MOV X,A (2)   CMP Y,!a (4)    JMP !a (3)
//! 6x   CMP A,#i (2)    CMP dd,ds (5)   AND1 C,/m.b(4)  ROR d (4)      ROR !a (5)     PUSH Y (4)    DBNZ d,r(5/7)   RET (5)
//! 7x   CMP d,#i (5)    CMP (X),(Y)(5)  ADDW YA,d (5)   ROR d+X (5)    ROR A (2)      MOV A,X (2)   CMP Y,d (3)     RETI (6)
//! 8x   ADC A,#i (2)    ADC dd,ds (6)   EOR1 C,m.b (5)  DEC d (4)      DEC !a (5)     MOV Y,#i (2)  POP PSW (4)     MOV d,#i (5)
//! 9x   ADC d,#i (5)    ADC (X),(Y)(5)  SUBW YA,d (5)   DEC d+X (5)    DEC A (2)      MOV X,SP (2)  DIV YA,X (12)   XCN A (5)
//! Ax   SBC A,#i (2)    SBC dd,ds (6)   MOV1 C,m.b (4)  INC d (4)      INC !a (5)     CMP Y,#i (2)  POP A (4)       MOV (X)+,A(4)
//! Bx   SBC d,#i (5)    SBC (X),(Y)(5)  MOVW YA,d (5)   INC d+X (5)    INC A (2)      MOV SP,X (2)  DAS A (3)       MOV A,(X)+(4)
//! Cx   CMP X,#i (2)    MOV !a,X (5)    MOV1 m.b,C (6)  MOV d,Y (4)    MOV !a,Y (5)   MOV X,#i (2)  POP X (4)       MUL YA (9)
//! Dx   MOV d,X (4)     MOV d+Y,X (5)   MOVW d,YA (5)   MOV d+X,Y (5)  DEC Y (2)      MOV A,Y (2)   CBNE d+X,r(6/8) DAA A (3)
//! Ex   MOV A,#i (2)    MOV X,!a (4)    NOT1 m.b (5)    MOV Y,d (3)    MOV Y,!a (4)   NOTC (3)      POP Y (4)       SLEEP (halt)
//! Fx   MOV X,d (3)     MOV X,d+Y (4)   MOV dd,ds (5)   MOV Y,d+X (4)  INC Y (2)      MOV Y,A (2)   DBNZ Y,r(4/6)   STOP (halt)
//! ```
//!
//! ### 1.2 Cycle-by-cycle bus transaction sequences
//!
//! Legend: `Op` = fetch opcode at `PC++`, `Imm` = fetch operand at `PC++`,
//! `Rd(a)` = read `a` (triggers I/O side effects such as `$FD–$FF` read-clear),
//! `DRd(a)` = dummy read `a` (identical bus cycle to `Rd`, including `$FD–$FF`
//! clear and external/internal wait-state selection!), `Wr(a)` = write `a`,
//! `Idle` = internal cycle (no external bus read/write; uses `TEST` internal
//! wait-state speed). `dp(x)` denotes `(P << 8) | (x & $FF)`. All sequences are
//! `consensus` \[1]\[2] except the four explicit divergences marked `*` (see §7
//! and [U-1553]).
//!
//! ```text
//! Instruction class / opcodes                 Cyc  Bus cycle sequence (cycle 1 = Op)
//! Implied 2-cyc (NOP,CLRP,SETP,CLRC,SETC,     2    Op, DRd(PC)
//!   CLRV,ASL/ROL/LSR/ROR/INC/DEC reg,MOV r,r)
//! EI ($A0), DI ($C0), NOTC ($ED)              3    Op, DRd(PC), Idle
//! DAA ($DF), DAS ($BE) *                      3    Op, Idle[Mesen2]/DRd(PC)[ares], Idle
//! XCN A ($9F)                                 5    Op, DRd(PC), Idle, Idle, Idle
//! MUL YA ($CF)                                9    Op, DRd(PC), Idle x7
//! DIV YA,X ($9E)                              12   Op, DRd(PC), Idle x10
//! Immediate ALU/LD/CMP (A/X/Y, #i)            2    Op, Imm
//! Direct read (ALU/LD/CMP r, d)               3    Op, Imm(d), Rd(dp(d))
//! Direct+idx read (d+X, d+Y)                  4    Op, Imm(d), Idle, Rd(dp(d+idx))
//! Direct RMW (ASL/ROL/LSR/ROR/INC/DEC/SET1/   4    Op, Imm(d), Rd(dp(d)), Wr(dp(d))
//!   CLR1 d)
//! Direct+X RMW (d+X)                          5    Op, Imm(d), Idle, Rd(dp(d+X)), Wr(dp(d+X))
//! Direct write (MOV d, A/X/Y)                 4    Op, Imm(d), DRd(dp(d)), Wr(dp(d))
//! Direct+idx write (MOV d+X/Y, A/X/Y)         5    Op, Imm(d), Idle, DRd(dp(d+idx)), Wr(dp(d+idx))
//! Indirect (X) read (ALU/LD A, (X))           3    Op, DRd(PC), Rd(dp(X))
//! Indirect (X) write (MOV (X), A)             4    Op, DRd(PC), DRd(dp(X)), Wr(dp(X))
//! MOV (X)+, A ($AF)  [quirk: no dest DRd]     4    Op, DRd(PC), Idle, Wr(dp(X++))
//! MOV A, (X)+ ($BF)  [quirk: trailing Idle]   4    Op, DRd(PC), Rd(dp(X++)), Idle
//! (X),(Y) ALU ($19/$39/$59/$99/$B9)           5    Op, DRd(PC), Rd(dp(Y)), Rd(dp(X)), Wr(dp(X))
//! CMP (X),(Y) ($79)                           5    Op, DRd(PC), Rd(dp(Y)), Rd(dp(X)), Idle
//! dd,ds ALU ($09/$29/$49/$89/$A9)             6    Op, Imm(ds), Rd(dp(ds)), Imm(dd), Rd(dp(dd)), Wr(dp(dd))
//! CMP dd,ds ($69)                             5    Op, Imm(ds), Rd(dp(ds)), Imm(dd), Rd(dp(dd)), Idle
//! MOV dd,ds ($FA)    [quirk: no dest DRd]     5    Op, Imm(ds), Rd(dp(ds)), Imm(dd), Wr(dp(dd))
//! d,#i ALU ($18/$38/$58/$98/$B8)              5    Op, Imm(i), Imm(d), Rd(dp(d)), Wr(dp(d))
//! CMP d,#i ($78)                              5    Op, Imm(i), Imm(d), Rd(dp(d)), Idle
//! MOV d,#i ($8F)     [has dest DRd]           5    Op, Imm(i), Imm(d), DRd(dp(d)), Wr(dp(d))
//! [d+X] read ($07/$27/$47/$67/$87/$A7/$E7)    6    Op, Imm(d), Idle, Rd(dp(d+X)), Rd(dp(d+X+1)), Rd(ptr)
//! MOV [d+X], A ($C7)                          7    Op, Imm(d), Idle, Rd(dp(d+X)), Rd(dp(d+X+1)), DRd(ptr), Wr(ptr)
//! [d]+Y read ($17/$37/$57/$77/$97/$B7/$F7) *  6    Mesen2: Op, Imm(d), Rd(dp(d)), Rd(dp(d+1)), Idle, Rd(ptr+Y)
//!                                                  ares:   Op, Imm(d), Idle, Rd(dp(d)), Rd(dp(d+1)), Rd(ptr+Y)
//! MOV [d]+Y, A ($D7)                          7    Op, Imm(d), Rd(dp(d)), Rd(dp(d+1)), Idle, DRd(ptr+Y), Wr(ptr+Y)
//! Absolute read (!a)                          4    Op, Imm(lo), Imm(hi), Rd(a)
//! Absolute+idx read (!a+X, !a+Y)              5    Op, Imm(lo), Imm(hi), Idle, Rd(a+idx)
//! Absolute RMW (!a)                           5    Op, Imm(lo), Imm(hi), Rd(a), Wr(a)
//! Absolute write (MOV !a, A/X/Y)              5    Op, Imm(lo), Imm(hi), DRd(a), Wr(a)
//! Absolute+idx write (MOV !a+X/Y, A)          6    Op, Imm(lo), Imm(hi), Idle, DRd(a+idx), Wr(a+idx)
//! TSET1/TCLR1 !a ($0E/$4E)                    6    Op, Imm(lo), Imm(hi), Rd(a), DRd(a), Wr(a)
//! AND1/NAND1/MOV1 C,m.b ($4A/$6A/$AA)         4    Op, Imm(lo), Imm(hi), Rd(m)
//! OR1/NOR1/EOR1 C,m.b ($0A/$2A/$8A)           5    Op, Imm(lo), Imm(hi), Rd(m), Idle
//! NOT1 m.b ($EA)                              5    Op, Imm(lo), Imm(hi), Rd(m), Wr(m)
//! MOV1 m.b,C ($CA)                            6    Op, Imm(lo), Imm(hi), Rd(m), Idle, Wr(m)
//! CMPW YA,d ($5A)    [no Idle]                4    Op, Imm(d), Rd(dp(d)), Rd(dp(d+1))
//! MOVW/ADDW/SUBW YA,d ($BA/$7A/$9A)           5    Op, Imm(d), Rd(dp(d)), Idle, Rd(dp(d+1))
//! MOVW d,YA ($DA)    [DRd low byte only]      5    Op, Imm(d), DRd(dp(d)), Wr(dp(d)), Wr(dp(d+1))
//! INCW/DECW d ($3A/$1A)                       6    Op, Imm(d), Rd(dp(d)), Wr(dp(d)), Rd(dp(d+1)), Wr(dp(d+1))
//! Relative branch (not taken / taken)         2/4  Op, Imm(rel) [, Idle, Idle]
//! BRA ($2F)                                   4    Op, Imm(rel), Idle, Idle
//! BBS/BBC d.b,r; CBNE d,r (nt / tk)           5/7  Op, Imm(d), Rd(dp(d)), Idle, Imm(rel) [, Idle, Idle]
//! CBNE d+X,r ($DE) (nt / tk)                  6/8  Op, Imm(d), Idle, Rd(dp(d+X)), Idle, Imm(rel) [, Idle, Idle]
//! DBNZ d,r ($6E) (nt / tk)                    5/7  Op, Imm(d), Rd(dp(d)), Wr(dp(d)), Imm(rel) [, Idle, Idle]
//! DBNZ Y,r ($FE) (nt / tk)                    4/6  Op, DRd(PC), Idle, Imm(rel) [, Idle, Idle]
//! JMP !a ($5F)                                3    Op, Imm(lo), Imm(hi)
//! JMP [!a+X] ($1F)                            6    Op, Imm(lo), Imm(hi), Idle, Rd(a+X), Rd(a+X+1)
//! CALL !a ($3F)                               8    Op, Imm(lo), Imm(hi), Idle, Wr(SP--), Wr(SP--), Idle, Idle
//! PCALL u ($4F)                               6    Op, Imm(u), Idle, Wr(SP--), Wr(SP--), Idle
//! TCALL n ($n1, vec = $FFDE - 2*n)            8    Op, DRd(PC), Idle, Wr(SP--), Wr(SP--), Idle, Rd(vec), Rd(vec+1)
//! RET ($6F)                                   5    Op, DRd(PC), Idle, Rd(++SP), Rd(++SP)
//! RETI ($7F)                                  6    Op, DRd(PC), Idle, Rd(++SP:P), Rd(++SP:lo), Rd(++SP:hi)
//! BRK ($0F) *                                 8    Op, Idle[Mesen2]/DRd(PC)[ares], Wr(PCH), Wr(PCL), Wr(P),
//!                                                  Idle, Rd($FFDE), Rd($FFDF); sets B=1, I=0
//! PUSH reg ($0D/$2D/$4D/$6D)                  4    Op, DRd(PC), Wr(SP--), Idle
//! POP reg ($8E/$AE/$CE/$EE)                   4    Op, DRd(PC), Idle, Rd(++SP)
//! SLEEP ($EF), STOP ($FF) *                   halt Loops internal idle until reset (see §1.3 & U-1553)
//! ```
//!
//! ### 1.3 Critical ALU and instruction edge cases
//!
//! 1. **Store dummy reads and I/O side effects.** Normal store instructions
//!    (`MOV d/!a/(X)/[d+X]/[d]+Y, r`, `MOV d, #i`, `MOVW d, YA` low byte) execute
//!    a bus read of the target address on the cycle preceding the write. Writing
//!    to `$FD–$FF` with one of these instructions therefore triggers a timer
//!    read-clear on the dummy-read cycle, whereas `MOV (X)+, A` (`$AF`) and
//!    `MOV dd, ds` (`$FA`) omit the destination dummy read (`consensus`
//!    \[1]\[2]\[5]).
//! 2. **`TSET1` (`$0E`) and `TCLR1` (`$4E`).** Both instructions compute `N` and
//!    `Z` from **`A - mem`** (8-bit unsigned subtraction, without changing `C`),
//!    NOT from `A & mem`, and issue a second read of `addr` before writing
//!    `mem | A` or `mem & !A` (`consensus` \[1]\[2]\[5]\[6]).
//! 3. **`MUL YA` (`$CF`).** Computes 16-bit unsigned `Y * A` into `Y` (high) and
//!    `A` (low), and sets `N` and `Z` from **`Y` (the high byte) only** — even
//!    when `Y == 0` and `A != 0`, `Z` is set to `1` (`consensus` \[1]\[2]\[5]).
//! 4. **`DIV YA, X` (`$9E`).** Sets `H = ((Y & $F) >= (X & $F))`,
//!    `V = (Y >= X)` (including `X == 0`), and `N`/`Z` from final `A` (quotient)
//!    only. When `Y < 2 * X`, `A = YA / X` and `Y = YA % X`. When `Y >= 2 * X`
//!    (including `X == 0`), hardware runs a 9-iteration restoring shift-subtract
//!    on the 17-bit register `ya` against `sub = X << 9` (equivalent closed form:
//!    `A = 255 - (YA - (X << 9)) / (256 - X)`,
//!    `Y = X + (YA - (X << 9)) % (256 - X)`), yielding `A = $FF, Y = $00, V = 1,
//!    H = 1` for `YA = $0000, X = $00` (`consensus` \[1]\[2]\[5],
//!    `Spc.Instructions.cpp:1158–1188`, `instructions.cpp:412–425`).
//! 5. **`DAA` (`$DF`) and `DAS` (`$BE`).** `DAA` adds `$60` and sets `C = 1` if
//!    `C == 1 || A > $99`, then adds `$06` if `H == 1 || (A & $0F) > 9` (using
//!    the post-`$60` `A`, which preserves the low nibble). `DAS` subtracts `$60`
//!    and clears `C = 0` if `C == 0 || A > $99`, then subtracts `$06` if
//!    `H == 0 || (A & $0F) > 9`. Both update `N` and `Z` from `A` and leave `H`
//!    and `V` unchanged (`consensus` \[1]\[2]\[5]).
//! 6. **`ADDW` (`$7A`) and `SUBW` (`$9A`).** `C`, `H`, and `V` reflect the
//!    high-byte (`Y`) addition/subtraction (with the carry/borrow out of the low
//!    byte `A`, ignoring the incoming `C` flag), `N` reflects bit 15, and `Z`
//!    reflects the full 16-bit result (`consensus` \[1]\[2]\[5]).
//! 7. **`INCW` (`$3A`) and `DECW` (`$1A`).** Write the updated low byte to
//!    `dp(d)` **before** reading the high byte from `dp(d + 1)`, so if `dp(d)` is
//!    an I/O register such as `$F2` (`DSPADDR`) or `$F1` (`CONTROL`), the low
//!    write takes effect before the high read (`consensus` \[1]\[2]).
//! 8. **`SLEEP` (`$EF`) and `STOP` (`$FF`).** Because no external interrupt line
//!    is connected on the SNES, either instruction halts SPC700 execution until
//!    system reset. However, the S-DSP is driven directly by the `24.576 MHz`
//!    resonator and keeps generating audio samples! Mesen2 (`Spc.Instructions.cpp:11–15,
//!    2182–2197`) exits `Spc::Run()` early on `SLEEP`/`STOP`, which stops ticking
//!    both timers and S-DSP; ares (`instructions.cpp:542–548,579–585`) loops
//!    `read(PC); idle();` so timers and S-DSP continue running. `TopEmu` MUST keep
//!    the S-DSP running during `SLEEP`/`STOP`; exact timer behaviour under `STOP`
//!    versus `SLEEP` is recorded in [U-1553].
//! 9. **`SingleStepTests` `spc700` vector gate (#873).** Stage 2 (`top-spc700`)
//!    validates every opcode against the pinned `SingleStepTests/spc700` JSON
//!    corpus \[7] (generated from `jsmoo`). Any cycle-level exception against
//!    Mesen2 (`BRK`/`DAA`/`DAS` cycle-2 dummy read vs idle, `[d]+Y` idle slot)
//!    is tracked explicitly in [U-1553] rather than patched silently.
//!
//! ## 2. Control page `$00F0–$00FF`
//!
//! 1. **`$00F0` (`TEST`) — `P` gate, RAM control, timer gate, and wait states.**
//!    Writes to `$00F0` always update underlying ARAM `$00F0` when RAM is
//!    writable, but update the internal `TEST` latches **only when `PSW.5` (`P`)
//!    is `0`** (`consensus` \[1]\[2]\[5]\[6], `Spc.cpp:288–304`, `io.cpp:90–103`).
//!    - **Bit 0 (`timersDisable`) and Bit 3 (`timersEnable`):** Power-on state is
//!      `timersDisable = 0`, `timersEnable = 1`. The effective Stage-1 clock fed
//!      to all three timers is `stage1 && timersEnable && !timersDisable`.
//!      Toggling bit 0 or bit 3 so this gated line transitions `1 -> 0`
//!      immediately clocks Stage-2 of any enabled timer (`consensus` \[1]\[2]\[5],
//!      `SpcTimer.h:16–32`, `timing.cpp:47–57`).
//!    - **Bit 1 (`ramWritable`):** Power-on `1`. When `0`, S-SMP writes do not
//!      modify ARAM (I/O register latches at `$00F0–$00FF` still update).
//!    - **Bit 2 (`ramDisable`):** Unimplemented in Mesen2 (`SpcTypes.h:69`);
//!      modeled in ares (`io.cpp:95`, `memory.cpp:3,9`) as blocking ARAM writes
//!      and returning `$5A` on ARAM reads (`$FF` on SNS-101 / 1CHIP mini-SNES)
//!      while leaving `$00F0–$00FF` I/O and IPL ROM readable. See [U-1552].
//!    - **Bits 7..6 (`internalWaitStates`) and Bits 5..4 (`externalWaitStates`):**
//!      Internal speed governs idle cycles, `$00F0–$00FF` I/O accesses, and
//!      `$FFC0–$FFFF` reads while `CONTROL.7 = 1` (IPL ROM); external speed
//!      governs all other ARAM accesses (`consensus` \[1]\[2]). Wait-state codes
//!      map to `2.048 MHz` input clocks as follows (`consensus` \[1]\[2]\[5]):
//!
//!      ```text
//!      Code   CPU bus cycle (input clocks)   Timer prescaler step   Hardware notes
//!      00     2  (1.024 MHz nominal)         2                      Normal default
//!      01     4  (512 kHz nominal)           4                      Half speed
//!      10     10 (glitch; nominal 8)         8                      Unstable; may deadlock silicon
//!      11     20 (glitch; nominal 16)        16                     Unstable; frequently hangs silicon
//!      ```
//!
//!      **Divergence on S-DSP step cadence under wait states:** On real hardware
//!      and in ares (`timing.cpp:19,23`, `dsp.cpp:187`), the S-DSP always steps
//!      once every `2` input clocks (`24` resonator ticks) regardless of `TEST`
//!      wait states (so a 4/10/20-clock S-SMP cycle advances S-DSP by 2/5/10
//!      steps). Mesen2 (`Spc.cpp:165–167`) advances `_dsp->Exec()` only once per
//!      S-SMP cycle regardless of wait state. `TopEmu` follows the true hardware
//!      divider (`1` S-DSP step per `2` input clocks; see [U-1552]).
//! 2. **`$00F1` (`CONTROL`) — timers, port clears, and IPL overlay.**
//!    Write-only (`$00` on read; writes through to ARAM `$00F1`):
//!    - **Bits 2..0 (`T2`, `T1`, `T0` enable):** Enabling a timer (`0 -> 1`
//!      transition only) immediately resets its 8-bit Stage-2 divider and 4-bit
//!      Stage-3 output counter to `0`, without resetting the free-running
//!      Stage-0/Stage-1 prescaler (`consensus` \[1]\[5]\[6], `SpcTimer.h:40–46`).
//!      *(Note: pinned `ares@f14ca405` `io.cpp:118` contains a negated-condition
//!      bug `!timer2.enable.raise(...)` on Timer 2; the hardware rule is identical
//!      for all three timers.)*
//!    - **Bit 4 (`PC10`):** Writing `1` clears the S-CPU→S-SMP input latches for
//!      ports 0 and 1 (`$00F4`/`$00F5`) to `$00`. Does **not** clear S-SMP→S-CPU
//!      output latches (`$2140`/`$2141`) (`consensus` \[1]\[2]\[5]\[6]).
//!    - **Bit 5 (`PC32`):** Writing `1` clears the S-CPU→S-SMP input latches for
//!      ports 2 and 3 (`$00F6`/`$00F7`) to `$00`. Does **not** clear S-SMP→S-CPU
//!      output latches (`$2142`/`$2143`).
//!    - **Bit 7 (`IPL`):** `1` (reset default) maps the 64-byte IPL ROM onto
//!      reads of `$FFC0–$FFFF`; `0` exposes underlying ARAM for reads. Writes to
//!      `$FFC0–$FFFF` always target underlying ARAM.
//! 3. **`$00F2` (`DSPADDR`) and `$00F3` (`DSPDATA`).**
//!    `$00F2` is a full 8-bit R/W latch (`0..=$FF`). Reading `$00F3` reads S-DSP
//!    register `DSPADDR & $7F` (`$80–$FF` mirror `$00–$7F`). Writing `$00F3`
//!    writes S-DSP register `DSPADDR` **only if `DSPADDR < $80`** (bit 7 clear);
//!    when bit 7 is set, the S-DSP ignores the write (`consensus` \[1]\[2]\[5]\[6],
//!    `Spc.cpp:236–242,319–325`, `io.cpp:30–35,134–140`). Writes to `$00F2/$00F3`
//!    still write through to underlying ARAM `$00F2/$00F3` when `ramWritable = 1`.
//! 4. **`$00F8–$00F9` (`AUXIO4`/`AUXIO5`).**
//!    Two internal 8-bit R/W storage latches (not wired to the S-CPU B-Bus).
//!    Writes also mirror into underlying ARAM `$00F8–$00F9` (`consensus` \[1]\[2]).
//!
//! ## 3. Timers (`T0`, `T1`, `T2`)
//!
//! 1. **Three-stage divider pipeline.** Each timer comprises (`consensus`
//!    \[1]\[2]\[5]\[6], `SpcTimer.h:1–95`, `timing.cpp:36–57`):
//!    - **Stage 0 & Stage 1 (free-running prescaler):** Driven continuously by
//!      `timerInc` (`2`/`4`/`8`/`16` input clocks per S-SMP cycle) regardless of
//!      `CONTROL` enable bits. Stage-0 wraps every `128` input clocks for `T0`/`T1`
//!      and every `16` input clocks for `T2`, toggling 1-bit `stage1` (`0 <-> 1`).
//!      The gated line `effective = stage1 && timersEnable && !timersDisable`
//!      therefore produces `1 -> 0` falling edges every `256` input clocks
//!      (`8,000 Hz` nominal / `8,010 Hz` at `32,040 Hz`) for `T0`/`T1`, and every
//!      `32` input clocks (`64,000 Hz` nominal / `64,080 Hz` at `32,040 Hz`) for
//!      `T2`.
//!    - **Stage 2 (8-bit target divider):** Increments modulo 256 on each `1 -> 0`
//!      falling edge of `effective` when that timer's `CONTROL` enable bit is `1`.
//!      When `++stage2 == target` (with `target == 0` acting as `256` because of
//!      8-bit wraparound), `stage2` resets to `0` and clocks Stage 3.
//!    - **Stage 3 (4-bit readable counter, `$FD–$FF`):** Increments modulo 16
//!      (`0..=15`) on each Stage-2 match. Upper 4 bits of `$FD–$FF` always read
//!      as `0`.
//! 2. **Live `TxTARGET` (`$FA–$FC`) modification.** Writing a new target never
//!    resets `stage2`. Because Stage-2 tests **equality** (`++stage2 == target`,
//!    not `>=`), lowering `target` to or below the current `stage2` forces
//!    `stage2` to count up through `$FF -> $00` before matching (`consensus`
//!    \[1]\[2]\[5]).
//! 3. **Read-clear at the timer edge (`$FD–$FF`).** Any S-SMP read of `$FD`,
//!    `$FE`, or `$FF` (including dummy reads emitted by store instructions!)
//!    returns `stage3 & $0F` and clears `stage3` to `0`. In both Mesen2
//!    (`Spc.cpp:225–257`) and ares (`memory.cpp:25–28`, `io.cpp:62–76`), bus-cycle
//!    timer stepping runs **before** the read samples and clears `stage3`: if a
//!    Stage-2 target match lands on the exact S-SMP bus cycle of the read, the
//!    read observes `old + 1 (mod 16)` and leaves `stage3 == 0` (`consensus`
//!    between Mesen2 and ares; sub-cycle hardware confirmation in [U-1554]).
//! 4. **Cold power-on vs soft reset.** Mesen2 (`SpcTimer.h:10,36–39`, citing
//!    blargg/anomie hardware notes \[5]) initializes all three `TnOUT` Stage-3
//!    counters to **`$0F`** on cold power-on and **`$00`** on soft reset. ares
//!    (`smp.cpp:42–44`) initializes them to `$00` on both. `TopEmu` adopts Mesen2's
//!    `$0F` cold / `$00` reset contract (`single-source (Mesen2)`, [U-1554]).
//!
//! ## 4. CPU ↔ APU Ports (`$2140–$2143` / `$00F4–$00F7`)
//!
//! 1. **Dual independent 4-byte latch banks.** Each of the four ports consists of
//!    **two separate 8-bit registers** — one written by the S-CPU (`$2140–$2143`)
//!    and read by the S-SMP (`$00F4–$00F7`), and one written by the S-SMP
//!    (`$00F4–$00F7`) and read by the S-CPU (`$2140–$2143`) (`consensus`
//!    \[1]\[2]\[5]\[6]).
//! 2. **Simultaneous writes from both sides.** Because the two directions target
//!    physically distinct latches, an S-CPU write to `$2140+n` and an S-SMP write
//!    to `$00F4+n` occurring at the same instant never collide or overwrite one
//!    another; each side's write lands cleanly in its own outbound latch
//!    (`consensus` \[1]\[2]).
//! 3. **Same-edge read/write semantics and synchronization contract.**
//!    - **Physical hardware hazard:** Because the S-CPU (`21.477 MHz` quartz) and
//!      S-SMP (`24.576 MHz` ceramic resonator) are asynchronous, reading a latch
//!      during the exact nanosecond transition of the opposite side's write strobe
//!      can observe a transient **bitwise OR** of old and new data on real silicon
//!      (`hw-measured` / documented in Fullsnes & `SNESdev` \[5]\[6]; commercial
//!      drivers guard against this by double-reading until two reads match).
//!    - **Mesen2 reference contract (`single-source (Mesen2)` \[1],
//!      `Spc.cpp:349–373`, `Spc.Instructions.cpp:34–42`):** On every S-CPU read of
//!      `$2140–$2143`, catch up S-SMP to the current master clock and return the
//!      committed `smp_to_cpu[addr & 3]`. On an S-CPU write to `$2140–$2143`,
//!      catch up S-SMP first, then compare the write's exact APU sub-cycle offset
//!      against the current `2`-clock (`2.048 MHz`) S-SMP cycle:
//!      - If the write lands in the **first half** (`<= 1` input clock into the
//!        current S-SMP cycle), `cpu_to_smp[addr & 3]` updates immediately and is
//!        visible on that S-SMP cycle.
//!      - If the write lands in the **second half** (`> 1` input clock), the new
//!        value stages in a pending buffer and commits at the end of the current
//!        S-SMP cycle, becoming visible on the **next** S-SMP cycle.
//!        Mesen2 documents that this half-cycle latching window is required at
//!        `32,040 Hz` for both *Kishin Douji Zenki* (which freezes without a delay)
//!        and *Kawasaki Superbike Challenge* (which freezes if every write is
//!        delayed a full cycle).
//!    - **ares comparison (`ares@f14ca405` \[2], `memory.cpp:16–24`,
//!      `io.cpp:38–52`):** Splits S-SMP reads of `$00F4–$00F7` into two
//!      half-waits (`wait(half)`, synchronize S-CPU and sample, `wait(half)`),
//!      while S-SMP writes synchronize after the full cycle wait.
//!    - **Conservative sync dependency table (Epic #651 architecture rule \[8]):**
//!      Before lookahead is proven under ADR-0008, the SNES composition synchronizes
//!      the S-CPU and APU domains conservatively at **every** port-visible effect:
//!      (a) S-CPU read of `$2140–$217F`, (b) S-CPU write to `$2140–$217F`,
//!      (c) B-Bus DMA or HDMA read/write targeting `$2140–$217F`, (d) S-SMP read of
//!      `$00F4–$00F7`, (e) S-SMP write to `$00F4–$00F7`, (f) S-SMP write to `$00F1`
//!      with bit 4 or bit 5 set (latch clear), and (g) hard/soft system reset
//!      (which clears all 8 port latches to `$00`, required by *Dezaemon* and
//!      *Ranma 1/2* \[1] `Spc.cpp:74–84`). Sub-cycle same-edge arbitration and
//!      hardware OR-glitch behaviour are tracked in [U-1551].
//!
//! ## 5. IPL ROM — public boot/upload protocol, overlay, readback, and open-IPL contract
//!
//! Per Epic #651 decisions D5 and D10 \[8], `TopEmu` **never** bundles or embeds
//! Nintendo/Sony's copyrighted 64-byte stock IPL ROM bytes. Instead, `TopEmu` ships
//! a clean-room open 64-byte IPL written solely from the public protocol below
//! (default for ordinary play) and supports an owner-supplied stock IPL dump
//! resolved by exact SHA-256 digest before machine construction. Both are distinct
//! boot identities; the open IPL remains excluded from Hardcore, Ranked, and
//! Verify claim tiers until explicitly qualified by the M-SNES ADR (#869).
//!
//! ### 5.1 Hardware overlay and readback semantics
//!
//! 1. **Overlay gating (`CONTROL.7`).** On power-on and reset, `CONTROL.7 = 1`
//!    maps the 64-byte IPL ROM onto S-SMP reads at `$FFC0–$FFFF` (including the
//!    reset vector at `$FFFE–$FFFF`, which points to `$FFC0`). Clearing
//!    `CONTROL.7 = 0` unmaps the ROM and exposes underlying ARAM `$FFC0–$FFFF`
//!    for reads (`consensus` \[1]\[2]\[5]\[6]).
//! 2. **Write-through.** S-SMP writes to `$FFC0–$FFFF` **always** write to
//!    underlying ARAM even when `CONTROL.7 = 1`; they never fault and never
//!    modify the IPL ROM (`consensus` \[1]\[2]\[5]\[6]). S-DSP BRR/echo reads of
//!    `$FFC0–$FFFF` always read underlying ARAM, never the IPL ROM.
//! 3. **Readback of mapped bytes.** Any S-SMP instruction reading `$FFC0–$FFFF`
//!    while `CONTROL.7 = 1` reads the active IPL image's bytes verbatim (using
//!    `TEST` internal wait-state timing). Software or fixtures that checksum or
//!    inspect `$FFC0–$FFFF` while `CONTROL.7 = 1` will therefore observe the
//!    open IPL bytes under the open boot identity and the stock IPL bytes under
//!    the stock boot identity (`consensus` \[1]\[2], see [U-1555]).
//!
//! ### 5.2 Public boot and upload protocol (from public `SNESdev` / Fullsnes docs \[5]\[6])
//!
//! The public protocol defines the complete observable state machine between
//! S-CPU (`$2140–$2143`) and S-SMP (`$00F4–$00F7`) starting at entry `$FFC0`
//! (with `P = 0`):
//!
//! 1. **Initialization (`$FFC0`).**
//!    - Set stack pointer `SP = $EF`.
//!    - Zero ARAM page 0 addresses `$0000` through `$00EF` (`$F0–$FF` untouched).
//!    - Write ready signature **`$AA`** to `$00F4` (visible at S-CPU `$2140`) and
//!      **`$BB`** to `$00F5` (visible at S-CPU `$2141`).
//! 2. **Initial kick (`$CC`).**
//!    - Poll `$00F4` until S-CPU writes **`$CC`** to `$2140`.
//!    - *(S-CPU prepares the first block header in `$2142–$2143` (16-bit target
//!      address, little-endian) and `$2141` (non-zero = upload data block, `$00`
//!      = jump/execute) before writing `$CC` to `$2140`.)*
//! 3. **Block header latch and echo.**
//!    - Read 16-bit destination/entry address from `$00F6–$00F7` (`$2142–$2143`)
//!      and store it at zero-page `$0000–$0001` (little-endian).
//!    - Read the mode byte from `$00F5` (`$2141`) and the trigger byte from
//!      `$00F4` (`$2140`), and echo the trigger byte back to `$00F4` (`$2140`).
//!    - If the mode byte (`$00F5`) is **`$00`**: transfer control immediately by
//!      jumping indirectly through `[$0000]` (leaving `$0000–$0001` equal to the
//!      entry address, `SP = $EF`, and `$00F4` holding the echoed trigger byte).
//!    - If the mode byte (`$00F5`) is **non-zero**: reset 8-bit transfer index
//!      `Y = $00` and enter the byte-upload loop.
//! 4. **Byte-upload loop (per byte `0..N-1`).**
//!    - Poll `$00F4` until S-CPU writes a byte matching the expected counter `Y`
//!      (first byte of every block uses index `$00`; wait while `$00F4 != Y` on
//!      entry to the block).
//!    - Read payload byte from `$00F5` (`$2141`), store it at ARAM address
//!      `([$0000] + Y)`, echo `Y` back to `$00F4` (`$2140`), and increment `Y`
//!      modulo 256.
//!    - Whenever `Y` wraps `$FF -> $00`, increment the high destination address
//!      byte at `$0001` (allowing arbitrary multi-page blocks up to 64 KiB).
//!    - After each byte, poll `$00F4` for the next host update:
//!      - While `$00F4` still equals the previous echoed counter (`Y - 1`), keep
//!        waiting.
//!      - When `$00F4 == Y`: receive the next byte in this block.
//!      - When S-CPU advances `$00F4` **past** `Y` (specifically, signed
//!        difference `port0.wrapping_sub(Y) as i8 > 0`, conventionally `prev + 2`
//!        or any non-zero skip ≥ `Y + 1` and ≤ `Y + 127`, never `0` if starting
//!        a fresh block immediately after a 256-byte wrap): exit the byte loop
//!        and return to Step 3 (block header latch) to either upload another
//!        block (`$2141 != 0`) or execute (`$2141 == 0`)!
//! 5. **Re-entry / warm restart.** Uploaded drivers commonly re-enable the IPL
//!    ROM (`CONTROL.7 = 1`), clear `P = 0` (and disable timers/mute DSP as
//!    needed), and jump to `$FFC0` to receive new audio data from the S-CPU
//!    without resetting the console.
//!
//! ### 5.3 Observable timing and open-IPL qualification checklist (D5)
//!
//! To serve as a drop-in clean-room replacement for ordinary play — and to define
//! the exact criteria required before ADR #869 could ever qualify an open IPL for
//! Hardcore/Ranked/Verify — `TopEmu`'s open IPL must satisfy all of the following
//! observable properties of the stock IPL (`consensus` \[5]\[6]):
//!
//! 1. **Footprint and reset vector:** Exactly 64 bytes mapped at `$FFC0–$FFFF`,
//!    with `$FFFE–$FFFF = $C0, $FF` (little-endian `$FFC0`).
//! 2. **Post-init RAM and register state:** `SP = $EF`; ARAM `$0000–$00EF` all
//!    `$00` after ready; `$0000–$0001` hold the 16-bit entry address at jump
//!    time; `CONTROL` (`$00F1`) is not modified by the IPL (so `CONTROL.7` stays
//!    `1` until the uploaded program clears it, and timers remain disabled).
//! 3. **Ready latency:** Must assert `$AA`/`$BB` on `$00F4`/`$00F5` within the
//!    stock IPL's observable warm-up window (~1,600–2,000 SPC cycles, ~1.6–2.0 ms
//!    after reset; the 240-byte zero-page clear loop accounts for ~1,680 cycles).
//! 4. **Protocol edge cases:** Must support (a) `$CC` initial trigger with
//!    immediate `$2141 = $00` execute (zero blocks uploaded), (b) arbitrary
//!    non-zero `$2141` values (not just `$01`), (c) blocks crossing 256-byte
//!    boundaries (incrementing `$0001`), (d) multi-block chains terminated by
//!    `prev + 2` (or any positive delta `1..=127` in `$2140`), (e) direct
//!    zero-page/I/O uploads (e.g. targeting `$00F2` to write DSP registers
//!    directly), and (f) warm restart via `CONTROL.7 = 1`, `CLRP`, `JMP $FFC0`.
//! 5. **Non-qualifying differences (why stock IPL remains a separate identity):**
//!    - **Byte-exact readback:** Any game or test that reads or checksums
//!      `$FFC0–$FFFF` with `CONTROL.7 = 1` distinguishes the open IPL from stock.
//!    - **Internal mid-ROM entry points:** A few commercial drivers reportedly
//!      jump directly to internal stock IPL entry addresses (such as the post-
//!      zero-page-clear `$AA/$BB` handshake offset) rather than `$FFC0`. Because
//!      clean-room code has independent instruction layout, internal offsets are
//!      not guaranteed to match stock without explicit research (see [U-1555]).
//!    - **Cycle-exact polling jitter:** Exact cycle count per transferred byte
//!      may differ slightly from stock; timing-sensitive S-CPU upload loops that
//!      omit `$2140` echo polling are tracked in [U-1555].
//!
//! ## 6. APU clock rate analysis and board-row recommendation
//!
//! Unlike the S-CPU/PPU master clock (locked to a precision quartz crystal for
//! NTSC/PAL color subcarrier accuracy), the SNES APU is clocked by a low-cost
//! 3-pin **ceramic resonator** (`X2`, nominally `24.576 MHz`, typical ±0.5%
//! factory tolerance plus positive thermal drift during warm-up). Three candidate
//! clock models exist in documentation and measurements:
//!
//! ```text
//! Model / source                    Resonator (Hz)   S-SMP bus (Hz)  S-DSP sample (Hz)  Evidence / confidence
//! Nominal datasheet / MAME          24,576,000       1,024,000       32,000.0           official (nominal part spec)
//! Reference emulators (Mesen2 UI,   24,606,720       1,025,280       32,040.0           consensus (Mesen2 UI, ares,
//!   ares, bsnes v115)                                                                     bsnes v115)
//! Community hw survey (smpspeed):                                                       hw-measured \[6]\[9]
//!   - 1CHIP NTSC (cold -> warm)     ~24,603,648..    ~1,025,152..    ~32,036 -> 32,043
//!   - 1/1/1 SFC (cold -> warm)      ~24,637,440..    ~1,026,560..    ~32,080 -> 32,090
//!   - PAL 1CHIP (cold -> warm)      ~24,639,744..    ~1,026,656..    ~32,083 -> 32,091
//!   - 2/1/3 SFC (cold -> warm)      ~24,688,896..    ~1,028,704..    ~32,147 -> 32,152
//!   - Crowdsourced warm range       ~24,549,120..    ~1,022,880..    31,965 .. 32,182
//!   - Crowdsourced warm mean        ~24,634,368      ~1,026,432      ~32,076
//! ```
//!
//! **Recommendation for named board rows (Epic #651 D4 \[8]):**
//!
//! 1. **Default board-row APU clock:** Adopt **`24,606,720 Hz`** resonator
//!    (**`1,025,280 Hz`** S-SMP normal bus cycle, **`2,050,560 Hz`** S-SMP input
//!    clock, **`32,040 Hz`** S-DSP sample rate).
//!    - **Confidence:** `consensus` across all three accuracy-focused SNES
//!      emulators (Mesen2 shipped UI default `SpcClockSpeedAdjustment = +40` in
//!      `UI/Config/SnesConfig.cs:62`, `ares@f14ca405` `system.hpp:39`, and
//!      `bsnes v115` \[3]) and well inside the `hw-measured` real-console
//!      distribution (`31,965–32,182 Hz`, matching warmed-up 1CHIP specimens
//!      ~32,043 Hz and satisfying Mesen2's boot-timing regressions for *Kishin
//!      Douji Zenki* and *Kawasaki Superbike Challenge*).
//!    - **Exact rational audio conversion:** `32,040 / 48,000 = 267 / 400`
//!      (small integer denominator `400`; `12,816 / 25` APU master ticks per
//!      canonical `48,000 Hz` frame — zero floating-point arithmetic!).
//! 2. **Additional named board-row profiles (configuration, never enhancement):**
//!    Include an explicit **`nominal-32000`** (`24,576,000 Hz`, `32,000 Hz`
//!    exact `2/3` ratio, matching nominal resonator spec and MAME) and optionally
//!    a **`warm-32076`** (`24,634,368 Hz`, `32,076 Hz` community mean) as named
//!    board configurations once #865 defines the board table. Because the APU
//!    clock is part of the board row identity (D4), every run, movie, netplay
//!    session, and savestate locks an exact integer resonator frequency with zero
//!    dynamic drift. Specimen variance and thermal drift remain documented in
//!    [U-1550].
//!
//! ## 7. Reference emulator divergence summary
//!
//! Where accurate emulators disagree, pinned **Mesen2** (`20ba206c`) is the
//! contract (`single-source (Mesen2)`) per `docs/process/CLEAN-ROOM.md`, except
//! where Mesen2 has a clear hardware-violating defect documented below (S-DSP
//! halted during `SLEEP`/`STOP`, S-DSP stepping once per SMP cycle under `TEST`
//! wait states):
//!
//! ```text
//! Area                     Mesen2 (20ba206c)               ares (f14ca405)                  bsnes v115 / MAME / snes9x
//! Default APU sample rate  32,040 Hz UI (32,000 C++ def)   32,040 Hz (32040 * 768)          bsnes: 32,040; MAME: 32,000
//! Cold power-on SP / PSW   SP=$FF, PSW=$00                 SP=$EF, PSW=$02 (Z=1)            bsnes: SP=$EF, PSW=$02
//! Cold power-on TnOUT      $0F (soft reset: $00)           $00 (power-on and reset)         anomie/blargg: $0F pwr / $00 rst
//! $00F0 TEST bit 2         Unimplemented (ignored)         ramDisable ($5A; $FF on 1CHIP)   bsnes: ramDisable; MAME: partial
//! $00F0 wait -> DSP steps  1 DSP step / SMP cycle          1 DSP step / 2 input clocks      bsnes: 1 DSP step / 2 input clks
//! $00F1 CONTROL T2 enable  0->1 resets stage2 & stage3     Bug: inverted !raise() check     bsnes: 0->1 resets all 3 timers
//! CPU->SMP port latency    Half-cycle window (<=1 / >1)    Split half-wait on $F4-$F7 read  bsnes: split half-wait; snes9x: BB
//! BRK / DAA / DAS cyc 2    Idle()                          read(PC) dummy read              SingleStepTests: see U-1553
//! [d]+Y read idle slot     After ptr fetch (with case3 gap)Before ptr fetch                 SingleStepTests: see U-1553
//! SLEEP / STOP             Exits Run() (freezes DSP/tmrs)  Loops read(PC)+idle (DSP runs)   Hardware: DSP keeps running
//! ```
//!
//! *(Black-box note: snes9x is excluded from the behavioural contract per D1; its
//! high-level sync shortcuts and compatibility tweaks are never adopted.)*
//!
//! ## 8. Fixture list (Stage 2 verification plan for #873 and #887)
//!
//! Implementation cuts (`#873` `top-spc700` core, `#887` APU composition & open
//! IPL) must ship and pass all of the following project-authored fixtures:
//!
//! 1. **`sst-spc700-all-opcodes` (#873):** Runs the full pinned
//!    `SingleStepTests/spc700` JSON vector suite (all 256 opcodes, initial/final
//!    registers, memory, and cycle-by-cycle bus logs). Expected result: 100% pass
//!    (any intentional divergence vs Mesen2 logged as an explicit, documented
//!    per-corpus exception referencing [U-1553]).
//! 2. **`smp-timer-read-clear-at-edge` (#873):** Enables Timer 2 (`CONTROL.2 = 1`)
//!    with `T2TARGET = 1` (`64 kHz`, 16 normal bus cycles per Stage-3 increment)
//!    and schedules a loop of exact-cycle reads of `$00FF` landing at `edge - 1`,
//!    `edge`, and `edge + 1`, plus a dummy-read clear via `MOV $FF, A` vs
//!    non-clearing `MOV (X)+, A` (`X = $FF`) and `MOV $FF, $00`. Expected result:
//!    read at `edge - 1` returns `0` and leaves `1` on the next cycle; read at
//!    exact `edge` returns `1` and leaves `0`; `MOV $FF, A` clears `$FF` via its
//!    dummy read whereas `MOV (X)+, A` and `MOV $FF, $00` leave `$FF` uncleared.
//! 3. **`smp-timer-test-gate-and-target-wrap` (#873):** Toggles `TEST` (`$00F0`)
//!    bit 0 and bit 3 while Stage-1 is high vs low (with `P = 0` vs `P = 1`), and
//!    lowers `T2TARGET` below current `stage2`. Expected result: toggling bit 0/3
//!    with `P = 0` while Stage-1 is high immediately clocks Stage-2; writes with
//!    `P = 1` are ignored; lowering `T2TARGET` below `stage2` delays the next
//!    Stage-3 increment by `256 - stage2 + new_target` Stage-1 falling edges.
//! 4. **`smp-port-simultaneous-write-and-edge-read` (#887):** Drives concurrent
//!    writes from S-CPU (`$2140–$2143`) and S-SMP (`$00F4–$00F7`) at identical
//!    aligned timestamps, sweeps S-CPU writes across the first half (`<= 1` input
//!    clock) vs second half (`> 1` input clock) of an S-SMP `$00F4` read cycle,
//!    and tests `$00F1` `PC10`/`PC32` clear bits. Expected result: simultaneous
//!    opposite-direction writes never corrupt each other; `$00F1` clears only
//!    `cpu_to_smp` latches (leaving `smp_to_cpu` intact); first-half S-CPU writes
//!    are observed on the current S-SMP cycle while second-half writes become
//!    visible on the next cycle.
//! 5. **`smp-ipl-upload-multiblock-and-restart` (#887):** Boots the open IPL from
//!    reset, verifies `SP = $EF`, zero-page `$00–$EF == $00`, and `$AA`/`$BB`
//!    handshake within expected cycle bounds, uploads two multi-page blocks
//!    (crossing a 256-byte boundary to test `$0001` increment, separated by a
//!    `+2` counter jump, using non-`$01` mode bytes), executes via `$2141 = $00`,
//!    verifies `$0000–$0001` hold the entry vector, then re-enables `CONTROL.7 = 1`,
//!    clears `P`, jumps to `$FFC0`, and completes a second upload cleanly.
//! 6. **`smp-ipl-overlay-write-through-and-readback` (#887):** With `CONTROL.7 = 1`,
//!    writes known sentinel bytes to `$FFC0–$FFFF`, reads `$FFC0–$FFFF` back
//!    (verifying active IPL image bytes and reset vector `$FFC0` at `$FFFE–$FFFF`),
//!    clears `CONTROL.7 = 0`, and reads `$FFC0–$FFFF` again (verifying the
//!    written sentinel bytes survived in underlying ARAM). Also verifies S-DSP
//!    BRR reads from `$FFC0–$FFFF` always see ARAM regardless of `CONTROL.7`.
//!
//! # Known unknowns
//!
//! - [U-1550] — SNES APU ceramic resonator frequency dispersion and thermal drift across board revisions.
//! - [U-1551] — S-CPU (`$2140–$2143`) ↔ S-SMP (`$00F4–$00F7`) same-edge race, latch window, and `$F1` clear collision.
//! - [U-1552] — S-SMP `TEST` (`$00F0`) bit 2 (`ramDisable`), unstable wait-state codes 2/3, and DSP cadence under waits.
//! - [U-1553] — SPC700 opcode bus-cycle divergences (`BRK`/`DAA`/`DAS`, `[d]+Y`, `SLEEP`/`STOP`) vs `SingleStepTests`.
//! - [U-1554] — S-SMP timer cold power-on `$0F` vs `$00` and sub-cycle `$FD–$FF` read-clear arbitration.
//! - [U-1555] — Open-IPL qualification boundaries (byte readback, internal mid-ROM entry points, unpolled upload timing).
//! - [U-1556] — Cold power-on ARAM and S-DSP register contents (`$6C` readback vs internal `$E0` reset latch).
//!
//! # References
//!
//! 1. `SourMesen` (`Mesen2`), [Mesen2 at 20ba206cef5b](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb)
//!    (SNES reference authority): `Core/SNES/Spc.h:1–402`,
//!    `Core/SNES/SpcTypes.h:1–86`, `Core/SNES/SpcTimer.h:1–105`,
//!    `Core/SNES/Spc.cpp:1–652`, `Core/SNES/Spc.Instructions.cpp:1–2197`,
//!    `Core/SNES/RegisterHandlerB.cpp:29–30,63–64`,
//!    `Core/SNES/SnesConsole.cpp:180–210`,
//!    `Core/Shared/SettingTypes.h:594`, `UI/Config/SnesConfig.cs:62`.
//! 2. ares contributors, [ares at f14ca4059b78](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558):
//!    `ares/component/processor/spc700/spc700.hpp:1–165`, `spc700.cpp:1–62`,
//!    `memory.cpp:1–19`, `algorithms.cpp:1–130`, `instruction.cpp:1–266`,
//!    `instructions.cpp:1–590`; `ares/sfc/smp/smp.hpp:1–113`, `smp.cpp:1–48`,
//!    `memory.cpp:1–41`, `io.cpp:1–182`, `timing.cpp:1–58`;
//!    `ares/sfc/cpu/io.cpp:7,98`; `ares/sfc/system/system.hpp:20,39`.
//! 3. Near / byuu, `bsnes v115` ([bsnes-emu/bsnes](https://github.com/bsnes-emu/bsnes)):
//!    S-SMP `32,040 Hz` APU clock (`32040 * 768`), `TEST` wait-state and
//!    `ramDisable` model, and SPC700 bus-cycle schedule (lineage shared with \[2]).
//! 4. MAME contributors, [MAME](https://github.com/mamedev/mame):
//!    `src/devices/cpu/spc700/spc700.cpp` and `src/devices/sound/s_dsp.cpp`
//!    (nominal `24,576,000 Hz` / `32,000 Hz` SNES APU clock model).
//! 5. Anomie (Brad Martin) & Shay Green (`blargg`), *Anomie's S-SMP / SPC700
//!    Reference* and *S-DSP Reference* (hardware-measured timer stages, `TEST`
//!    register, `DIV` overflow, IPL protocol, and port behaviour; archived on
//!    [SNESdev Wiki](https://snes.nesdev.org/wiki/S-SMP) and
//!    [SNESLab](https://sneslab.net/wiki/S-SMP)).
//! 6. Martin Korth (`nocash`), [Fullsnes — SNES Specifications](https://problemkaputt.de/fullsnes.htm)
//!    (S-SMP memory map, I/O ports `$00F0–$00FF`, `$2140–$217F` B-Bus mirrors,
//!    IPL public boot protocol, and hardware port race notes).
//! 7. Tom Harte & `raddad772`, [SingleStepTests/spc700](https://github.com/SingleStepTests/spc700)
//!    (cycle-by-cycle SPC700 bus-trace verification vectors, pinned under #698).
//! 8. Tower of Power, [Epic #651](https://github.com/Tower-of-Power/topemu/issues/651)
//!    (binding decisions D1–D12), [Issue #852](https://github.com/Tower-of-Power/topemu/issues/852),
//!    [CLEAN-ROOM.md][clean-room], [ADR-0002][adr0002], [ADR-0005][adr0005], and
//!    [ADR-0013][adr0013].
//! 9. `lidnariq`, `UnDisbeliever`, `dwangoAC` & NESdev/SNESdev contributors,
//!    `smpspeed.sfc` crowdsourced real-console SNES APU frequency and thermal-drift
//!    measurements (`31,965–32,182 Hz` range, ~`32,076 Hz` warm average, 2023–2025).
//!
//! **Clean-room provenance (Stage 1 research, #852):** Authored by `gemini-4-neon`
//! after reading the cited Mesen2, ares, and public hardware references above. No
//! reference source code, emulator-only identifiers, or stock IPL ROM bytes were
//! copied. Per `docs/process/CLEAN-ROOM.md`, the Stage 1 author (`gemini-4-neon`)
//! may **NOT** implement `#873` (`top-spc700`), `#885` (`top-sdsp`), or `#887`
//! (SNES APU composition and open IPL).
//!
//! [adr0002]: ../../../docs/adr/0002-timebase-and-scheduling.md
//! [adr0005]: ../../../docs/adr/0005-presentation-enhancement-integrity.md
//! [adr0013]: ../../../docs/adr/0013-debugger-stop-and-replay.md
//! [clean-room]: ../../../docs/process/CLEAN-ROOM.md
//! [U-1550]: ../../../docs/unknowns/U-1550-snes-apu-ceramic-resonator-rate-and-drift.md
//! [U-1551]: ../../../docs/unknowns/U-1551-snes-smp-cpu-port-same-edge-race-and-latch-window.md
//! [U-1552]: ../../../docs/unknowns/U-1552-snes-smp-test-register-ram-disable-and-wait-glitch.md
//! [U-1553]: ../../../docs/unknowns/U-1553-snes-smp-opcode-bus-cycle-divergences.md
//! [U-1554]: ../../../docs/unknowns/U-1554-snes-smp-timer-power-on-and-edge-read-clear.md
//! [U-1555]: ../../../docs/unknowns/U-1555-snes-smp-open-ipl-readback-and-entry-points.md
//! [U-1556]: ../../../docs/unknowns/U-1556-snes-smp-aram-power-on-and-dsp-cold-regs.md
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod alu;
mod cpu;
mod decode;
pub mod disassemble;
mod smp;

pub use cpu::{Access, Bus, Cpu, Cycle, CycleRole, Halt, Registers};
pub use smp::{Aram, DspPort, RamDisable, Smp, SmpState, Timing};

#[cfg(test)]
mod tests;
