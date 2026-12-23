//! # Jaguar RISC — Tom GPU (TC26SC880HS) and Jerry DSP (TC26SC600HS)
//!
//! **Used in:** Atari Jaguar and the base console in Jaguar CD systems. This
//! contract targets first-production silicon (both CTRL version fields read
//! 2). Tom also documents pre-production code 1. Board serial prefixes and
//! manual revisions are distinct from the silicon version. The title lists
//! Toshiba package markings. Motorola equivalents also appear on retail
//! boards. [1](#references) [2](#references) [10](#references)
//!
//! ## Overview
//!
//! Both cores issue 16-bit instructions over 32-bit data paths. Each has two
//! banks of 32 general-purpose registers. The GPU executes graphics and other
//! guest programs and can exchange a 64-bit phrase with the system bus through
//! its high-data register. The DSP runs guest audio/mixing and general-purpose
//! programs. It has a 40-bit MAC accumulator and a 16-bit system-bus interface.
//! Local SRAM supplies both instructions and data. A core tick is one full
//! system clock (NTSC 26,590,906 Hz, PAL 26,593,900 Hz). The 68000 runs at
//! half that rate. Graphic/audio output, interrupt-source generation, and
//! main-bus arbitration belong to the surrounding devices. **Official.**
//! [1](#references) [2](#references) [9](#references)
//!
//! Published Atari timing and arbitration take priority. For a disputed ISA
//! result with a different emulator behavior, use the baseline named here
//! and retain the hardware question. “VJ” means the pinned Virtual Jaguar
//! libretro revision with the clean-room Jaguar settings. Experimental
//! timing, idle skip, HLE boot, enhancements and optional hazard changes
//! are excluded from functional comparisons. [8](#references) The citations
//! include read-only inspection of emulator source and public manuals.
//!
//! ## Register / port map
//!
//! The addresses below are physical byte addresses with ROMHI set. Access
//! designations describe the manuals. VJ readback extensions are in note 17.
//! The SRAM arrays are shared across instruction fetch, core data accesses,
//! and MMIO access by other masters. **Official.** [1](#references) [2](#references)
//!
//! ```text
//! GPU           DSP           R/W  Port         Fields / value
//! $F02100       $F1A100       RW   FLAGS        Z:0 C:1 N:2 IMASK:3 IRQ EN:4..8
//!                                               IRQ CLR:9..13 REGPAGE:14 DMAEN:15
//!                                               DSP only: IRQ5 EN:16 CLR:17
//! $F02104       $F1A104       W    MTXC         count:3..0 column stride:4
//! $F02108       $F1A108       W    MTXA         RAM byte offset bits 11..2
//! $F0210C       $F1A10C       W    END          BIG_IO:0 BIG_PIX:1 (GPU)
//!                                               BIG_INST:2
//! $F02110       $F1A110       RW   PC           instruction byte address
//! $F02114       $F1A114       RW   CTRL         GO:0 CPUINT:1 FORCEINT0:2
//!                                               STEP/STOP:3 SINGLE_GO:4
//!                                               IRQ LAT:6..10 BUS_HOG:11
//!                                               VERSION:15..12 DSP IRQ5 LAT:16
//! $F02118       —             RW   G_HIDATA     upper long of a GPU phrase
//! —             $F1A118       W    D_MOD        preserved-bit mask for MOD ops
//! $F0211C       $F1A11C       R    REMAIN       divider's raw final remainder
//! $F0211C       $F1A11C       W    DIVCTRL      fixed-point mode:0 (see note 4)
//! —             $F1A120       R    D_MACHI      accumulator bits 39..32, signed
//! $F03000–3FFF  $F1B000–CFFF  RW   SRAM         4 KiB / 8 KiB, 32-bit rows
//! —             $F1D000–DFFF  R    Wave ROM     Jerry coefficient ROM
//! ```
//!
//! FLAGS selects bank `REGPAGE` while IMASK is clear and bank 0 while it is
//! set. Alternate means the currently unselected bank. An IRQ sets IMASK.
//! Software writes of zero clear it and writes of one preserve it. IRQ clear
//! bits are write-one-to-clear, read as zero and have no effect when written
//! as zero. They address the CTRL latches in source-number order. DMAEN is
//! normally zero (notes 11 and 12). No other architectural ALU flags exist.
//!
//! CTRL.GO starts/stops execution. Write PC before starting. Stopping
//! discards prefetched words. CPUINT requests an interrupt to the 68000
//! through Tom, via Jerry's interrupt logic for the DSP. FORCEINT0 triggers
//! core interrupt source 0. Bits 1, 2 and 4 are write-one commands with
//! zero readback. With step mode enabled, bit 3 on read indicates the core
//! has stopped for another step. Bit 4 advances one step. IRQ latches and
//! VERSION are read-only, bit 5 is reserved. Keep `BUS_HOG` clear in retail
//! console software. END selects 16-bit I/O half order, instruction order
//! within a fetched long, and GPU pixel layout. A normal big-endian build
//! puts the high I/O half and first instruction at the lower address. The
//! low-then-high *immediate* word order of MOVEI still applies. **Official.**
//! [1](#references) [2](#references)
//!
//! ## Behaviour and quirks
//!
//! ### 1. Instruction format and table notation
//!
//! Decode a 16-bit instruction as opcode bits 15..10, field A bits 9..5 and
//! field B bits 4..0. Each table lists all 64 opcode values in decimal and
//! hex. `s` is the old value of active R[A], `d` is the old value of active
//! R[B] and `D` on the left of an assignment is active R[B]. `Alt[A/B]`
//! is the register in the other bank. `q` is unsigned A with zero decoded
//! as 32, `i` is sign-extended five-bit A, and `a` is raw A (0–31).
//! `R14` and `R15` are in the active bank. `P` is the byte address of
//! this instruction's first word. A dash in the field column means the
//! field is unused. Encode zero in unused fields for documented
//! instruction forms. Arithmetic is modulo 2³² unless specified otherwise.
//!
//! Results use the pre-instruction operand values, including when source
//! and destination alias. `ZN` sets Z for a zero 32-bit result and N to
//! result bit 31. `+` in the flags column means unsigned carry out of the
//! full addition, `−` means unsigned borrow from the full subtraction.
//! Both of these include the carry/borrow input if present. `C=d31` and
//! `C=d0` use the original destination bit. Any unlisted flag keeps its
//! previous value. `T` means read the condition's required flags.
//!
//! Timing gives **issue ticks / result cycle**, where cycle 1 is the tick
//! at which the instruction reads operands. Thus `1/3` writes back on the
//! third tick including the issue tick, and another instruction can issue
//! during the intervening tick if its sources are ready. Timing excludes
//! contention and scoreboard stalls unless the cell explicitly says
//! otherwise. A `–` result cycle means no register or flag writeback.
//! Notes 5–9 expand variable cases. Timing is **official** where specified
//! by Atari, with additional bounds explicitly qualified in those notes.
//! Instruction decode and results are **official**, except for the
//! deltas and edge cases in notes 2–5, 8 and 17. [1](#references) [2](#references)
//! [4](#references) [5](#references) [6](#references)
//!
//! Hazards are additive. `R` waits for every register *read* in the row,
//! and uses the dual-port writeback rule in note 6. `W` marks a write-only
//! destination susceptible to note 10 even when some other operand is
//! read. `F` interlocks with flags. `M` uses the memory queue in note 8.
//! `X` marks the indexed-store data exception, `H` uses unscoreboarded
//! HIDATA. `D`, `B`, `I`, and `A` mark divider, branch, MOVEI and
//! MAC sequencing respectively. An indexed load also compares raw field A
//! in the immediate forms according to note 6. Every instruction uses
//! the fetch path and can incur a port or fetch stall even if its hazard
//! cell is empty.
//!
//! #### GPU (Tom) opcode map
//!
//! | Decimal / hex | Instruction | A, B | Result | Flags | Ticks / cycle | Hazards |
//! |---|---|---|---|---|---|---|
//! |  0 / `00` | ADD | s,d | D ← d+s | ZN,+ | 1/3 | R |
//! |  1 / `01` | ADDC | s,d | D ← d+s+C | ZN,+ | 1/3 | R F |
//! |  2 / `02` | ADDQ | q,d | D ← d+q | ZN,+ | 1/3 | R |
//! |  3 / `03` | ADDQT | q,d | D ← d+q | – | 1/3 | R |
//! |  4 / `04` | SUB | s,d | D ← d−s | ZN,− | 1/3 | R |
//! |  5 / `05` | SUBC | s,d | D ← d−s−C | ZN,− | 1/3 | R F |
//! |  6 / `06` | SUBQ | q,d | D ← d−q | ZN,− | 1/3 | R |
//! |  7 / `07` | SUBQT | q,d | D ← d−q | – | 1/3 | R |
//! |  8 / `08` | NEG | –,d | D ← 0−d | ZN,− | 1/3 | R |
//! |  9 / `09` | AND | s,d | D ← d AND s | ZN | 1/3 | R |
//! | 10 / `0A` | OR | s,d | D ← d OR s | ZN | 1/3 | R |
//! | 11 / `0B` | XOR | s,d | D ← d XOR s | ZN | 1/3 | R |
//! | 12 / `0C` | NOT | –,d | D ← complement d | ZN | 1/3 | R |
//! | 13 / `0D` | BTST | a,d | No data write | Z=(bit a of d is 0) | 1/3 | R |
//! | 14 / `0E` | BSET | a,d | D ← d with bit a set | ZN | 1/3 | R |
//! | 15 / `0F` | BCLR | a,d | D ← d with bit a clear | ZN | 1/3 | R |
//! | 16 / `10` | MULT | s,d | D ← unsigned low 16×16 product | ZN | 1/3 | R |
//! | 17 / `11` | IMULT | s,d | D ← signed low 16×16 product | ZN | 1/3 | R |
//! | 18 / `12` | IMULTN | s,d | ACC ← signed low 16×16 product | ZN of product | 1/3 flags | R A |
//! | 19 / `13` | RESMAC | –,B | D ← low 32 bits of ACC | – | 1/3 | W A |
//! | 20 / `14` | IMACN | s,d | ACC ← ACC + signed low 16×16 product | – | 1/– | R A |
//! | 21 / `15` | DIV | s,d | D ← quotient, REMAIN ← raw remainder (note 4) | – | 1/18 | R D |
//! | 22 / `16` | ABS | –,d | D ← abs(signed d), $80000000 survives | ZN, C=d31 | 1/2 | R |
//! | 23 / `17` | SH | s,d | D ← signed-count logical shift (note 2) | ZN, C=shift edge | 1/3 | R |
//! | 24 / `18` | SHLQ | a,d | D ← logical left by 32−a | ZN, C=d31 | 1/3 | R |
//! | 25 / `19` | SHRQ | q,d | D ← logical right by q | ZN, C=d0 | 1/3 | R |
//! | 26 / `1A` | SHA | s,d | D ← signed-count arithmetic shift (note 2) | ZN, C=shift edge | 1/3 | R |
//! | 27 / `1B` | SHARQ | q,d | D ← arithmetic right by q | ZN, C=d0 | 1/3 | R |
//! | 28 / `1C` | ROR | s,d | D ← rotate right by low 5 bits of s | ZN, C=d31 | 1/3 | R |
//! | 29 / `1D` | RORQ | q,d | D ← rotate right by q modulo 32 | ZN, C=d31 | 1/3 | R |
//! | 30 / `1E` | CMP | s,d | Flags from d−s | ZN,− | 1/3 | R |
//! | 31 / `1F` | CMPQ | i,d | Flags from d−i | ZN,− | 1/3 | R |
//! | 32 / `20` | SAT8 | –,d | D ← clamp signed d to 0…255 | ZN | 1/3 | R |
//! | 33 / `21` | SAT16 | –,d | D ← clamp signed d to 0…65535 | ZN | 1/3 | R |
//! | 34 / `22` | MOVE | s,B | D ← s | – | 1/2 | R W |
//! | 35 / `23` | MOVEQ | a,B | D ← a | – | 1/2 | W |
//! | 36 / `24` | MOVETA | s,B | Alt[B] ← s | – | 1/2 | R W |
//! | 37 / `25` | MOVEFA | Alt[A],B | D ← Alt[A] | – | 1/2 | R W |
//! | 38 / `26` | MOVEI | –,B | D ← long literal from P+2, P+4 (note 7) | – | 3+/3+ | W I |
//! | 39 / `27` | LOADB | s,B | D ← read byte at s (note 8) | – | 1/L | R W M |
//! | 40 / `28` | LOADW | s,B | D ← read word at s (note 8) | – | 1/L | R W M |
//! | 41 / `29` | LOAD | s,B | D ← read long at s | – | 1/L | R W M |
//! | 42 / `2A` | LOADP | s,B | D and HIDATA ← read phrase at s (note 8) | – | 1/L | R W M H |
//! | 43 / `2B` | LOAD | q,B | D ← read long at R14+4q | – | 1/L+2 | R W M |
//! | 44 / `2C` | LOAD | q,B | D ← read long at R15+4q | – | 1/L+2 | R W M |
//! | 45 / `2D` | STOREB | s,d | Write byte from d at s (note 8) | – | 1/S | R M |
//! | 46 / `2E` | STOREW | s,d | Write word from d at s (note 8) | – | 1/S | R M |
//! | 47 / `2F` | STORE | s,d | Write long d at s | – | 1/S | R M |
//! | 48 / `30` | STOREP | s,d | Write phrase HIDATA:d at s (note 8) | – | 1/S | R M H |
//! | 49 / `31` | STORE | q,d | Write long d at R14+4q | – | 2/S+2 | R M X |
//! | 50 / `32` | STORE | q,d | Write long d at R15+4q | – | 2/S+2 | R M X |
//! | 51 / `33` | MOVE PC | –,B | D ← P | – | 1/2 | W B |
//! | 52 / `34` | JUMP | s,cc | Conditional redirect to s after the slot | T | 1/J | R F B |
//! | 53 / `35` | JR | i,cc | Conditional redirect to P+2+2i after the slot | T | 1/J+1 | F B |
//! | 54 / `36` | MMULT | A,B | D ← dot product, advance MTXA (note 5) | ZN | 1/matrix | R W A M |
//! | 55 / `37` | MTOI | s,B | D ← mantissa/sign extraction (note 2) | ZN | 1/3 | R W |
//! | 56 / `38` | NORMI | s,B | D ← normalization shift count (note 2) | ZN | 1/3 | R W |
//! | 57 / `39` | NOP | –,– | No state change beyond fetch/PC | – | 1/– | – |
//! | 58 / `3A` | LOAD | s,B | D ← read long at R14+s | – | 1/L+2 | R W M |
//! | 59 / `3B` | LOAD | s,B | D ← read long at R15+s | – | 1/L+2 | R W M |
//! | 60 / `3C` | STORE | s,d | Write long d at R14+s | – | 2/S+2 | R M X |
//! | 61 / `3D` | STORE | s,d | Write long d at R15+s | – | 2/S+2 | R M X |
//! | 62 / `3E` | SAT24 | –,d | D ← clamp signed d to 0…16777215 | ZN | 1/3 | R |
//! | 63 / `3F` | PACK / UNPACK | a,d | D ← CRY field rearrangement (note 2) | – | 1/3 | R |
//!
//! #### DSP (Jerry) opcode map
//!
//! | Decimal / hex | Instruction | A, B | Result | Flags | Ticks / cycle | Hazards |
//! |---|---|---|---|---|---|---|
//! |  0 / `00` | ADD | s,d | D ← d+s | ZN,+ | 1/3 | R |
//! |  1 / `01` | ADDC | s,d | D ← d+s+C | ZN,+ | 1/3 | R F |
//! |  2 / `02` | ADDQ | q,d | D ← d+q | ZN,+ | 1/3 | R |
//! |  3 / `03` | ADDQT | q,d | D ← d+q | – | 1/3 | R |
//! |  4 / `04` | SUB | s,d | D ← d−s | ZN,− | 1/3 | R |
//! |  5 / `05` | SUBC | s,d | D ← d−s−C | ZN,− | 1/3 | R F |
//! |  6 / `06` | SUBQ | q,d | D ← d−q | ZN,− | 1/3 | R |
//! |  7 / `07` | SUBQT | q,d | D ← d−q | – | 1/3 | R |
//! |  8 / `08` | NEG | –,d | D ← 0−d | ZN,− | 1/3 | R |
//! |  9 / `09` | AND | s,d | D ← d AND s | ZN | 1/3 | R |
//! | 10 / `0A` | OR | s,d | D ← d OR s | ZN | 1/3 | R |
//! | 11 / `0B` | XOR | s,d | D ← d XOR s | ZN | 1/3 | R |
//! | 12 / `0C` | NOT | –,d | D ← complement d | ZN | 1/3 | R |
//! | 13 / `0D` | BTST | a,d | No data write | Z=(bit a of d is 0) | 1/3 | R |
//! | 14 / `0E` | BSET | a,d | D ← d with bit a set | ZN | 1/3 | R |
//! | 15 / `0F` | BCLR | a,d | D ← d with bit a clear | ZN | 1/3 | R |
//! | 16 / `10` | MULT | s,d | D ← unsigned low 16×16 product | ZN | 1/3 | R |
//! | 17 / `11` | IMULT | s,d | D ← signed low 16×16 product | ZN | 1/3 | R |
//! | 18 / `12` | IMULTN | s,d | ACC ← signed low 16×16 product | ZN of product | 1/3 flags | R A |
//! | 19 / `13` | RESMAC | –,B | D ← low 32 bits of ACC | – | 1/3 | W A |
//! | 20 / `14` | IMACN | s,d | ACC ← ACC + signed low 16×16 product | – | 1/– | R A |
//! | 21 / `15` | DIV | s,d | D ← quotient, REMAIN ← raw remainder (note 4) | – | 1/18 | R D |
//! | 22 / `16` | ABS | –,d | D ← abs(signed d), $80000000 survives | ZN, C=d31 | 1/2 | R |
//! | 23 / `17` | SH | s,d | D ← signed-count logical shift (note 2) | ZN, C=shift edge | 1/3 | R |
//! | 24 / `18` | SHLQ | a,d | D ← logical left by 32−a | ZN, C=d31 | 1/3 | R |
//! | 25 / `19` | SHRQ | q,d | D ← logical right by q | ZN, C=d0 | 1/3 | R |
//! | 26 / `1A` | SHA | s,d | D ← signed-count arithmetic shift (note 2) | ZN, C=shift edge | 1/3 | R |
//! | 27 / `1B` | SHARQ | q,d | D ← arithmetic right by q | ZN, C=d0 | 1/3 | R |
//! | 28 / `1C` | ROR | s,d | D ← rotate right by low 5 bits of s | ZN, C=d31 | 1/3 | R |
//! | 29 / `1D` | RORQ | q,d | D ← rotate right by q modulo 32 | ZN, C=d31 | 1/3 | R |
//! | 30 / `1E` | CMP | s,d | Flags from d−s | ZN,− | 1/3 | R |
//! | 31 / `1F` | CMPQ | i,d | Flags from d−i | ZN,− | 1/3 | R |
//! | 32 / `20` | SUBQMOD | q,d | D ← preserve MOD bits of d in d−q | ZN from D, borrow from d−q | 1/3 | R |
//! | 33 / `21` | SAT16S | –,d | D ← clamp signed d to −32768…32767 | ZN | 1/3 | R |
//! | 34 / `22` | MOVE | s,B | D ← s | – | 1/2 | R W |
//! | 35 / `23` | MOVEQ | a,B | D ← a | – | 1/2 | W |
//! | 36 / `24` | MOVETA | s,B | Alt[B] ← s | – | 1/2 | R W |
//! | 37 / `25` | MOVEFA | Alt[A],B | D ← Alt[A] | – | 1/2 | R W |
//! | 38 / `26` | MOVEI | –,B | D ← long literal from P+2, P+4 (note 7) | – | 3+/3+ | W I |
//! | 39 / `27` | LOADB | s,B | D ← read byte at s (note 8) | – | 1/L | R W M |
//! | 40 / `28` | LOADW | s,B | D ← read word at s (note 8) | – | 1/L | R W M |
//! | 41 / `29` | LOAD | s,B | D ← read long at s | – | 1/L | R W M |
//! | 42 / `2A` | SAT32S | –,d | D ← clamp using MAC high byte (note 3) | ZN | 1/3 | R A |
//! | 43 / `2B` | LOAD | q,B | D ← read long at R14+4q | – | 1/L+2 | R W M |
//! | 44 / `2C` | LOAD | q,B | D ← read long at R15+4q | – | 1/L+2 | R W M |
//! | 45 / `2D` | STOREB | s,d | Write byte from d at s (note 8) | – | 1/S | R M |
//! | 46 / `2E` | STOREW | s,d | Write word from d at s (note 8) | – | 1/S | R M |
//! | 47 / `2F` | STORE | s,d | Write long d at s | – | 1/S | R M |
//! | 48 / `30` | MIRROR | –,d | D ← reverse all 32 bits of d | ZN | 1/3 | R |
//! | 49 / `31` | STORE | q,d | Write long d at R14+4q | – | 2/S+2 | R M X |
//! | 50 / `32` | STORE | q,d | Write long d at R15+4q | – | 2/S+2 | R M X |
//! | 51 / `33` | MOVE PC | –,B | D ← P | – | 1/2 | W B |
//! | 52 / `34` | JUMP | s,cc | Conditional redirect to s after the slot | T | 1/J | R F B |
//! | 53 / `35` | JR | i,cc | Conditional redirect to P+2+2i after the slot | T | 1/J+1 | F B |
//! | 54 / `36` | MMULT | A,B | D ← dot product, advance MTXA (note 5) | ZN | 1/matrix | R W A M |
//! | 55 / `37` | MTOI | s,B | D ← mantissa/sign extraction (note 2) | ZN | 1/3 | R W |
//! | 56 / `38` | NORMI | s,B | D ← normalization shift count (note 2) | ZN | 1/3 | R W |
//! | 57 / `39` | NOP | –,– | No state change beyond fetch/PC | – | 1/– | – |
//! | 58 / `3A` | LOAD | s,B | D ← read long at R14+s | – | 1/L+2 | R W M |
//! | 59 / `3B` | LOAD | s,B | D ← read long at R15+s | – | 1/L+2 | R W M |
//! | 60 / `3C` | STORE | s,d | Write long d at R14+s | – | 2/S+2 | R M X |
//! | 61 / `3D` | STORE | s,d | Write long d at R15+s | – | 2/S+2 | R M X |
//! | 62 / `3E` | Reserved | –,– | No state change beyond fetch/PC (note 2) | – | 1/– | – |
//! | 63 / `3F` | ADDQMOD | q,d | D ← preserve MOD bits of d in d+q | ZN from D, carry from d+q | 1/3 | R |
//!
//! ### 2. ALU details and flag divergences
//!
//! - Signed shift counts use the entire 32-bit `s`. A negative count shifts
//!   left by its magnitude, a nonnegative count shifts right by that count.
//!   The carry is original bit 31 on the left path and original bit 0 on the
//!   right path, including count zero. A count of magnitude at least 32
//!   yields zero except on arithmetic right shifts, which fill all bits
//!   with the sign. Use the same rule for a quick shift by 32. The reference
//!   C code uses a host-width shift for the quick boundary. The documented
//!   count is 32 and host shift masking is not a hardware result.
//!   **Official / consensus for register shifts.** [1](#references) [2](#references)
//!   [4](#references) [5](#references) [6](#references)
//! - MTOI puts source bits 22..0 into result bits 22..0 and replicates
//!   source bit 31 into result bits 31..23. Source exponent bits are
//!   discarded. Thus source $3F800000 yields $00000000 and $BF800000 yields
//!   $FF800000. MAME instead inserts a hidden bit and negates negative
//!   significands. NORMI returns the index of the highest set source bit
//!   minus 23, or −32 for a zero source (MAME returns 0 for zero). The result
//!   is a two's-complement shift count. **Single-source (VJ) for the
//!   disputed cases.** [2](#references) [4](#references) [5](#references) [6](#references)
//! - For GPU opcode 63, A=0 packs and A=1 unpacks. The VJ/MAME decode
//!   unpacks for all nonzero A values, including the reserved values 2–31.
//!   PACK copies d[25:22]→D[15:12], d[16:13]→D[11:8], d[7:0]→D[7:0].
//!   UNPACK reverses those mappings. Zero every unassigned output bit.
//!   Preserve ZNC for both. **Official field layout / consensus decode and
//!   flags.** DSP opcode 62 is reserved. Model it as a one-word no-op
//!   without a trap (VJ and MAME). **Consensus baseline, silicon unknown.**
//!   [1](#references) [2](#references) [4](#references) [5](#references) [6](#references)
//! - Later annotations in the Software Reference give C results for many
//!   logical, bit, multiply, saturation, floating-point helper and matrix
//!   opcodes, and disagree about UNPACK flags and SAT16S.N. Use the flags
//!   in the tables for the baseline. In particular AND/OR/XOR/NOT,
//!   BSET/BCLR, MULT/IMULT/IMULTN, SAT, MIRROR, MTOI, NORMI and MMULT
//!   preserve C, and BTST preserves N and C. ABS on $80000000 produces
//!   Z=0, N=1 and C=1 (MAME leaves Z/C alone for that input). ADDC/SUBC take
//!   the carry/borrow of the entire operation, including an operand
//!   $FFFFFFFF plus carry-in, which must not be truncated to 32 bits
//!   before the carry/borrow calculation. **Consensus where the references
//!   agree / single-source (VJ) for the ABS and carry boundary divergences.**
//!   [2](#references) [4](#references) [5](#references) [6](#references) U-2828.
//!
//! ### 3. Modulo and MAC (both cores, DSP extensions)
//!
//! - ADDQMOD/SUBQMOD use the original d bits wherever `D_MOD` is one and
//!   the arithmetic result bits elsewhere. Z/N come from the merged
//!   result and C from the unmasked sum/borrow. A zero mask acts as the
//!   non-MOD instruction, an all-one mask changes only flags. The mask
//!   merges result bits after the full calculation. **Official.**
//!   [2](#references) [5](#references) [6](#references)
//! - The GPU accumulator wraps at 32 bits and the DSP accumulator wraps
//!   at 40 bits. IMULTN seeds it with a signed product (sign-extended on
//!   DSP), IMACN adds a signed product, and RESMAC copies the low 32 bits
//!   without clearing ACC. Ordinary MULT and IMULT produce only a GPR
//!   result in the baseline. `D_MACHI` exposes ACC[39:32] sign-extended to
//!   32 bits. A legal MAC chain begins with IMULTN, continues with IMACN
//!   and ends with RESMAC, issuing one instruction per tick when operands
//!   are ready. Interrupt recognition cannot split the chain. Atari warns
//!   against using any other next instruction after IMULTN or using any
//!   next instruction other than IMACN or RESMAC after IMACN. For illegal
//!   sequences, the reference applies each instruction's ordinary effect.
//!   **Official chain / consensus normal results.** [1](#references)
//!   [2](#references) [4](#references) [5](#references) [6](#references) U-2827/U-2831.
//! - SAT32S uses the signed ACC high byte and the old destination. The
//!   VJ/MAME result is $80000000 when the high byte is below −1, $7FFFFFFF
//!   when it is positive, and d for high byte −1 or 0. For the latter
//!   two cases, the manuals describe a full signed 40-bit clamp which
//!   would also clamp when d has the opposite sign. Keep the two cases
//!   visible in vectors (e.g. `ACC=$00_80000000` and `ACC=$FF_7FFFFFFF`).
//!   SAT16S uses the GPR alone and writes a signed, sign-extended result.
//!   **Consensus baseline / official divergence at the SAT32S boundary.**
//!   [1](#references) [2](#references) [5](#references) [6](#references) U-2828.
//!
//! ### 4. Divider (both cores, register or memory origin of code)
//!
//! This unit starts once its two operands are available. It runs in the
//! background for 16 ticks (two quotient bits per tick), with destination
//! writeback on cycle 18 before write-port contention. Hold off a consumer
//! of the quotient or a second DIV while the unit is busy. Reading REMAIN
//! is an MMIO load. Software must wait for division to finish before using
//! it. Preserve ZNC. DIVCTRL bit 0 selects unsigned 16.16 when set and
//! unsigned integer when clear. Revision 8 prints bit 1 for the DSP
//! register. Software Reference V10 and both emulators use bit 0. **Official
//! timing, official/consensus mode selection.** [1](#references) [2](#references)
//! [4](#references) [5](#references) [6](#references) U-2826.
//!
//! The raw remainder is the final 33-bit partial remainder truncated to
//! 32 bits. For in-range quotients it can be the mathematical remainder
//! or that remainder minus the divisor. A deterministic rule for every
//! input (including fixed-point overflow) is to use non-restoring binary
//! division: the signed 33-bit work register starts at zero in integer
//! mode, or the upper 16 bits of d in fixed-point mode. The shift register
//! starts at d in integer mode, or d shifted left 16 in fixed-point mode.
//! Compute 32 quotient bits using the serial recurrence. Each step shifts
//! both registers left, feeds the old shift register's top bit into the
//! work register, subtracts the divisor if the previous work value was
//! nonnegative and adds it otherwise, then writes 1 into the freed
//! quotient bit if the new work value is nonnegative (0 otherwise).
//! Discard overflow at each register's width. After the last step, deliver
//! the shift register and the raw work value. For divisor zero, this
//! returns $FFFFFFFF with d in REMAIN in integer mode. In fixed-point
//! mode use the recurrence, including sign changes as bits shift through
//! the 33-bit work register. REMAIN is the low 32 bits of d shifted left
//! by 16. MAME
//! returns the canonical positive remainder and uses $FFFFFFFF for
//! zero-divisor REMAIN. **Single-source (VJ, divider-model evidence) for
//! the raw and exceptional results.** [1](#references) [4](#references)
//! [5](#references) [6](#references) U-2826.
//!
//! **Production v2 divider erratum (Atari Tom/Jerry #25).** A second
//! divide issued less than 16 ticks after its producer and using the first
//! quotient directly can miscompute if the divider never idles for a tick.
//! An intervening dependent instruction forces the required wait. VJ and
//! MAME compute normal independent results for this sequence. The wrong
//! quotient/remainder and exact phase boundary are unknown. **Official
//! trigger / consensus fallback.** [1](#references) [4](#references)
//! [5](#references) [6](#references) U-2826.
//!
//! ### 5. Matrix engine (both cores, local SRAM)
//!
//! MMULT always reads packed coefficients from **bank 1** starting at A,
//! independent of REGPAGE and IMASK. For element j starting at zero, read
//! R[A+floor(j/2)] in bank 1, using its low half on even j and high half on
//! odd j. Multiply that signed half by the signed low half of the 32-bit
//! local SRAM row at MTXA. Sum the products and write the low 32 bits to
//! active R[B]. Update flags only for the final result. MTXC supplies
//! the count (documented 3–15) and the stride (bit 4 clear: +4 bytes,
//! set: +4×count bytes). The baseline advances MTXA after every element,
//! including the last, wrapping the low 12 bits in the matrix window.
//! MAME reads the same elements for an in-range one-shot operation but
//! does not write back MTXA. **Official layout / single-source (VJ) live
//! address counter.** [1](#references) [2](#references) [4](#references)
//! [5](#references) [6](#references)
//!
//! **Production v2 Jerry #6.** MTXA is restricted to the low 4 KiB
//! ($F1B000–$F1BFFF), although ordinary DSP accesses span 8 KiB. GPU MTXA
//! uses $F03000–$F03FFF. The injected MAC sequence occupies ordinary issue and the local data
//! path until writeback. It excludes interrupts and stalls on host access
//! to that core's local memory path. Atari describes a one-product-per-tick burst.
//! Its timing is a setup plus a pipelined stream of N memory/MAC steps and
//! final writeback. The pinned VJ timing analysis estimates about two
//! ticks per element including SRAM service, plus setup. Fixed setup
//! and DSP turnaround are unverified. The VJ baseline exposes the GPR
//! result and leaves the separately visible ACC intact. The manual
//! describes an internal MAC sequence implying a DSP high byte update.
//! Include both consecutive MMULTs and an MMULT followed by `D_MACHI` or
//! RESMAC in trace comparisons. Counts 0–2 are unspecified by Atari
//! (VJ uses the raw count). Sequences whose register list runs past R31
//! have no safe reference result. **Official window and issue constraints /
//! single-source timing estimate and ACC baseline.** [1](#references)
//! [2](#references) [4](#references) [5](#references) [6](#references)
//! [7](#references) U-2827.
//!
//! ### 6. Pipeline, readiness and arbitration for the register file
//!
//! Instruction fetch feeds a two-longword queue. Decode precedes the
//! operand-read, compute and writeback stages. A ready scalar ALU
//! instruction usually issues in one tick. Track pending results
//! by physical register and bank. An instruction reading a pending GPR
//! or condition flag waits until its producer supplies the value. A
//! back-to-back dependent ordinary ALU pair or ALU/conditional branch
//! usually inserts one tick. ADDC/SUBC use the same flag dependency.
//! Memory loads and divides can continue while unrelated instructions
//! issue. Writeback can share a register port with a read at the same
//! address or an unused read port. Otherwise, when both ports read
//! different addresses or multiple completion sources collide, dedicate a
//! tick to writeback. Keep pending writes ordered by resource eligibility,
//! without treating a write-only destination as a read hazard (note 10).
//! For computed load/store addressing, the scoreboard compares the base
//! and A, even when A is an immediate and its raw encoding matches a
//! pending register number. **Official interlock rules / single-source
//! (VJ timing analysis) for raw A aliasing and detailed port timing.**
//! [1](#references) [2](#references) [7](#references) U-2820/U-2821.
//!
//! ### 7. Control flow and prefetch errata
//!
//! B supplies `cc` for JUMP/JR: bit 0 requires Z clear, bit 1 requires Z
//! set, bit 2 requires the selected flag clear, bit 3 requires it set,
//! and bit 4 selects N instead of C. All enabled predicates must pass.
//! The selector alone tests nothing. Contradictory pairs always fail.
//! Untaken branches issue in one tick with no redirect cost. A taken
//! branch latches its target before executing the instruction at P+2
//! and redirects only after that slot. It does not expose an IRQ
//! boundary between the two. The slot is on the sequential path, including
//! for a failed condition. On a taken local-to-local branch, allow two
//! refill ticks for JUMP and three for JR after the slot in the VJ timing
//! estimate. The manual's general budget is three local wait ticks,
//! with JR one tick slower than JUMP in the opcode description. External
//! targets require a granted fetch. **Official semantics / single-source
//! (VJ timing analysis) refill estimate.** [1](#references) [2](#references)
//! [4](#references) [5](#references) [6](#references) [7](#references) U-2820/U-2822.
//!
//! MOVEI consumes three 16-bit words: opcode, immediate low half, immediate
//! high half. Its sequential next PC is P+6, its minimum issue footprint
//! is three ticks, and a starved queue adds fetch delays. IRQ recognition
//! is deferred until both literals have been fetched. MOVE PC returns P
//! in an ordinary stream. Atari prohibits MOVEI and MOVE PC in a jump
//! slot and back-to-back branches in a taken pair. On a taken branch with
//! a MOVEI slot, the redirect can supersede the literal fetch address.
//! MOVE PC may see an unreliable address and back-to-back redirects are
//! unspecified. Use ordinary sequential slot literal/PC behavior in the
//! baseline. Keep processing of nested transfers bounded.
//! **Official restrictions / single-source (VJ) for observable slot
//! baseline.** [1](#references) [2](#references) [4](#references)
//! [5](#references) U-2822/U-2831.
//!
//! **Production v2 Tom/Jerry #14 and #15.** A first external instruction
//! of MOVEI in single-step mode can empty the queue and step incorrectly.
//! JUMP/JR issued from an external stream can leave invalid prefetched
//! words, even when the target is local. This affects both cores. From local SRAM a branch can redirect to
//! an external stream and pay external refill latency. Reference
//! emulators use orderly fetches for external branches. The exact corrupt
//! words and trigger phases are unknown. **Official restrictions /
//! consensus external-branch fallback.** [1](#references) [2](#references)
//! [4](#references) [5](#references) [6](#references) U-2822.
//!
//! ### 8. Data operations, latency and external execution
//!
//! - On either core, address computation uses byte addresses with wrapping
//!   32-bit addition. The system bus sees A23..A0. Opcode A is the address
//!   register (or the index/quick field). B is the value register, even
//!   though assembly prints the store's value before the address. External
//!   byte/word loads zero-extend and stores select the low 8/16 data bits.
//!   For own SRAM, use the containing long for LOADB/LOADW and write a
//!   whole long for STOREB/STOREW. VJ places only the masked low 8/16 bits
//!   in that local row. MAME writes all 32 bits. Both load the entire row.
//!   The local SRAM correction applies only to the issuing core's SRAM,
//!   and does not change remote register, RAM or device decode. **Official
//!   widths / consensus local loads / single-source (VJ) local store
//!   values.** [1](#references) [2](#references) [4](#references)
//!   [5](#references) [6](#references) U-2824.
//! - Longs are specified for 4-byte alignment, words for 2, phrases for 8.
//!   VJ aligns GPU plain LOAD to 4, local GPU indexed longs to 4, and all
//!   DSP longs to 4. It forwards unaligned external GPU indexed longs and
//!   plain stores without clearing the address bits. Its DSP external
//!   word ops clear bit 0. For GPU local STOREW VJ clears bit 0 before its
//!   raw long access, and STOREB forwards all the low bits. For these
//!   two local store opcodes, use the containing SRAM row as the documented
//!   32-bit-path behavior, with the VJ masked value. The exact misaligned
//!   cases require silicon traces. **Official valid alignment / single-source
//!   (VJ) for the external compatibility behavior.** [1](#references)
//!   [2](#references) [4](#references) [5](#references) [6](#references) U-2824.
//! - External GPU phrases transfer as one logical 64-bit bus operation,
//!   with the high long in HIDATA and low long in the GPR. In the console's
//!   normal big-endian organization, high is at the lower byte address.
//!   Use the arbiter's sub-cycles for narrow devices. VJ masks STOREP's
//!   address to a phrase boundary and forwards LOADP's external address.
//!   It represents the data as two long accesses. Atari describes only a
//!   single 32-bit SRAM access for a local phrase. MAME loads/stores the
//!   containing long via the GPR and leaves HIDATA alone. VJ instead aligns
//!   to 8 and transfers both SRAM rows like an external phrase. Use that
//!   split-row value baseline for local LOADP/STOREP, and charge local
//!   service only. **Official external width / single-source (VJ) local
//!   values and external misalignment.** [1](#references) [2](#references)
//!   [4](#references) [6](#references) U-2824/U-2825.
//! - A core's own address space also holds board devices on its local bus:
//!   the blitter registers ($F02200–$F0229F) for the GPU, Jerry's audio
//!   registers ($F1A124–$F1AFFF) and the wave ROM for the DSP. These use
//!   the local slot and its latency, never the gateway (consensus of the
//!   register maps and the VJ timing analysis). Atari's own JPEG decoder
//!   polls `B_CMD` and overwrites the loaded register at once, which is
//!   safe for a local load and would trip note 10 as an external one.
//!   [1](#references) [2](#references) [7](#references)
//! - In the table, `L` is load writeback at cycle 3 or 4 from local RAM,
//!   or a grant-dependent completion for external loads. `S` is store
//!   visibility after the local RAM service or the external write cycle,
//!   with no GPR writeback. A local plain store can occupy its local slot
//!   for about two ticks. All indexed forms add two ticks before the data
//!   request, with the indexed store using a second issue tick to read its
//!   data. Local indexed loads write back on cycle 5 or 6. Issue is distinct
//!   from access and retirement. One local transfer may be pending. Two
//!   external loads can be outstanding, subject to gateway backpressure.
//!   Preserve ordering through the gateway: every store, also a local or
//!   indexed one, waits for older external loads (the GPU code of a released
//!   3D engine reuses the stored register right away), and later accesses wait on a busy
//!   gateway. A load waits for an older load into the same register, also
//!   when the older one is external and the newer one is local: the Jaguar CD
//!   boot code's I²S handler reads a serial register and then its own
//!   return address into one register.
//!   The DSP erratum in note 12 applies separately. **Official
//!   stage timings and queue bounds / single-source (VJ timing analysis)
//!   local-store estimate.** [1](#references) [2](#references) [7](#references) U-2820.
//! - When a request is external, submit the master, physical byte address,
//!   width and fetch/read/write type to the bus arbiter. The result becomes
//!   available on acknowledgment plus the local return/writeback stage.
//!   No request may replace an in-progress memory cycle. Account for
//!   grants, wait states, device width, refresh, other masters and CPU/GPU
//!   local-bus contention. In the local path, host I/O beats returned
//!   external program data, operand transfers, then program fetch.
//!   External execution fetches paired words through the gateway and can
//!   starve on grants or a full data path. As a calibration point, VJ's
//!   published GPU netlist-model experiment observed result availability
//!   at 7+D ticks from issue for the test's prearranged ownership, where
//!   D is the modeled external response delay (D=2 gives 9 ticks).
//!   This measurement applies to the modeled GPU and its response delay. **Official bus interface /
//!   single-source (VJ timing analysis and simulation) for phasing.**
//!   [1](#references) [2](#references) [7](#references) U-2820/U-2829.
//!
//! ### 9. Interrupt entry and latency
//!
//! GPU source numbers 0–4 are host, Jerry, video timing, Object Processor
//! and Blitter. DSP sources 0–5 are host, I²S, timer 1, timer 2, external 0
//! and external 1. At an eligible running boundary with IMASK clear,
//! choose the highest-numbered enabled pending latch, set IMASK and switch
//! to bank 0. Subtract four from bank-0 R31 and store the restart address
//! minus two there as an ordinary long transfer. The restart address is
//! the next opcode, after any consumed MOVEI literals or taken redirect.
//! For example, an IRQ between a taken jump pair and its target saves
//! target−2, and one just after MOVEI saves the address of its high
//! literal. Set PC and bank-0 R30 to SRAM base + 16×source in the VJ/MAME
//! baseline. The hardware manual specifies that R30 is clobbered but does
//! not promise its intermediate values. The interrupt preserves the other
//! bank, ALU flags and source enables and leaves the latch set until
//! acknowledged. There is no dedicated return opcode. The handler restores
//! flags, clears IMASK, adds two to the saved value and branches with a
//! delay slot. **Official entry, priority, and saved-PC convention /
//! consensus final R30.** [1](#references) [2](#references) [4](#references)
//! [5](#references) [6](#references)
//!
//! Sample IRQs at eligible boundaries. Ready non-atomic code can accept
//! one before its next issue. MOVEI literal consumption, the MAC chain,
//! MMULT and a branch plus its slot hold off recognition until their
//! protected window ends. In a cycle model, entry also spends injected
//! instruction cycles, stack service and a fresh vector fetch. The VJ
//! timing analysis estimates about 4–6 ticks for injected entry work plus
//! vector refetch, and external R31 adds bus-dependent delay. Its normal
//! functional paths enter without modeling those cycles. VJ drops GPU
//! input asserts while stopped or in step mode, but DSP external/peripheral
//! lines can latch while stopped without vectoring. VJ gates DSP FORCEINT0
//! on GO. Keep existing latches subject to their own clear rules. These
//! halt/step cases and sub-instruction IRQ phase are unverified on hardware.
//! **Official atomicity / single-source (VJ) timing and stopped-core
//! distinctions.** [1](#references) [2](#references) [4](#references)
//! [5](#references) [7](#references) U-2820/U-2823/U-2830.
//!
//! ### 10. Scoreboard errata (production v2 Tom and Jerry)
//!
//! **Atari Tom/Jerry #2 — indexed-store data.** For opcodes 49, 50, 60 and
//! 61 the store data is read on a later tick without a readiness check.
//! An in-flight DIV or external load can leave the old value on that read.
//! Ordinary ALU, MOVE and local-load results reach the port in time.
//! Address registers retain protection. VJ documents a further alias: if
//! the base or raw A names the producer's destination, the address check
//! waits for it (including a raw quick field of zero naming R0, even
//! though the offset is 32). VJ models the stale quotient only for the
//! adjacent DSP-local instruction pair. A delayed or GPU case is described
//! by Atari but needs controlled traces for its exact window. **Official
//! hazard / single-source (VJ) alias and baseline coverage.** [1](#references)
//! [3](#references) [5](#references) [7](#references) U-2821.
//!
//! **Atari Tom/Jerry #13 — write-after-write.** A writer that never reads
//! its destination can complete before an older in-flight write to the
//! same physical register, leaving the older result when it finally
//! arrives. Inserting a read dependency prevents the collision. VJ
//! reproduces an immediately adjacent external load followed by a
//! write-only overwrite decoded from the core's local SRAM. It covers
//! RESMAC, MOVE, MOVEQ, MOVEFA, MOVEI, MOVE PC, MTOI and NORMI in this
//! path. MOVE/MTOI/NORMI reading the same active register as source are
//! interlocked. The alternate bank read in MOVEFA is a different physical
//! source. A later load/store is separately gated by the memory gateway.
//! Other WAW result pairs remain timing dependent. **Official hazard /
//! single-source (VJ) adjacent case.** [1](#references) [3](#references)
//! [4](#references) [5](#references) U-2821.
//!
//! ### 11. GPU-only external gateway errata (production Tom v2)
//!
//! **Atari Tom #16.** HIDATA has no scoreboard protection. Back-to-back
//! STOREP can race writes of the next high long. All external loads can
//! alter HIDATA, so a handler performing even a non-phrase external load
//! can clobber the interrupted LOADP's high word. In the VJ/MAME baseline,
//! ordinary loads preserve HIDATA. The clobber value and phase other than
//! LOADP are unknown. **Official hazard / consensus functional fallback.**
//! [1](#references) [2](#references) [3](#references) [4](#references)
//! [6](#references) U-2825.
//!
//! **Atari Tom #24.** While OP is active, a higher-priority master (GPU
//! DMAEN or Blitter BUSHI) can interrupt the OP between the second and
//! third header phrases and corrupt its line-buffer address. Honor the
//! scheduler's request priority. Artifact generation belongs to the OP
//! device. **Official.** [1](#references) [3](#references) U-2829.
//!
//! ### 12. DSP-only external bus errata (production Jerry v2)
//!
//! - **Atari Tom #12 / Jerry #3.** A one-tick Jerry grant, or a request
//!   issued one cycle after a previous request while its grant is still
//!   visible, can latch wrong external write data. Atari's software
//!   warning says to precede an external DSP store with a completed
//!   external load and consume its result to force the wait. The failure
//!   can be intermittent. Waiting long enough for Jerry to release the bus
//!   is another documented workaround. The references run orderly
//!   transfers for this case. **Official trigger / consensus fallback.**
//!   [1](#references) [2](#references) [3](#references) [5](#references)
//!   [6](#references) U-2829.
//! - **Atari Hardware Bugs & Warnings DSP DMAEN.** An external load/store
//!   with DSP FLAGS.DMAEN set can hang the DSP and require reset. Keep it
//!   clear in normal code. The restriction concerns external traffic. The reference does not model this lockup. **Official
//!   external restriction / single-source (VJ) functional fallback.**
//!   [2](#references) [3](#references) [7](#references) U-2829.
//! - **Atari Jerry #2.** An external master reading $F1A000–$F1FFFF needs
//!   MEMCON1.IOSPEED=3 (six clocks). The data is valid for one tick and
//!   is not latched at the DSP itself. Local DSP reads are unaffected.
//!   **Official.** Jerry #4/#5 and Tom #21 describe incorrect long-transfer
//!   size/masking on a 32-bit host interface, outside retail Jaguar's
//!   16-bit Jerry bus. Do not apply those host-interface faults to ordinary
//!   console 32-bit RISC operands. **Official.** [1](#references) U-2829.
//!
//! ### 13. Host I/O latch and stop errata (production v2, both cores)
//!
//! In normal 16-bit big-endian host I/O, a read at long-aligned address X
//! takes an internal 32-bit snapshot, returns the high half and latches
//! the low half. X+2 reads the latched low half. A write to X latches the
//! high half. X+2 combines and commits both halves. Both transfers are in
//! ascending address order. Tom also offers a 32-bit write-only alias
//! at +$8000 for masters that support it. Jerry uses the ordinary aperture.
//! The 68000 reverse write ordering of CLR.L and predecrement MOVE.L can
//! commit bad data in $F02000–$F07FFF and $F1A000–$F1F000 (Atari warning).
//! **Official.** [1](#references) [2](#references) [3](#references) [9](#references)
//!
//! **Atari Tom/Jerry #23.** Only the local processor can reliably clear
//! its GO bit while running, especially with interrupts active. The
//! normal shutdown sequence signals the local processor and lets it stop
//! itself. The baseline accepts an external clear and stops. A hardware
//! failure model needs a measured trigger/output. **Official hazard /
//! consensus fallback.** [1](#references) [2](#references) [3](#references)
//! [4](#references) [5](#references) [6](#references) U-2830.
//!
//! ### 14. FLAGS store and bank-transition erratum (production v2)
//!
//! A self-issued FLAGS store can be in flight while following operands
//! are already read. Atari v8 requires at least one filler instruction.
//! The Software Reference budgets two fillers for plain stores and four
//! for indexed ones. VJ preserves the old bank for the next instruction's
//! source and destination operands, then changes to the new bank. A
//! FLAGS load right after an ALU instruction returns that instruction's
//! flags: a released RNC unpacker emulates the 68000 byte carry with
//! `ADD`, `LOAD FLAGS`, `STORE FLAGS`. Host
//! writes select the bank immediately. In a taken pair following a
//! FLAGS store, JUMP latches its target from the old bank and the slot
//! uses the new bank. When the slot itself stores FLAGS, the target
//! starts in the new bank. Defer recognition of IRQs enabled by an IMASK
//! clear past the retiring store, and past the redirect in either taken
//! pair. VJ updates readable ALU flag bits and latch clears at the store
//! itself. The longer ALU-visibility window in the manuals remains a
//! hardware qualification question. The same issue applies to active
//! bank and flags during a local IRQ return. **Official programming
//! constraint / single-source (VJ) bank and interrupt baseline.**
//! [1](#references) [2](#references) [3](#references) [4](#references)
//! [5](#references) U-2823.
//!
//! ### 15. Illegal sequences and unconfirmed production reports
//!
//! Atari prohibits MMULT immediately after a memory instruction. The v8
//! errata also record reports of jump plus indexed load/store failing
//! with interrupts enabled, a jump directly to MMULT failing without a
//! filler, successive MMULTs needing two intervening instructions, MMULT
//! in a branch slot failing, and an ISR-return slot clearing IMASK
//! sometimes exposing the old bank at the target. These concern the two
//! cores' normal local execution path. Per-stepping and external-stream
//! outcomes are unknown. The manuals also give a valid
//! jump/FLAGS-store return idiom. Keep that baseline working per note 14
//! and use the ordinary sequential semantics for remaining undefined
//! combinations pending traces. **Official prohibition / single-source
//! reports and VJ fallback.** [1](#references) [2](#references) [7](#references)
//! U-2822/U-2823/U-2827/U-2831.
//!
//! ### 16. Trace boundaries for implementation and verification
//!
//! Compare core retirement records (variant, tick, opcode PC and word,
//! consumed literal words, read/write bank, visible writes, flags,
//! accumulator/divider results, next address, IRQ boundary) and separate
//! bus records (owner, tick, request/acknowledgment, physical address,
//! width, lanes, and data). Retain the issue, service and writeback order
//! across scheduler pauses. For each timing erratum vary instruction
//! residency and data address space independently, along with producer
//! distance, register aliases, competing masters and IRQ phase. Record
//! CTRL versions, board/region, arbiter configuration and reference
//! options. Emulator agreement can settle architectural results. Silicon
//! corruption and cycle counts require hardware qualification.
//! **Verification method based on the published pipeline and reference
//! timing model.** [1](#references) [2](#references) [7](#references)
//!
//! The debugger counts ordinary results at writeback, stores at completion
//! and instructions with no deferred result at issue. A branch is one
//! retirement. The branch-and-slot command waits for the sequential slot's
//! retirement, including an untaken branch. The first exclusive stop cut
//! wins. Ordinary breakpoints and watches take precedence over a step
//! completion at the same cut. An interrupt that intervenes before the
//! requested retirement selects handler entry as the stepping boundary.
//! These host-side stops use the exclusive cuts defined by ADR-0013.
//!
//!
//! ### 17. Reset and MMIO readback comparison
//!
//! VJ resets to local SRAM base, stopped, active bank 0, with cleared
//! GPRs/ALU flags/MAC/remainder, DIVCTRL=0, `D_MOD=$FFFFFFFF`, and big-endian
//! controls. The production version is 2. Its GPU CTRL reset value is
//! $2800 (`BUS_HOG` also reads one at reset in that reference). The
//! reference backs nominally write-only MTXC, MTXA, END and `D_MOD` with
//! readable state. It exposes the GPU register file at $F02000–$F020FF
//! by long reads, bank 0 then bank 1, with no corresponding register-file
//! writes in its GPU handler. Atari specifies control fields and intended
//! idle PC programming. The normal VJ path also accepts running PC writes.
//! The reference models instruction/data paths predominantly big-endian.
//! The hardware's uninitialized SRAM and cold/warm reset residue need
//! measurement. Any chosen uninitialized-state fallback must be
//! deterministic. **Single-source (VJ) reset and readback / official
//! version and endianness fields.** [1](#references) [2](#references)
//! [4](#references) [5](#references) U-2830.
//!
//! ## Known unknowns
//!
//! - U-2820 — Exact issue, completion, writeback and interrupt-entry timing.
//! - U-2821 — Scoreboard register aliasing and stale-data/writeback windows.
//! - U-2822 — External branch/prefetch corruption and single-step MOVEI.
//! - U-2823 — FLAGS retirement and IRQ/return bank selection by phase.
//! - U-2824 — Per-op alignment and subword/phrase access to local and external memory.
//! - U-2825 — GPU HIDATA clobber/latching and successive phrase timing.
//! - U-2826 — Divider remainder and back-to-back fault by clock phase.
//! - U-2827 — Matrix timing, MAC visibility and out-of-range matrix operands.
//! - U-2828 — ALU flags, SAT32S boundary, quick-shift and helper edge cases.
//! - U-2829 — DSP grant/priority and host-cycle errata.
//! - U-2830 — Reset state, MMIO readback and stopped-core controls.
//! - U-2831 — Illegal opcode/sequence behavior on production silicon.
//!
//! ## References
//!
//! 1. Martin Brennan, Tim Dunn and John Mathieson, Atari Corp.,
//!    [Jaguar Technical Reference Manual — Tom & Jerry, revision 8](https://hillsoftware.com/files/atari/jaguar/jag_v8.pdf)
//!    (Hill Software mirror, dated 28 February 2001), pp. 6–10, 32–61,
//!    83–89, 97–111, 130–141.
//! 2. Atari Corp., [Jaguar Software Reference Manual — Tom & Jerry, version 10.0](https://www.mirari.fr/f3rV)
//!    (Stephen Moss restoration, 20 December 2021, additions by 42Bastian
//!    dated 2 May 2024), pp. 34–55, 82–106. The original Atari text and
//!    later annotations are identified by their context in that edition.
//! 3. Atari Corp., [Hardware Bugs & Warnings](https://asterick.github.io/jag-docs/architecture/hardware-bugs.html)
//!    (26 April 1995, Atari Jaguar Developer Reference transcription),
//!    GPU/DSP entries and miscellaneous host-write warning.
//! 4. [Virtual Jaguar libretro v3.16.0, GPU](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/tom/gpu.c):
//!    `src/tom/gpu.c:712–794, 1222–1270, 1348–1525, 1552–1794,
//!    1822–1895, 2960–3090, 3178–3243, 3287–4217`.
//! 5. [Virtual Jaguar libretro v3.16.0, DSP](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/jerry/dsp.c):
//!    `src/jerry/dsp.c:222–263, 329–430, 995–1113, 1217–1430,
//!    1452–1584, 1662–1724, 3052–3792, 4938–5167`.
//!    `src/jerry/dsp_exec_untimed.h:18–271`.
//!    `src/jerry/dsp_acc40.h:1–44`, `src/tom/risc_div.h:1–66` at
//!    revision `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`.
//! 6. [MAME Jaguar GPU/DSP device](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/devices/cpu/jaguar/jaguar.cpp):
//!    `src/devices/cpu/jaguar/jaguar.cpp:267–404, 553–622, 630–1347,
//!    1362–1590` at revision `492ba87b59b1c76884736f05c209c36cf4d59270`.
//! 7. [Virtual Jaguar libretro v3.16.0, pipeline analysis](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/docs/gpu-timing-spec.md):
//!    `docs/gpu-timing-spec.md:61–251, 254–365, 425–433, 483–506`.
//!    [errata comparison](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/docs/jtrm-errata.md)
//!    `docs/jtrm-errata.md:150–200, 233–280, 284–347`.
//! 8. [Virtual Jaguar libretro v3.16.0, reference options](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/libretro_core_options.h)
//!    `libretro_core_options.h:133–884`. Stock-accuracy overrides follow
//!    [TopEmu's Jaguar clean-room settings](https://github.com/Tower-of-Power/topemu/blob/main/docs/process/CLEAN-ROOM.md#atari-jaguar-reference-settings-and-sources).
//! 9. [Virtual Jaguar libretro v3.16.0, host bus](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/core/jaguar.c)
//!    `src/core/jaguar.c:733–805, 1095–1268`, `src/core/jaguar.h:60–64`.
//!    `docs/jtrm-clocks-timing.md:11–24`.
//! 10. [Best Electronics, Atari parts catalog addendum](https://best-electronics-ca.com/addendum.htm),
//!     p. 198 entries for the Jaguar ASICs (package markings).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod bus;
mod cpu;
mod decode;
mod disasm;
mod state;

pub use bus::{Bus, Kind, Request, Width};
pub use cpu::{
    Commit, Cpu, DebugFaults, DebugFlowFault, DebugTick, Issue, PlayAccess, PlayCache, PlayMemory,
    PlayReply, PlayStep, PlayStop, Tick, Transfer,
};
pub use decode::{Decoded, Op, decode};
pub use disasm::{Disassembly, disassemble};
pub use state::{Continuation, State, Variant};
