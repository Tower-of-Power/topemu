// SPDX-License-Identifier: MPL-2.0
//! WDC W65C816S — 16-bit 65xx microprocessor core (Ricoh 5A22 S-CPU and Nintendo SA-1).
//!
//! # Used in
//!
//! - **Super Nintendo Entertainment System / Super Famicom** (NTSC-U, NTSC-J,
//!   PAL) as the core inside the **Ricoh 5A22** (`S-CPU`, `S-CPU-A`,
//!   `S-CPU-B`) and the integrated 1-CHIP **S-CPUN A** (`RF5A122`) (`official`
//!   \[1]\[7], `consensus` \[2]\[3]\[4]\[5]).
//! - **Nintendo SA-1** (`RF5A123`) cartridge coprocessor, running the same
//!   65C816 ISA at `10.74 MHz` with SA-1-specific vector overrides and bus
//!   wait logic (detailed in the SA-1 specification, #904) (`consensus`
//!   \[2]\[3]).
//!
//! This crate specifies and implements the standalone **65C816 CPU core**
//! (architectural registers, flags, emulation/native modes, all 256 opcodes,
//! all addressing modes, cycle-by-cycle bus protocol, ALU/BCD arithmetic,
//! `WAI`/`STP`, and interrupt entry sequences). Everything surrounding the
//! core on the SNES motherboard — 5A22 address-region wait states, `MEMSEL`,
//! WRAM refresh, DMA/HDMA, H/V timers, multiply/divide ALU, auto-joypad, and
//! external open bus — belongs to `top-core::snes::board`.
//!
//! # Overview
//!
//! The WDC W65C816S is an 8/16-bit CMOS extension of the 65C02 with a 24-bit
//! linear address space (`16 MiB`, bank `A23..A16` plus 16-bit offset
//! `A15..A0`), an 8-bit external data bus (`D7..D0`), little-endian 16-bit
//! and 24-bit operands, and one bus or internal operation per CPU clock cycle
//! (`official` \[1], `consensus` \[2]\[3]\[4]\[5]). There is no separate I/O
//! space.
//!
//! **Operating modes.** At power-on and hardware reset, the processor starts
//! in **Emulation mode (`E = 1`)**, which emulates a 65C02 with 8-bit
//! accumulator (`M = 1`), 8-bit index registers (`X = 1`, with `XH = YH = 0`),
//! and stack pointer confined to page 1 (`$0100–$01FF`). Clearing the carry
//! and executing `XCE` enters **Native mode (`E = 0`)**, unlocking a 16-bit
//! stack pointer in bank `$00`, independent 8/16-bit accumulator/memory
//! width (`M` flag) and 8/16-bit index width (`X` flag), 24-bit addressing,
//! and native interrupt vectors (`official` \[1], `consensus` \[2]\[3]).
//!
//! **Clocking and bus ownership.** `top-w65c816` is `#![no_std]` with zero
//! floating-point arithmetic and never counts master clock ticks itself. Every
//! CPU cycle proposes a typed bus operation distinguishing **valid-address**,
//! **dummy**, and **internal** cycles (§8). On the Ricoh 5A22, the board
//! assigns `6` master clocks to internal cycles (`VDA = 0, VPA = 0`) and `6`,
//! `8`, or `12` master clocks to valid/dummy memory accesses by address
//! region (`official` \[1]\[7], `consensus` \[2]\[3]).
//!
//! **Evidence tags.** Confidence levels follow `docs/process/CLEAN-ROOM.md`
//! \[10]: `hw-measured` (measured on real W65C816S silicon or SNES hardware),
//! `official` (WDC W65C816S datasheet \[1] or Nintendo manual \[7]),
//! `consensus` (at least two independent accurate emulators agree — Mesen2
//! \[2], ares \[3], bsnes v115 \[4], MAME \[5]), `single-source (<name>)`,
//! and `unknown` ([U-1500]..[U-1503]).
//!
//! **Cycle notation used in §1–§7:**
//!
//! ```text
//! Token       VDA VPA VPB RWB  Meaning
//! F[K:PC]     1   1   1   1    Opcode fetch at K:PC; PC increments (mod 65536)
//! O[K:PC]     0   1   1   1    Operand fetch at K:PC; PC increments (mod 65536)
//! R[addr]     1   0   1   1    Valid data read from 24-bit address
//! W[addr]     1   0   1   0    Valid data write to 24-bit address
//! V[vec]      1   0   0   1    Vector pull from bank $00 (VPB active low)
//! D[addr]     0/1 1/0 1   1    Dummy read (result discarded; bus speed of addr still paid)
//! DW[addr]    0   0   1   0    Dummy write (unmodified byte in E=1 8-bit RMW; U-1500)
//! I           0   0   1   1    Internal operation (no memory strobe; 6 master clocks on 5A22)
//! IQ          *   *   1   1    Internal cycle I, or D[K:PC] when an interrupt is pending (§6)
//! ```
//!
//! # Register / port map
//!
//! ## 1. Architectural registers
//!
//! ```text
//! Reg     Width   Reset / Power-on   Notes
//! C (B:A) 16      A=undef (0), B=0   16-bit accumulator. When M=1, 8-bit ops touch A (low byte)
//!                                    only and preserve B (high byte). XBA swaps B and A.
//! X       16      $00xx (0)          Index X. Setting X=1 immediately forces XH = $00.
//! Y       16      $00xx (0)          Index Y. Setting X=1 immediately forces YH = $00.
//! S       16      $01xx ($01FF)      Stack pointer (always bank $00). E=1 forces SH = $01.
//! D       16      $0000              Direct-page base register (always bank $00).
//! PC      16      [$00:FFFC..FFFD]   Program counter offset; wraps at 16 bits inside bank K.
//! K (PBR) 8       $00                Program Bank Register (A23..A16 for F/O fetches).
//! B (DBR) 8       $00                Data Bank Register (A23..A16 for 16-bit data accesses).
//! P       8       xx11_010x ($34)    Processor status flags (see bit table below).
//! E       1       1 (Emulation)      Hidden emulation-mode flag; exchanged with C via XCE.
//! ```
//!
//! **Processor status register `P`** (`official` \[1], `consensus` \[2]\[3]\[4]\[5]):
//!
//! ```text
//! Bit   7   6   5   4   3   2   1   0
//! E=0   N   V   M   X   D   I   Z   C    Native mode
//! E=1   N   V   1   B   D   I   Z   C    Emulation mode (bits 5 and 4 forced 1 in live P)
//!
//! N = Negative (bit 7 in 8-bit mode, bit 15 in 16-bit mode)
//! V = Signed overflow
//! M = Accumulator/memory width (0 = 16-bit, 1 = 8-bit; forced 1 when E=1)
//! X = Index register width     (0 = 16-bit, 1 = 8-bit; forced 1 when E=1)
//! B = Break indicator in stacked P when E=1 (1 for BRK/COP/PHP, 0 for IRQ/NMI/ABORT; U-1501)
//! D = Decimal (BCD) mode for ADC and SBC (cleared on interrupt/reset)
//! I = Maskable IRQ disable (set on interrupt/reset)
//! Z = Zero
//! C = Carry / not-borrow
//! ```
//!
//! **Width-transition invariants** (`official` \[1], `consensus` \[2]\[3]):
//! - Setting `X = 1` (via `SEP`, `PLP`, `RTI`, `XCE`, or reset) immediately
//!   zeroes the high bytes of `X` and `Y` (`X &= $00FF`, `Y &= $00FF`).
//! - Setting `M = 1` does **not** clear the high byte `B` of the accumulator
//!   `C`; `B` remains intact and accessible via `XBA`, `TCD`, `TCS`, `TDC`,
//!   `TSC`, and upon returning to `M = 0`.
//! - Entering Emulation mode (`XCE` with `C = 1`) forces `M = 1`, `X = 1`,
//!   `XH = 0`, `YH = 0`, and `SH = $01`.
//! - While `E = 1`, `REP`, `SEP`, `PLP`, and `RTI` cannot clear `M` or `X`
//!   (bits 5 and 4 remain `1`).
//!
//! ## 2. Hardware signals / pins
//!
//! ```text
//! Signal   Dir   Active   Purpose
//! A23..A0  out   —        24-bit byte address (bank A23..A16 + offset A15..A0)
//! D7..D0   I/O   —        8-bit bidirectional data bus
//! RWB      out   1=R,0=W  Read/Write direction
//! VDA      out   high     Valid Data Address
//! VPA      out   high     Valid Program Address
//! VPB      out   low      Vector Pull (0 during vector address reads)
//! MLB      out   low      Memory Lock (0 during read-modify-write sequences)
//! E        out   high     Emulation mode status
//! MX       out   high     Multiplexed M (phi2) / X (phi1) register-width status
//! RDY      in    high     Low halts CPU cycles (also pulled low internally by WAI)
//! IRQB     in    low      Level-sensitive maskable interrupt request
//! NMIB     in    low      Falling-edge-triggered non-maskable interrupt request
//! ABORTB   in    low      Edge-sensitive instruction abort (tied high on stock SNES 5A22)
//! RESB     in    low      Hardware reset
//! ```
//!
//! ## 3. Interrupt vector map (always bank `$00`)
//!
//! ```text
//! Source   Native (E=0)   Emulation (E=1)   Notes
//! COP      $00:FFE4–FFE5  $00:FFF4–FFF5     Software coprocessor trap ($02)
//! BRK      $00:FFE6–FFE7  $00:FFFE–FFFF     Emulation BRK shares IRQ vector (B=1 in stacked P)
//! ABORT    $00:FFE8–FFE9  $00:FFF8–FFF9     Hardware abort (unused on stock 5A22; U-1501)
//! NMI      $00:FFEA–FFEB  $00:FFFA–FFFB     Non-maskable interrupt (VBlank on SNES)
//! RES      —              $00:FFFC–FFFD     Reset always forces E=1 before pulling vector
//! IRQ      $00:FFEE–FFEF  $00:FFFE–FFFF     Maskable interrupt (B=0 in stacked P when E=1)
//! ```
//!
//! Vectors are always read from bank `$00` (low byte first, high byte second),
//! with `K` set to `$00` on entry (`official` \[1], `consensus` \[2]\[3]\[4]\[5]).
//!
//! # Behaviour and quirks
//!
//! ## 1. Addressing modes, extra-cycle rules, and wrapping
//!
//! The table lists addressing forms separately by operand width and index
//! register (`official` \[1], `consensus` \[2]\[3]\[4]\[5]). Every cycle
//! formula below uses these modifier booleans (`0` or `1`):
//!
//! - `dl`: `1` if `(D & $00FF) != 0` (direct-page low byte non-zero), else `0`.
//! - `m`: `1` if `M == 0` (16-bit accumulator/memory), else `0`.
//! - `x`: `1` if `X == 0` (16-bit index registers), else `0`.
//! - `p`: `1` if indexed read crosses a 256-byte page boundary
//!   (`(base & $FF00) != ((base + idx) & $FF00)`) **or** `X == 0`; else `0`.
//! - `t`: `1` if conditional branch is taken, else `0`.
//! - `ep`: `1` if conditional/unconditional short branch is taken **and**
//!   `E == 1` **and** `(PC_after_operand & $FF00) != (target & $FF00)`; else `0`.
//!
//! ```text
//! Mode        Syntax     OpB  Extra cycles & bus-address wrapping rules
//! Imp         —          0    No operand; 2-cycle implied ops use IQ (§6).
//! Acc         A          0    No operand; 2-cycle accumulator RMW uses IQ (§6).
//! Imm8        #const8    1    1 operand fetch O[K:PC] (REP/SEP/BRK/COP/WDM).
//! ImmM        #const     1+m  1 operand fetch if M=1, 2 if M=0.
//! ImmX        #const     1+x  1 operand fetch if X=1, 2 if X=0.
//! Imm16       #const16   2    Always 2 operand fetches (PEA).
//! Dir         d          1    +dl I. Bank $00: if E=1 && DL=0 wraps within page D&$FF00;
//!                             else wraps at 16-bit (D+d)&$FFFF. 16-bit read/write wraps bank $00.
//! Dir,X       d,X        1    +dl I, +1 I (index add). Same bank-$00 wrap rule as Dir.
//! Dir,Y       d,Y        1    +dl I, +1 I (index add). Same bank-$00 wrap rule as Dir.
//! (Dir)       (d)        1    +dl I. Ptr read in bank $00 (Dir wrap); target in bank DBR
//!                             (16-bit target+1 crosses bank into DBR+1; 24-bit wrap).
//! (Dir,X)     (d,X)      1    +dl I, +1 I. Ptr in bank $00; QUIRK: when E=1 && DL!=0, ptr high
//!                             byte wraps within the page of (D+d+X) (consensus [2][3], U-1502).
//!                             Target in bank DBR (24-bit wrap).
//! (Dir),Y     (d),Y      1    +dl I, +p I (reads) or +1 I always (STA). Ptr in bank $00 (Dir
//!                             wrap); effective addr = ((DBR<<16)|ptr) + Y (24-bit wrap).
//! [Dir]       [d]        1    +dl I. 3-byte ptr in bank $00 NEVER page-wraps in E=1 (always
//!                             16-bit wrap (D+d+0/1/2)&$FFFF). Target is full 24-bit (24-bit wrap).
//! [Dir],Y     [d],Y      1    +dl I. Same 3-byte ptr as [Dir]; effective = (ptr24 + Y)&$FFFFFF.
//!                             NO page-crossing cycle!
//! Abs         a          2    Effective = (DBR<<16)|a. 16-bit access crosses bank (24-bit wrap).
//! Abs,X       a,X        2    Effective = ((DBR<<16)|a) + X (24-bit wrap).
//!                             Reads: +p I (extra cycle if X=0 or page crossed).
//!                             Writes (STA/STZ) & RMW: ALWAYS +1 I.
//! Abs,Y       a,Y        2    Effective = ((DBR<<16)|a) + Y (24-bit wrap).
//!                             Reads: +p I. Write (STA): ALWAYS +1 I.
//! AbsLong     al         3    Effective = al (24-bit wrap).
//! AbsLong,X   al,X       3    Effective = (al + X) & $FFFFFF. NO page-crossing cycle!
//! StkRel      d,S        1    +1 I. Effective = (S + d) & $FFFF in bank $00 (NEVER page-1 wrap!).
//!                             16-bit access wraps bank $00 in ares (U-1502 Mesen2 divergence).
//! (StkRel),Y  (d,S),Y    1    +1 I, ptr read in bank $00 (16-bit wrap), +1 I, effective =
//!                             ((DBR<<16)|ptr) + Y (24-bit wrap). NO page-crossing cycle!
//! Rel         rel8       1    +t I (taken), +ep I (taken + E=1 + page cross). Target wraps 16-bit
//!                             inside bank K. Native mode (E=0) NEVER pays page-cross cycle!
//! RelLong     rel16      2    Always +1 I (4 cycles total for BRL, 6 for PER). No page penalty.
//! AbsInd      (a)        2    JMP ($xxxx): 2-byte ptr read from bank $00 (16-bit wrap; NO NMOS
//!                             page-wrap bug!). Jumps within current bank K.
//! AbsIndLng   [a]        2    JML [$xxxx]: 3-byte ptr read from bank $00 (16-bit wrap). Loads K:PC.
//! AbsIdxXInd  (a,X)      2    JMP/JSR ($xxxx,X): +1 I; 2-byte ptr read from bank K (16-bit wrap).
//! BlkMov      src,dst    2    Operand byte 1 = dst bank (loaded into DBR), byte 2 = src bank.
//!                             7 cycles per byte transferred; 2 trailing I cycles per iteration.
//! ```
//!
//! **Key wrapping distinctions** (`official` \[1], `consensus` \[2]\[3]):
//! 1. **Program fetches (`F`, `O`)** and **`JMP/JSR (a,X)`** pointer reads
//!    wrap at 16 bits inside bank `K` (`K:$FFFF + 1 -> K:$0000`).
//! 2. **Direct-page (`d`, `d,X`, `d,Y`, `(d)`, `(d,X)`, `(d),Y`)** addresses
//!    are always in bank `$00`. When `E = 1` and `DL == 0`, the low byte wraps
//!    within `D & $FF00` (matching 6502 zero-page wrap). When `E = 0` or
//!    `DL != 0`, 16-bit wrap in bank `$00` applies — **except** `(d,X)` when
//!    `E = 1 && DL != 0`, where the high pointer byte wraps within the page
//!    of `(D + d + X)` (`consensus` \[2]\[3], [U-1502]).
//! 3. **Long direct indirect (`[d]`, `[d],Y`)** and **stack-relative (`d,S`,
//!    `(d,S),Y`)** NEVER apply emulation-mode page wrapping; their bank-$00
//!    addresses always wrap at 16 bits (`official` \[1], `consensus` \[2]\[3];
//!    see [U-1502] for `PEI` and Mesen2's 16-bit `d,S` bank-cross divergence).
//! 4. **Data-bank (`DBR`) accesses** (`a`, `a,X`, `a,Y`, `(d)`, `(d,X)`,
//!    `(d),Y`, `(d,S),Y`) form a 24-bit base `(DBR << 16) | addr16` and add
//!    the index or `+1` byte offset modulo `2^24`, so an access at `DBR:$FFFF`
//!    crosses into `(DBR + 1):$0000` (`official` \[1], `consensus` \[2]\[3]).
//!
//! ## 2. Complete 256-opcode matrix and cycle-by-cycle sequences
//!
//! Every one of the 256 opcodes (`$00..$FF`) is legally defined on the
//! W65C816S — there are **no illegal/jam opcodes** (`official` \[1],
//! `consensus` \[2]\[3]\[4]\[5]). `WDM` (`$42`) executes as a defined 2-byte,
//! 2-cycle no-operation (fetching and discarding its signature operand byte).
//!
//! ### 2.1 Complete 16×16 opcode map (`$00..$FF`)
//!
//! ```text
//!     x0        x1          x2        x3          x4        x5        x6        x7
//! 0x  BRK s     ORA (d,X)   COP s     ORA d,S     TSB d     ORA d     ASL d     ORA [d]
//! 1x  BPL r     ORA (d),Y   ORA (d)   ORA (d,S),Y TRB d     ORA d,X   ASL d,X   ORA [d],Y
//! 2x  JSR a     AND (d,X)   JSL al    AND d,S     BIT d     AND d     ROL d     AND [d]
//! 3x  BMI r     AND (d),Y   AND (d)   AND (d,S),Y BIT d,X   AND d,X   ROL d,X   AND [d],Y
//! 4x  RTI       EOR (d,X)   WDM #8    EOR d,S     MVP s,d   EOR d     LSR d     EOR [d]
//! 5x  BVC r     EOR (d),Y   EOR (d)   EOR (d,S),Y MVN s,d   EOR d,X   LSR d,X   EOR [d],Y
//! 6x  RTS       ADC (d,X)   PER rl    ADC d,S     STZ d     ADC d     ROR d     ADC [d]
//! 7x  BVS r     ADC (d),Y   ADC (d)   ADC (d,S),Y STZ d,X   ADC d,X   ROR d,X   ADC [d],Y
//! 8x  BRA r     STA (d,X)   BRL rl    STA d,S     STY d     STA d     STX d     STA [d]
//! 9x  BCC r     STA (d),Y   STA (d)   STA (d,S),Y STY d,X   STA d,X   STX d,Y   STA [d],Y
//! Ax  LDY #x    LDA (d,X)   LDX #x    LDA d,S     LDY d     LDA d     LDX d     LDA [d]
//! Bx  BCS r     LDA (d),Y   LDA (d)   LDA (d,S),Y LDY d,X   LDA d,X   LDX d,Y   LDA [d],Y
//! Cx  CPY #x    CMP (d,X)   REP #8    CMP d,S     CPY d     CMP d     DEC d     CMP [d]
//! Dx  BNE r     CMP (d),Y   CMP (d)   CMP (d,S),Y PEI (d)   CMP d,X   DEC d,X   CMP [d],Y
//! Ex  CPX #x    SBC (d,X)   SEP #8    SBC d,S     CPX d     SBC d     INC d     SBC [d]
//! Fx  BEQ r     SBC (d),Y   SBC (d)   SBC (d,S),Y PEA #16   SBC d,X   INC d,X   SBC [d],Y
//!
//!     x8        x9          xA        xB          xC        xD        xE        xF
//! 0x  PHP       ORA #m      ASL A     PHD         TSB a     ORA a     ASL a     ORA al
//! 1x  CLC       ORA a,Y     INC A     TCS         TRB a     ORA a,X   ASL a,X   ORA al,X
//! 2x  PLP       AND #m      ROL A     PLD         BIT a     AND a     ROL a     AND al
//! 3x  SEC       AND a,Y     DEC A     TSC         BIT a,X   AND a,X   ROL a,X   AND al,X
//! 4x  PHA       EOR #m      LSR A     PHK         JMP a     EOR a     LSR a     EOR al
//! 5x  CLI       EOR a,Y     PHY       TCD         JML al    EOR a,X   LSR a,X   EOR al,X
//! 6x  PLA       ADC #m      ROR A     RTL         JMP (a)   ADC a     ROR a     ADC al
//! 7x  SEI       ADC a,Y     PLY       TDC         JMP (a,X) ADC a,X   ROR a,X   ADC al,X
//! 8x  DEY       BIT #m      TXA       PHB         STY a     STA a     STX a     STA al
//! 9x  TYA       STA a,Y     TXS       TXY         STZ a     STA a,X   STZ a,X   STA al,X
//! Ax  TAY       LDA #m      TAX       PLB         LDY a     LDA a     LDX a     LDA al
//! Bx  CLV       LDA a,Y     TSX       TYX         LDY a,X   LDA a,X   LDX a,Y   LDA al,X
//! Cx  INY       CMP #m      DEX       WAI         CPY a     CMP a     DEC a     CMP al
//! Dx  CLD       CMP a,Y     PHX       STP         JML [a]   CMP a,X   DEC a,X   CMP al,X
//! Ex  INX       SBC #m      NOP       XBA         CPX a     SBC a     INC a     SBC al
//! Fx  SED       SBC a,Y     PLX       XCE         JSR (a,X) SBC a,X   INC a,X   SBC al,X
//! ```
//!
//! All 256 opcodes above were cross-checked one-by-one against Mesen2 \[2]
//! (`SnesCpu.Shared.h:40–296`) and ares \[3] (`wdc65816/instruction.hpp:1–258`),
//! with 100% agreement (`official` \[1], `consensus` \[2]\[3]\[4]\[5]).
//!
//! ### 2.2 Cycle-by-cycle bus sequences by instruction family
//!
//! For all families below, `w` denotes the operative register width modifier:
//! `w = m` (`M == 0`) for accumulator/memory ops (`ORA`, `AND`, `EOR`, `ADC`,
//! `STA`, `LDA`, `CMP`, `SBC`, `BIT`, `STZ`, `TSB`, `TRB`, `ASL`, `LSR`,
//! `ROL`, `ROR`, `INC`, `DEC`, `PHA`, `PLA`), and `w = x` (`X == 0`) for index
//! ops (`LDX`, `LDY`, `STX`, `STY`, `CPX`, `CPY`, `PHX`, `PLX`, `PHY`, `PLY`).
//! Optional cycles are shown in parentheses `(cond ? cyc)`.
//!
//! #### A. Read ALU / Load / Compare / BIT instructions
//!
//! Applies to: `ORA`, `AND`, `EOR`, `ADC`, `LDA`, `CMP`, `SBC` (width `M`),
//! `BIT` (width `M`), and `LDX`, `LDY`, `CPX`, `CPY` (width `X`):
//!
//! ```text
//! Mode         Bytes  Cycles        Bus sequence (cycle 1 .. N)
//! #imm         2+w    2+w           F, O, (w ? O)
//! d            2      3+dl+w        F, O, (dl ? I), R[dp], (w ? R[dp+1])
//! d,X / d,Y    2      4+dl+w        F, O, (dl ? I), I, R[dp+idx], (w ? R[dp+idx+1])
//! (d)          2      5+dl+w        F, O, (dl ? I), R[dp], R[dp+1], R[ea], (w ? R[ea+1])
//! (d,X)        2      6+dl+w        F, O, (dl ? I), I, R[dp+X], R[dp+X+1], R[ea], (w ? R[ea+1])
//! (d),Y        2      5+dl+p+w      F, O, (dl ? I), R[dp], R[dp+1], (p ? I), R[ea], (w ? R[ea+1])
//! [d]          2      6+dl+w        F, O, (dl ? I), R[dp], R[dp+1], R[dp+2], R[ea], (w ? R[ea+1])
//! [d],Y        2      6+dl+w        F, O, (dl ? I), R[dp], R[dp+1], R[dp+2], R[ea], (w ? R[ea+1])
//! a            3      4+w           F, O, O, R[ea], (w ? R[ea+1])
//! a,X / a,Y    3      4+p+w         F, O, O, (p ? I), R[ea], (w ? R[ea+1])
//! al           4      5+w           F, O, O, O, R[ea], (w ? R[ea+1])
//! al,X         4      5+w           F, O, O, O, R[ea], (w ? R[ea+1])
//! d,S          2      4+w           F, O, I, R[S+d], (w ? R[S+d+1])
//! (d,S),Y      2      7+w           F, O, I, R[S+d], R[S+d+1], I, R[ea], (w ? R[ea+1])
//! ```
//!
//! #### B. Store instructions (`STA`, `STZ` width `M`; `STX`, `STY` width `X`)
//!
//! ```text
//! Mode         Bytes  Cycles        Bus sequence (writes low byte first, then high byte if w=1)
//! d            2      3+dl+w        F, O, (dl ? I), W[dp], (w ? W[dp+1])
//! d,X / d,Y    2      4+dl+w        F, O, (dl ? I), I, W[dp+idx], (w ? W[dp+idx+1])
//! (d)          2      5+dl+w        F, O, (dl ? I), R[dp], R[dp+1], W[ea], (w ? W[ea+1])
//! (d,X)        2      6+dl+w        F, O, (dl ? I), I, R[dp+X], R[dp+X+1], W[ea], (w ? W[ea+1])
//! (d),Y        2      6+dl+w        F, O, (dl ? I), R[dp], R[dp+1], I, W[ea], (w ? W[ea+1])
//! [d]          2      6+dl+w        F, O, (dl ? I), R[dp], R[dp+1], R[dp+2], W[ea], (w ? W[ea+1])
//! [d],Y        2      6+dl+w        F, O, (dl ? I), R[dp], R[dp+1], R[dp+2], W[ea], (w ? W[ea+1])
//! a            3      4+w           F, O, O, W[ea], (w ? W[ea+1])
//! a,X / a,Y    3      5+w           F, O, O, I, W[ea], (w ? W[ea+1])
//! al           4      5+w           F, O, O, O, W[ea], (w ? W[ea+1])
//! al,X         4      5+w           F, O, O, O, W[ea], (w ? W[ea+1])
//! d,S          2      4+w           F, O, I, W[S+d], (w ? W[S+d+1])
//! (d,S),Y      2      7+w           F, O, I, R[S+d], R[S+d+1], I, W[ea], (w ? W[ea+1])
//! ```
//!
//! #### C. Memory Read-Modify-Write instructions (`ASL`, `LSR`, `ROL`, `ROR`, `INC`, `DEC`, `TSB`, `TRB`; width `M`)
//!
//! Note: in 16-bit mode (`M = 0`), RMW reads low-then-high, runs one internal
//! cycle `I`, and writes **high byte FIRST (`W[ea+1]`), then low byte
//! (`W[ea]`)** (`official` \[1], `consensus` \[2]\[3]). In 8-bit Emulation
//! mode (`E = 1`), the intermediate cycle is `DW[ea]` (dummy write of
//! unmodified byte) in WDC silicon, `SingleStepTests/65816`, and Mesen2,
//! versus `I` in ares (see §5 and [U-1500]). `MLB` is asserted low throughout
//! the read, modify, and write cycles (`official` \[1]).
//!
//! ```text
//! Mode     Bytes  Cycles      Bus sequence (8-bit M=1)                Bus sequence (16-bit M=0)
//! d        2      5+dl+2m     F, O, (dl?I), R[dp], I/DW, W[dp]        F, O, (dl?I), R[dp], R[dp+1], I, W[dp+1], W[dp]
//! d,X      2      6+dl+2m     F, O, (dl?I), I, R[ea], I/DW, W[ea]     F, O, (dl?I), I, R[ea], R[ea+1], I, W[ea+1], W[ea]
//! a        3      6+2m        F, O, O, R[ea], I/DW, W[ea]             F, O, O, R[ea], R[ea+1], I, W[ea+1], W[ea]
//! a,X      3      7+2m        F, O, O, I, R[ea], I/DW, W[ea]          F, O, O, I, R[ea], R[ea+1], I, W[ea+1], W[ea]
//! ```
//!
//! #### D. Implied, Accumulator, Transfer, Flag, Stack, Control Flow, and Block Move
//!
//! ```text
//! Opcodes               Mnemonic           Bytes  Cycles        Flags     Bus sequence
//! 18 38 58 78 B8 D8 F8  CLC SEC CLI SEI    1      2             indiv     F, IQ
//!                       CLV CLD SED
//! 0A 1A 2A 3A 4A 6A     ASL/INC/ROL/DEC/   1      2             NZ(C)     F, IQ
//!                       LSR/ROR A
//! 88 C8 CA E8           DEY INY DEX INX    1      2             NZ        F, IQ
//! 8A 98 9B A8 AA BA BB  TXA TYA TXY TAY    1      2             NZ        F, IQ
//! 5B 7B 3B              TAX TSX TYX TCD
//!                       TDC TSC
//! 1B 9A                 TCS TXS            1      2             —         F, IQ
//! EA                    NOP                1      2             —         F, IQ
//! FB                    XCE                1      2             C (E,M,X) F, IQ
//! 42                    WDM #8             2      2             —         F, O
//! EB                    XBA                1      3             NZ (low)  F, I, I   (Mesen2: F, IQ, I; U-1503)
//! C2 E2                 REP #8 / SEP #8    2      3             all*      F, O, I
//! 10 30 50 70 80        BPL BMI BVC BVS    2      2+t+ep        —         F, O, (t?I), (ep?I)
//! 90 B0 D0 F0           BRA BCC BCS BNE BEQ
//! 82                    BRL rel16          3      4             —         F, O, O, I
//! 4C                    JMP a              3      3             —         F, O, O
//! 5C                    JML al             4      4             —         F, O, O, O
//! 6C                    JMP (a)            3      5             —         F, O, O, R[$00:a], R[$00:a+1]
//! 7C                    JMP (a,X)          3      6             —         F, O, O, I, R[K:a+X], R[K:a+X+1]
//! DC                    JML [a]            3      6             —         F, O, O, R[$00:a], R[$00:a+1], R[$00:a+2]
//! 20                    JSR a              3      6             —         F, O, O, I, W[S]=PCH, W[S-1]=PCL
//! 22                    JSL al             4      8             —         F, O(l), O(h), W[S]=K, I, O(b), W[S-1]=PCH, W[S-2]=PCL
//! FC                    JSR (a,X)          3      8             —         F, O(l), W[S]=PCH, W[S-1]=PCL, O(h), I, R[K:ptr], R[K:ptr+1]
//! 60                    RTS                1      6             —         F, I, I, R[S+1], R[S+2], I
//! 6B                    RTL                1      6             —         F, I, I, R[S+1], R[S+2], R[S+3]
//! 40                    RTI                1      6+(1-e)       all*      F, I, I, R[S+1]=P, R[S+2]=PCL, R[S+3]=PCH, (!E ? R[S+4]=K)
//! 08 4B 8B              PHP PHK PHB        1      3             —         F, I, W[S]
//! 48                    PHA                1      3+m           —         F, I, (m ? W[S]=AH,W[S-1]=AL : W[S]=AL)
//! 5A DA                 PHY PHX            1      3+x           —         F, I, (x ? W[S]=rH,W[S-1]=rL : W[S]=rL)
//! 0B                    PHD                1      4             —         F, I, W[S]=DH, W[S-1]=DL
//! F4                    PEA #16            3      5             —         F, O(l), O(h), W[S]=h, W[S-1]=l
//! D4                    PEI (d)            2      6+dl          —         F, O, (dl?I), R[dp], R[dp+1], W[S]=h, W[S-1]=l
//! 62                    PER rel16          3      6             —         F, O(l), O(h), I, W[S]=h, W[S-1]=l
//! 28                    PLP                1      4             all*      F, I, I, R[S+1]
//! AB                    PLB                1      4             NZ        F, I, I, R[S+1]
//! 68                    PLA                1      4+m           NZ        F, I, I, R[S+1], (m ? R[S+2])
//! 7A FA                 PLY PLX            1      4+x           NZ        F, I, I, R[S+1], (x ? R[S+2])
//! 2B                    PLD                1      5             NZ (16)   F, I, I, R[S+1], R[S+2]
//! 44 54                 MVP / MVN          3      7/byte        —         F, O(dst), O(src), R[src:X], W[dst:Y], I, I
//! 00 02                 BRK / COP          2      7+(1-e)       I=1,D=0   F, O(sig), (!E ? W[S]=K), W[S']=PCH, W[S'-1]=PCL, W[S'-2]=P, V[v], V[v+1]
//! CB                    WAI                1      3+wait        —         F, I, I (+ wait I cycles until wake; §6, U-1503)
//! DB                    STP                1      3+halt        —         F, I, I (+ halted until RESB; §6, U-1503)
//! ```
//!
//! Note on `JSR a`, `JSL al`, and `JSR (a,X)`: all three push the address of
//! the **last byte of the instruction** (`PC_next - 1`), and `RTS`/`RTL` pull
//! that address and increment `PC` by 1 (`official` \[1], `consensus`
//! \[2]\[3]). For `JSR (a,X)`, `PC` is already pointing at the high operand
//! byte when pushed (after fetching only the opcode and low operand byte), so
//! the pushed word is likewise the address of the last instruction byte!
//!
//! ## 3. ALU, BCD decimal mode, and flag rules
//!
//! All rules below are `official` \[1] and `consensus` \[2]\[3]\[4]\[5]
//! (`SnesCpu.Instructions.h:4–169,254–364,491–794,957–1155`;
//! `wdc65816/algorithms.cpp:1–363`).
//!
//! 1. **Binary `ADC` / `SBC` (`D = 0`).** Standard two's-complement addition
//!    (`a + b + C`) and subtraction (`a + (~b) + C`) at 8-bit (`M = 1`) or
//!    16-bit (`M = 0`) width. `V = (~(a ^ operand) & (a ^ result)) & sign_bit`
//!    (using `operand = ~b` for `SBC`). `C` is unsigned carry out of bit 7/15;
//!    `N` and `Z` come from the 8- or 16-bit result.
//! 2. **BCD `ADC` (`D = 1`).** Unlike the NMOS 6502, the W65C816S computes
//!    valid `N` and `Z` flags after BCD adjustment with **zero extra cycles**!
//!    Per BCD nibble (2 nibbles for `M = 1`, 4 nibbles for `M = 0`):
//!    - Sum nibble `k` (`(A & $F) + (B & $F) + carry_in`); if `> 9`, add `6`;
//!      propagate `carry_out = (sum > $F)` into nibble `k + 1`.
//!    - Before adjusting the most-significant nibble (`> $9` / `$9F` / `$9FFF`),
//!      compute `V = (~(A ^ B) & (A ^ pre_adjust_sum)) & sign_bit`.
//!    - If the top nibble sum exceeds `9` (`result > $9F` for 8-bit,
//!      `result > $9FFF` for 16-bit), add `$60` / `$6000`.
//!    - `C = (result > $FF)` / `(result > $FFFF)`; `N` and `Z` come from the
//!      final adjusted 8- or 16-bit result.
//! 3. **BCD `SBC` (`D = 1`).** Let `b = ~data` (bitwise complement). Per BCD
//!    nibble from low to high:
//!    - `sum = (A_nib) + (b_nib) + carry_in`; if `sum <= $F` (borrow),
//!      subtract `6` (`sum -= 6`); propagate `carry = (sum > $F)` to the next
//!      nibble (`result_nib = sum & $F`).
//!    - Compute `V = (~(A ^ b) & (A ^ pre_adjust_sum)) & sign_bit` before the
//!      top-nibble borrow adjustment.
//!    - If top nibble borrowed (`result <= $FF` for 8-bit, `<= $FFFF` for
//!      16-bit), subtract `$60` / `$6000`.
//!    - `C = (result > $FF)` / `(result > $FFFF)`; `N` and `Z` come from the
//!      final 8- or 16-bit result.
//! 4. **`BIT`, `TSB`, `TRB`.**
//!    - `BIT #imm` (`$89`): updates **only `Z`** (`(A & imm) == 0`); `N` and
//!      `V` are **unchanged**!
//!    - Memory `BIT` (`$24`, `$2C`, `$34`, `$3C`): sets `Z = ((A & val) == 0)`,
//!      `N = val.bit(7/15)`, `V = val.bit(6/14)`.
//!    - `TSB` / `TRB`: sets `Z = ((A & val) == 0)` (`N`/`V` unchanged), then
//!      writes `val | A` (`TSB`) or `val & ~A` (`TRB`).
//! 5. **Transfers (`TAX`, `TAY`, `TXA`, `TYA`, `TXY`, `TYX`, `TSX`, `TXS`,
//!    `TCD`, `TDC`, `TCS`, `TSC`, `XBA`).**
//!    - `TAX`, `TAY`, `TXY`, `TYX`, `TSX`: width follows **`X`** (8-bit if
//!      `X = 1`, 16-bit if `X = 0`); updates `N`, `Z` at that width. Note that
//!      when `M = 1` and `X = 0`, `TAX`/`TAY` transfer all **16 bits of `C`**
//!      (`B:A`) into `X`/`Y`!
//!    - `TXA`, `TYA`: width follows **`M`** (if `M = 1`, `B` is preserved and
//!      8-bit `N`/`Z` are set; if `M = 0` and `X = 1`, `XH = $00` is zero-extended
//!      into `B`).
//!    - `TCD`, `TDC`, `TSC`: ALWAYS 16-bit (full `C`, `D`, `S`) regardless of
//!      `M` or `E`, and set 16-bit `N`, `Z`.
//!    - `TCS`: transfers full 16-bit `C` to `S` (in `E = 1`, `SH` is forced to
//!      `$01`); affects **no flags**.
//!    - `TXS`: transfers `X` to `S` (in `E = 1`, only `SL = XL` and `SH = $01`;
//!      in `E = 0`, `S = X` where `XH = 0` if `X = 1`); affects **no flags**.
//!    - `XBA` (`$EB`): unconditionally swaps `B` (`A[15:8]`) and `A[7:0]`
//!      regardless of `M` or `E`, and sets `N`/`Z` from the **new low byte**
//!      (`A[7:0]`).
//! 6. **Block move (`MVN` `$54`, `MVP` `$44`).**
//!    - Operands in instruction stream: byte 1 = destination bank (`DBR`),
//!      byte 2 = source bank. (Note assemblers write `MVN src,dst` in reverse
//!      order of the encoded bytes!)
//!    - Always uses the full **16-bit `C` (`B:A`)** as byte-count minus 1
//!      regardless of `M`. Each iteration copies 1 byte from `srcBank:X` to
//!      `dstBank:Y`, sets `DBR = dstBank`, increments (`MVN`) or decrements
//!      (`MVP`) `X` and `Y` (masked to 8-bit if `X = 1`), decrements `C`, and
//!      rewinds `PC -= 3` if `C != $FFFF` (so `C = $0000` moves 1 byte and
//!      `C = $FFFF` moves 65,536 bytes).
//!    - Because each byte is a separate 7-cycle instruction execution, NMI and
//!      IRQ can interrupt `MVN`/`MVP` cleanly between bytes; `RTI` resumes the
//!      remaining bytes (`official` \[1], `consensus` \[2]\[3]).
//!
//! ## 4. Emulation-mode stack wrapping ("old" vs "new" instructions)
//!
//! In Emulation mode (`E = 1`), the high byte of `S` is forced to `$01`, but
//! 65C816 silicon treats "old" 6502/65C02 stack instructions differently from
//! "new" 65C816 stack instructions (`official` \[1], `consensus` \[2]\[3],
//! [U-1502]):
//!
//! ```text
//! Category  Instructions                                  E=1 behaviour when S crosses $0100/$01FF
//! Old       PHA, PLA, PHP, PLP, PHX, PLX, PHY, PLY,       Every byte push/pull wraps S within page 1
//!           JSR a, RTS, RTI, BRK, IRQ, NMI                ($0100 -> $01FF, $01FF -> $0100).
//! New       JSL, RTL, JSR (a,X), PHD, PLD, PEA, PEI,      Multi-byte pushes/pulls decrement/increment
//!           PER, PLB                                      full 16-bit S (may touch $00FF or $0200!),
//!                                                         then force SH = $01 at instruction end.
//! Mixed     PHB, PHK, COP                                 Single-byte PHB/PHK wrap in Mesen2 & ares;
//!                                                         COP wraps in Mesen2 & ares (see U-1502).
//! StackRel  d,S and (d,S),Y                               NEVER wrap to page 1; always (S + d) & $FFFF.
//! ```
//!
//! ## 5. Read-Modify-Write cycles and Emulation-mode dummy write
//!
//! In Native mode (`E = 0`), memory RMW instructions (`ASL`, `LSR`, `ROL`,
//! `ROR`, `INC`, `DEC`, `TSB`, `TRB`) read the operand (`1` or `2` cycles),
//! execute `1` **internal** cycle (`VDA = 0, VPA = 0, RWB = 1`, `6` master
//! clocks on 5A22), and write back (`1` cycle for 8-bit; `2` cycles high-then-
//! low for 16-bit) (`official` \[1], `consensus` \[2]\[3]).
//!
//! In **Emulation mode (`E = 1`, always 8-bit `M = 1`)**, WDC W65C816S
//! datasheet note 17 states that `RWB` is driven low during **both** the
//! modify and write cycles — performing an NMOS-style **dummy write of the
//! unmodified value** to the target address before writing the modified value
//! (`official` \[1], `hw-measured` in `SingleStepTests/65816` \[6],
//! `SnesCpu.cpp:100–110` in Mesen2 \[2]). `ares` \[3] (`instructions-modify.cpp:15–73`)
//! omits the dummy write and runs an internal cycle `idle()` in both modes.
//! **Contract:** follow WDC silicon and Mesen2 (emit `DummyWrite` of the
//! unmodified byte when `E = 1`, `Internal` when `E = 0`); 5A22 bus-strobe
//! qualification of this dummy write is tracked in [U-1500].
//!
//! ## 6. `WAI`, `STP`, and 2-cycle implied `idleIRQ` conversion
//!
//! 1. **`WAI` (`$CB`)** (`official` \[1], `consensus` \[2]\[3], [U-1503]):
//!    - Executes fetch (`F`) plus two internal cycles (`I`, `I`) and enters
//!      the `WaitingForInterrupt` dormant state (on discrete W65C816S, pulls
//!      `RDY` low internally).
//!    - While waiting, the core executes no memory reads or writes; on 5A22,
//!      the board continues advancing master clocks, PPU, DMA/HDMA, refresh,
//!      timers, and APU.
//!    - Wakes on active `NMIB` edge, active `IRQB` level (**even when `I = 1`!**),
//!      `ABORTB`, or `RESB`. If `IRQB` wakes `WAI` while `I = 1`, execution
//!      resumes immediately at the instruction following `WAI` without
//!      entering the IRQ vector (`official` \[1], `consensus` \[2]\[3]).
//!    - Reduces interrupt latency because the CPU is already paused on an
//!      instruction boundary. Exact exit-cycle count and `SingleStepTests`
//!      representation are tracked in [U-1503].
//! 2. **`STP` (`$DB`)** (`official` \[1], `consensus` \[2]\[3], [U-1503]):
//!    - Executes fetch (`F`) plus two internal cycles (`I`, `I`), then stops
//!      the internal clock (`Stopped` dormant state). No further instructions
//!      or interrupts (`NMI`, `IRQ`, `ABORT`) are serviced; only `RESB`
//!      recovers.
//!    - On SNES, the board keeps advancing peripheral clocks (`IncMasterClock4`
//!      in Mesen2, `idle()` loop in ares; [U-1503]).
//! 3. **2-cycle implied `idleIRQ` conversion** (`consensus` \[2]\[3], [U-1503]):
//!    - On the 31 two-cycle implied/accumulator instructions (`CLC`, `CLD`,
//!      `CLI`, `CLV`, `SEC`, `SED`, `SEI`, `TAX`, `TAY`, `TXA`, `TXY`, `TYA`,
//!      `TYX`, `TCD`, `TCS`, `TDC`, `TSC`, `TSX`, `TXS`, `INC A`, `DEC A`,
//!      `INX`, `INY`, `DEX`, `DEY`, `ASL A`, `LSR A`, `ROL A`, `ROR A`, `NOP`,
//!      `XCE`), if a hardware interrupt (`NMI` or unmasked `IRQ`) will be
//!      taken at the immediately following boundary, cycle 2 converts from an
//!      internal cycle (`I`, `VDA = 0, VPA = 0`, 6 clocks) into a **dummy
//!      program read** at `K:PC` (`D[K:PC]`, `VPA = 1, VDA = 0`, paying the
//!      bus speed of `K:PC` without incrementing `PC`) (`SnesCpu.Shared.h:381`,
//!      `wdc65816/memory.cpp:1–16`).
//!    - **Divergence:** Mesen2 also calls `AddrMode_Imp()` (`IdleOrRead()`) on
//!      `XBA` (`$EB`) and `STP` (`$DB`), whereas ares does not (`U-1503`).
//!
//! ## 7. Interrupt entry sequences (`NMI`, `IRQ`, `BRK`, `COP`, `ABORT`, `RES`)
//!
//! ### 7.1 Hardware interrupts (`NMI`, `IRQ`) and software traps (`BRK`, `COP`)
//!
//! ```text
//! Cycle  Native (E=0, 8 cycles)                Emulation (E=1, 7 cycles)
//! 1      HW: D[K:PC]   SW: F[K:PC] (PC++)      HW: D[K:PC]    SW: F[K:PC] (PC++)
//! 2      HW: I         SW: O[K:PC] (PC++)      HW: I          SW: O[K:PC] (PC++)
//! 3      W[S]   = K      (S--)                 W[S]   = PCH   (SL--)
//! 4      W[S]   = PCH    (S--)                 W[S]   = PCL   (SL--)
//! 5      W[S]   = PCL    (S--)                 W[S]   = P_stk (SL--)  [see B-flag note]
//! 6      W[S]   = P      (S--)                 V[vec + 0] -> PCL
//! 7      V[vec + 0] -> PCL                     V[vec + 1] -> PCH; K=0, I=1, D=0
//! 8      V[vec + 1] -> PCH; K=0, I=1, D=0      (done)
//! ```
//!
//! - **Emulation-mode `B` flag (`P_stk` bit 4):** Per the WDC datasheet \[1]
//!   and ares \[3] (`wdc65816/instruction.cpp:7`, `instructions-other.cpp:62`),
//!   hardware interrupts (`NMI`, `IRQ`, `ABORT`) push `P & ~$10` (bit 5 = `1`,
//!   bit 4 = `B = 0`), while `BRK` and `COP` push `P | $30` (bit 5 = `1`,
//!   bit 4 = `B = 1`). **Divergence:** Mesen2 (`SnesCpu.Instructions.h:471`)
//!   pushes `PS | $20` without clearing bit 4 for hardware interrupts. Contract:
//!   clear bit 4 (`B = 0`) on hardware interrupts in Emulation mode and set
//!   bit 4 (`B = 1`) on `BRK`/`COP`/`PHP` (`official` \[1], corroborated by
//!   ares \[3] and `SingleStepTests/65816` \[6]; divergence tracked in
//!   [U-1501]).
//! - **Interrupt priority & sampling:** `RES` > `ABORT` > `NMI` > `IRQ`.
//!   Hardware interrupts are sampled during the penultimate cycle (one-cycle
//!   pipeline lookahead: `CheckForInterrupts` / `lastCycle` uses the flag
//!   state latched before the last cycle completes) (`consensus` \[2]\[3]).
//!   Therefore `CLI` allows the immediately following instruction to execute
//!   before an already-asserted `IRQ` is taken, while `SEI` takes effect after
//!   the instruction following `SEI` unless `IRQ` was already sampled prior to
//!   `SEI`'s last cycle (`consensus` \[2]\[3]).
//! - **Decimal flag cleared:** Unlike the NMOS 6502, the W65C816S always
//!   clears `D = 0` and sets `I = 1` on `NMI`, `IRQ`, `BRK`, `COP`, `ABORT`,
//!   and `RES` (`official` \[1], `consensus` \[2]\[3]).
//!
//! ### 7.2 `ABORT` (`ABORTB`)
//!
//! When `ABORTB` transitions low before the bus-write/commit boundary of an
//! instruction (`official` \[1]), the W65C816S suppresses remaining register
//! and memory modifications for the aborted instruction, restores `PC`, `P`,
//! `DBR`, and `K` to their pre-instruction values, and executes the 8-cycle
//! Native (`$00:FFE8–FFE9`) or 7-cycle Emulation (`$00:FFF8–FFF9`) hardware
//! interrupt sequence (`B = 0` in Emulation mode). Stock SNES 5A22 boards tie
//! `ABORTB` inactive (`consensus` \[2]\[3], [U-1501]).
//!
//! ### 7.3 Hardware Reset (`RESB`)
//!
//! Asserting `RESB` forces `E = 1`, `M = 1`, `X = 1`, `I = 1`, `D = 0`,
//! `K = $00`, `DBR = $00`, `D = $0000`, `XH = $00`, `YH = $00`, `SH = $01`,
//! and clears `WAI`/`STP` dormant states. During the 7-cycle reset sequence on
//! WDC silicon, `RWB` stays high so the 3 stack push cycles become dummy reads
//! (`S` decrements by 3 within page 1), followed by vector pulls
//! `V[$00:FFFC]` and `V[$00:FFFD]` into `PC` (`official` \[1]). On SNES 5A22,
//! an additional reset startup delay totals ~186 master clocks before the
//! first opcode fetch (see `top-core::snes::board` §8 and [U-1512]).
//!
//! ## 8. Bus interface contract (`top-w65c816` ↔ board)
//!
//! Following ADR-0004 \[10], the core is a cycle-by-cycle state machine that
//! exposes one [`CycleProposal`] per CPU clock and resumes with a
//! [`CycleCompletion`] supplied by the board. The core never counts master
//! clocks, never touches memory directly, and never reads wall-clock time or
//! host randomness.
//!
//! - **Explicit cycle classification ([`CycleKind`]):**
//!   - `ValidProgramFetch` (`VDA = 1, VPA = 1, RWB = 1`) — opcode fetch.
//!   - `ValidProgramRead` (`VDA = 0, VPA = 1, RWB = 1`) — operand fetch.
//!   - `ValidDataRead` (`VDA = 1, VPA = 0, RWB = 1`) — data read.
//!   - `ValidDataWrite` (`VDA = 1, VPA = 0, RWB = 0`) — data write.
//!   - `VectorPull` (`VDA = 1, VPA = 0, VPB = 0, RWB = 1`) — vector read.
//!   - `DummyRead` (`VDA`/`VPA` active, `RWB = 1`, result discarded — e.g.
//!     `idleIRQ`, hardware interrupt cycle 1, `RES` suppressed stack pushes).
//!   - `DummyWrite` (`VDA = 0, VPA = 0, RWB = 0`) — unmodified byte in
//!     Emulation-mode 8-bit RMW. The board qualifies the write (see §5 and
//!     [U-1500]).
//!   - `Internal` (`VDA = 0, VPA = 0, RWB = 1`) — no memory transfer (`6`
//!     master clocks on 5A22).
//! - **Pin metadata on every proposal:** `addr` (24-bit), `data` (writes only),
//!   `mlb` (asserted during RMW), `emulation`, `m_flag`, `x_flag`, `vda`, and
//!   `vpa`. The proposal also exposes write direction, vector pull, address
//!   validity, and dummy access through methods.
//! - **Holds & dormant states:** The board may stall any cycle indefinitely
//!   (5A22 WRAM refresh, GPDMA, HDMA, SA-1 bus conflict) without mutating the
//!   pending proposal. [`Dormant`] reports `Running`, `WaitingForInterrupt`
//!   (`WAI`), or `Stopped` (`STP`) so the board scheduler can fast-forward
//!   safely while polling [`InterruptLines`].
//! - **Board inputs sampled once per cycle edge:** `nmi` and `abort` (assertion edges),
//!   `irq` and `reset` (asserted levels), and `irq_lock` (board-side
//!   suppression of IRQ sampling).
//!
//! ## 9. Reference emulator divergences & `SingleStepTests/65816` plan
//!
//! ```text
//! Topic                        WDC / SST [1][6]       Mesen2 [2] (ref)       ares [3]               MAME g65816 [5]
//! E=1 RMW modify cycle         Dummy write (RWB=0)    Dummy write            Internal (idle)        Dummy write / idle
//! E=1 HW IRQ/NMI stacked B     B = 0 (P & ~$10)       B = 1 (PS | $20)       B = 0 (P & ~$10)       B = 0 (P & ~$10)
//! 16-bit d,S at $FFFF          Wraps bank $00         Crosses to $01:0000    Wraps bank $00         Wraps bank $00
//! E=1 PEI ($FF) DL=0           No page wrap (bank 0)  Low wraps; hi +1       No page wrap           No page wrap
//! XBA / STP idleIRQ            Not 2-cycle implied    Calls IdleOrRead()     Plain idle()           Plain idle
//! ABORTB pin                   Full rollback+vector   Not wired (5A22)       Not wired (5A22)       Supported
//! ```
//!
//! **`SingleStepTests/65816` harness contract (`#871` / `top-vectors`):**
//! - Corpus: `SingleStepTests/65816` (`v1/`, 512 JSON files: `00.e.json`..`ff.e.json`
//!   for Emulation mode and `00.n.json`..`ff.n.json` for Native mode, captured
//!   from real WDC W65C816S silicon \[6]). Exact commit hash and per-file
//!   SHA-256 manifest are pinned by `#698` in `corpus/singlestep/w65c816.sha256`.
//! - Each cycle tuple `[address, value, "dpvremxl"]` verifies 24-bit address,
//!   byte value, `VDA` (`d`), `VPA` (`p`), `VPB` (`v`), `RWB` (`r`/`w`),
//!   `E` (`e`), `M` (`m`), `X` (`x`), and `MLB` (`l`).
//! - Exceptions file (`corpus/singlestep/w65c816.exceptions.tsv`) documents any
//!   `WAI`/`STP` single-step harness caveats ([U-1503]). The harness lives in
//!   `tests/singlestep.rs`; the core has zero JSON/std dependencies.
//!
//! ## 10. Required fixtures (Stage 2 verification plan for `#871`)
//!
//! Beyond the full `SingleStepTests/65816` corpus, Stage 2 (`#871`) must ship
//! these deterministic unit/integration fixtures in `top-w65c816` / `top-vectors`:
//!
//! ```text
//! Fixture                       Inputs / scenario                               Expected observable result
//! -------------------------------------------------------------------------------------------------------------
//! 1. mode-width-matrix          XCE (E 1<->0), REP/SEP on M/X in E=0 & E=1,     E=1 locks M=X=1, XH=YH=0, SH=$01;
//!                               XBA with M=1, TAX/TAY with M=1,X=0.             M=1 preserves B; TAX copies full C.
//! 2. dp-low-nonzero-penalty     All 9 direct-page modes + PEI with DL=$00 vs    Exact +1 Internal cycle on every DP
//!                               DL=$01..$FF in E=0 and E=1.                     op when DL!=0; (d,X) E=1,DL!=0 wrap.
//! 3. page-cross-and-branches    a,X / a,Y / (d),Y reads & writes with X=0/1     Reads: +1 I iff X=0 or cross; writes:
//!                               across/within page; BNE/BRA in E=0 vs E=1;      always +1 I; al,X/[d],Y: 0 penalty;
//!                               BRL across page.                                branches: +1 page cross ONLY in E=1.
//! 4. rmw-16bit-and-emul-dummy   ASL/LSR/ROL/ROR/INC/DEC/TSB/TRB in M=0 (16b)    M=0 writes high byte BEFORE low byte;
//!                               and E=1 (8b) tracing CycleKind + MLB.           E=1 emits DummyWrite of old byte.
//! 5. bcd-adc-sbc-8-and-16       Exhaustive 8-bit + boundary 16-bit BCD ADC/SBC  Exact A/C, N, V, Z, C matching §3
//!                               (valid & invalid BCD nibbles, borrow chains).   with 0 extra cycles.
//! 6. stack-wrap-emul-old-new    S=$0100/$01FF across old (PHA/JSR/RTS/RTI/BRK)  Old ops stay in $0100..$01FF; new ops
//!                               and new (JSL/RTL/JSR(a,X)/PHD/PLD/PEA/PEI/PER/  touch $00FF/$0200 then clamp SH=$01;
//!                               PLB) + d,S / (d,S),Y at S=$FFFF.                d,S wraps $00:FFFF->$00:0000.
//! 7. interrupt-sequences        NMI, IRQ, BRK, COP, ABORT, RES in E=0 & E=1;    8-cycle E=0 vs 7-cycle E=1 frames;
//!                               idleIRQ on 2-cycle implied ops; CLI/SEI edge.   E=1 HW B=0 vs SW B=1; D=0, I=1, K=0;
//!                                                                               idleIRQ converts I -> DummyRead[K:PC].
//! 8. wai-stp-block-move         WAI woken by NMI, IRQ (I=0), IRQ (I=1); STP     WAI+IRQ(I=1) resumes next PC without
//!                               ignoring NMI/IRQ until RESB; MVN/MVP interrupted vectoring; STP ignores IRQ/NMI until
//!                               mid-block by IRQ and resumed via RTI.           RESB; MVN/MVP resumes cleanly via RTI.
//! ```
//!
//! # Known unknowns
//!
//! - [U-1500] — 65C816 emulation-mode RMW dummy write vs internal cycle and 5A22 bus qualification.
//! - [U-1501] — 65C816 emulation-mode hardware interrupt B flag (`P` bit 4) and `ABORT` semantics.
//! - [U-1502] — 65C816 emulation-mode wrapping edge cases (`PEI`, `PHB`/`PHK`/`COP`, `d,S`, `(d,X)`).
//! - [U-1503] — 65C816 `WAI`/`STP` exact cycle counts and `XBA`/`STP` `idleIRQ` conversion.
//!
//! # References
//!
//! 1. Western Design Center (WDC), *W65C816S 8/16-bit Microprocessor
//!    Datasheet* (rev. 2018-09-20): pin descriptions (`VDA`, `VPA`, `VPB`,
//!    `MLB`, `E`, `MX`, `RDY`, `ABORTB`), cycle-by-cycle instruction table
//!    (Table 6-7), and Note 17 (emulation-mode RMW `RWB` low on modify cycle).
//!    Also David Eyes & Ron Lichty, *Programming the 65816* (Brady/Prentice
//!    Hall, 1986).
//! 2. Sour and contributors, [Mesen2 at `20ba206cef5b`](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb)
//!    (SNES reference emulator, D1): `Core/SNES/SnesCpuTypes.h:1–79`,
//!    `Core/SNES/SnesCpu.h:1–384`, `Core/SNES/SnesCpu.cpp:1–157`,
//!    `Core/SNES/SnesCpu.Shared.h:1–648`,
//!    `Core/SNES/SnesCpu.Instructions.h:1–1379`.
//! 3. ares authors, [ares at `f14ca4059b78`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558)
//!    (independent comparison voice):
//!    `ares/component/processor/wdc65816/wdc65816.hpp:1–295`,
//!    `wdc65816.cpp:1–41`, `memory.cpp:1–87`, `instruction.cpp:1–64`,
//!    `instruction.hpp:1–258`, `algorithms.cpp:1–363`,
//!    `instructions-read.cpp:1–209`, `instructions-write.cpp:1–176`,
//!    `instructions-modify.cpp:1–93`, `instructions-pc.cpp:1–142`,
//!    `instructions-other.cpp:1–248`.
//! 4. Near and contributors, *bsnes v115* (same WDC65816 lineage as ares \[3];
//!    compared for cycle-table and bus-wrap parity).
//! 5. MAME contributors, `src/devices/cpu/g65816/` (generalized 65C816 device
//!    with `_5a22_device` wait-state hook; comparison voice).
//! 6. Tom Harte, `raddad772`, and contributors,
//!    [SingleStepTests/65816](https://github.com/SingleStepTests/65816)
//!    (hardware-captured WDC W65C816S single-step JSON test vectors, `dpvremxl`
//!    cycle pin format).
//! 7. Nintendo Co., Ltd., *Super Nintendo Entertainment System Development
//!    Manual, Book I* (period official developer manual): 65C816 programmer's
//!    model and SNES reset state.
//! 8. `SNESdev` Wiki (`NESdev`), [65c816](https://snes.nesdev.org/wiki/65c816)
//!    and [CPU](https://snes.nesdev.org/wiki/CPU).
//! 9. `snes9x` (black-box observation only; compatibility tweaks excluded from
//!    contract per `CLEAN-ROOM.md`).
//! 10. Tower of Power, [CLEAN-ROOM.md][clean-room], [ADR-0004][adr0004],
//!     M-SNES epic #651 (decisions D1, D9, D10, D12), and issue #778.
//!
//! ## Clean-room provenance
//!
//! Stage 1 research for S-SNES-CPU (#778, epic #651) was authored by
//! `gemini-4-neon` from pinned Mesen2 (`20ba206cef5b`), pinned ares
//! (`f14ca4059b78`), WDC W65C816S documentation, `SingleStepTests/65816`
//! format specifications, and public SNESdev/MAME/bsnes documentation, written
//! wholly in our own words with zero copied code or emulator-only identifiers.
//! No vendor source was opened and no ROM, BIOS, firmware, or memory dump was
//! inspected. Per `docs/process/CLEAN-ROOM.md`, the Stage 1 author
//! (`gemini-4-neon`) **may NOT implement `#871`, `#876`, or `#878`**; those
//! Stage 2 implementation issues must be executed by a separate clean-room
//! agent working strictly from this specification and the test fixtures.
//!
//! [adr0004]: ../../../docs/adr/0004-cpu-core-form.md
//! [clean-room]: ../../../docs/process/CLEAN-ROOM.md
//! [U-1500]: ../../../docs/unknowns/U-1500-snes-65c816-emul-rmw-dummy-write.md
//! [U-1501]: ../../../docs/unknowns/U-1501-snes-65c816-emul-irq-b-flag-and-abort.md
//! [U-1502]: ../../../docs/unknowns/U-1502-snes-65c816-emul-wrapping-edge-cases.md
//! [U-1503]: ../../../docs/unknowns/U-1503-snes-65c816-wai-stp-and-idleirq.md
//! [U-1512]: ../../../docs/unknowns/U-1512-snes-5a22-mdr-isolation-and-power-reset-state.md
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod control;
mod cpu;
mod decode;
mod memory;

#[cfg(test)]
mod tests;

pub use cpu::Cpu;
pub mod disassemble;

/// Classification of a single 65C816 bus or internal cycle (§8).
///
/// Distinguishes valid-address transfers, dummy bus cycles, and internal
/// operations so the hosting board (5A22 or SA-1) can apply exact wait states,
/// open-bus rules, and `SingleStepTests/65816` pin assertions (`dpvremxl`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum CycleKind {
    /// Opcode fetch (`VDA = 1, VPA = 1, VPB = 1, RWB = 1`).
    ValidProgramFetch = 0,
    /// Operand byte fetch (`VDA = 0, VPA = 1, VPB = 1, RWB = 1`).
    ValidProgramRead = 1,
    /// Valid data read (`VDA = 1, VPA = 0, VPB = 1, RWB = 1`).
    ValidDataRead = 2,
    /// Valid data write (`VDA = 1, VPA = 0, VPB = 1, RWB = 0`).
    ValidDataWrite = 3,
    /// Interrupt or reset vector read from bank `$00` (`VDA = 1, VPA = 0, VPB = 0, RWB = 1`).
    VectorPull = 4,
    /// Dummy read whose data is discarded (`VPA = 1` or `VDA = 1`, `RWB = 1`).
    DummyRead = 5,
    /// Emulation-mode 8-bit RMW dummy write of the unmodified value (`RWB = 0`; \[U-1500]).
    DummyWrite = 6,
    /// Internal operation with no memory access (`VDA = 0, VPA = 0, VPB = 1, RWB = 1`).
    #[default]
    Internal = 7,
}

/// Dormant execution state of the 65C816 core (§6, §8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Dormant {
    /// Normal instruction execution.
    Running = 0,
    /// Paused by `WAI` (`$CB`); wakes on `NMI`, `IRQ` (even with `I = 1`), `ABORT`, or `RES`.
    WaitingForInterrupt = 1,
    /// Clock stopped by `STP` (`$DB`); wakes only on hardware `RES`.
    Stopped = 2,
}

/// One bus-cycle proposal emitted by the 65C816 core to the hosting board (§8).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Physical W65C816S pin outputs (VDA, VPA, MLB, E, M, X).
pub struct CycleProposal {
    /// Bus-cycle classification (`Valid*`, `Dummy*`, or `Internal`).
    pub kind: CycleKind,
    /// 24-bit address driven on `A23..A0` (masked to 24 bits).
    pub addr: u32,
    /// Byte driven on `D7..D0` for write cycles (`ValidDataWrite` / `DummyWrite`).
    pub data: u8,
    /// Valid Data Address pin.
    pub vda: bool,
    /// Valid Program Address pin.
    pub vpa: bool,
    /// Memory Lock Bar asserted (true during RMW read/modify/write cycles).
    pub mlb: bool,
    /// Current Emulation-mode (`E`) pin state.
    pub emulation: bool,
    /// Current `M` flag (true = 8-bit accumulator/memory).
    pub m_flag: bool,
    /// Current `X` flag (true = 8-bit index registers).
    pub x_flag: bool,
}

impl CycleProposal {
    /// Whether either address-valid pin is asserted.
    #[must_use]
    pub const fn valid_address(self) -> bool {
        self.vda || self.vpa
    }

    /// Whether this access carries discarded or unmodified data.
    #[must_use]
    pub const fn dummy(self) -> bool {
        matches!(self.kind, CycleKind::DummyRead | CycleKind::DummyWrite)
    }

    /// Whether RWB is low.
    #[must_use]
    pub const fn is_write(self) -> bool {
        matches!(self.kind, CycleKind::ValidDataWrite | CycleKind::DummyWrite)
    }

    /// Whether VPB is low.
    #[must_use]
    pub const fn vector_pull(self) -> bool {
        matches!(self.kind, CycleKind::VectorPull)
    }
}

/// Interrupt and control inputs sampled by the core from the hosting board (§8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Five independent hardware interrupt/control pins.
pub struct InterruptLines {
    /// Asserted NMI input (`NMIB` low). Its assertion edge is latched.
    pub nmi: bool,
    /// Active maskable IRQ level (`IRQB` low).
    pub irq: bool,
    /// Board-side interrupt suppression lock (e.g. 5A22 post-DMA/write delay).
    pub irq_lock: bool,
    /// Active hardware abort request (`ABORTB` low; false on stock 5A22).
    pub abort: bool,
    /// Asserted reset input (`RESB` low).
    pub reset: bool,
}

/// The base of a board that drives only some inputs.
impl Default for InterruptLines {
    fn default() -> Self {
        Self::RELEASED
    }
}

impl InterruptLines {
    /// Every input inactive.
    pub const RELEASED: Self = Self {
        nmi: false,
        irq: false,
        irq_lock: false,
        abort: false,
        reset: false,
    };
}

/// Completion payload returned by the hosting board for a [`CycleProposal`] (§8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CycleCompletion {
    /// Byte sampled on `D7..D0` for read/fetch cycles.
    pub data: u8,
    /// Board interrupt signals sampled at the cycle boundary.
    pub lines: InterruptLines,
}

/// Architectural register snapshot of the WDC W65C816S core (Register map §1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    /// 16-bit accumulator `C` (`B` in high byte, `A` in low byte).
    pub a: u16,
    /// 16-bit index register `X` (high byte forced zero when `X = 1`).
    pub x: u16,
    /// 16-bit index register `Y` (high byte forced zero when `X = 1`).
    pub y: u16,
    /// 16-bit stack pointer `S` (high byte forced `$01` when `E = 1`).
    pub s: u16,
    /// 16-bit direct-page base `D` (always bank `$00`).
    pub d: u16,
    /// 16-bit program counter offset `PC` (wraps within bank `K`).
    pub pc: u16,
    /// 8-bit Program Bank Register `K` (`PBR`).
    pub k: u8,
    /// 8-bit Data Bank Register `B` (`DBR`).
    pub dbr: u8,
    /// 8-bit Processor Status register `P` (`N V M/1 X/B D I Z C`).
    pub p: u8,
    /// Hidden Emulation-mode flag (`true` = Emulation mode, `false` = Native mode).
    pub e: bool,
}
