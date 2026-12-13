// SPDX-License-Identifier: MPL-2.0
//! # MC68000 instruction execution: addressing modes, opcode map and bus sequences
//!
//! Spec sections 4, 5 (except 5.2.1 and 5.3, which live in `alu.rs`,
//! `data.rs` and `control.rs`) and 6.1. The generated tables in the crate
//! root (`tables.rs`, generated from `microprogram.json`) encode these
//! sequences; this header is their specification.
//! ## 4. Addressing Modes (All 12 Modes)
//!
//! Effective addresses are encoded by a 6-bit `<ea>` field (`mode[5:3]`, `reg[2:0]`). In `MOVE`, the destination `<ea>` has `reg` and `mode` **swapped**: `reg` is in bits `11:9` and `mode` is in bits `8:6`.
//!
//! Category membership used by §5.2 (`official`, `MC68000UM` programmer's model):
//!
//! | Category | Members |
//! |---|---|
//! | Data | `Dn`, and every memory mode, including both PC-relative modes and immediate. **Not** `An`. |
//! | Memory | Every mode except `Dn` and `An`. |
//! | Alterable | `Dn`, `An`, `(An)`, `(An)+`, `-(An)`, `(d16,An)`, `(d8,An,Xn)`, absolute short, absolute long. **Not** PC-relative and **not** immediate. |
//! | Data Alterable | `Dn` plus the alterable memory modes. **Not** `An`, **not** PC-relative, **not** immediate. |
//! | Control | `(An)`, `(d16,An)`, `(d8,An,Xn)`, absolute short, absolute long, `(d16,PC)`, `(d8,PC,Xn)`. **Not** `Dn`, `An`, postincrement, predecrement, or immediate. |
//! | Memory Alterable | Alterable without `Dn` and `An`. |
//!
//! When two opcode rows could match the same word, the more specific row wins: immediate-to-`SR` / `CCR` before the general immediate; `MOVEA` before `MOVE`; `CMPM` before `EOR`; mode-7 register field `101`–`111` is always illegal.
//!
//! ### 4.1 Complete Addressing Mode Encoding & Semantics
//!
//! | # | Mode | Reg | Syntax | Category | Ext Words | FC Space | Effective Address / Value Calculation |
//! |---|---|---|---|---|---|---|---|
//! | 0 | `000` | `0–7` | `Dn` | Data, Data Alterable, Alterable | 0 | — | Data register `Dn` |
//! | 1 | `001` | `0–7` | `An` | Alterable only | 0 | — | Address register `An` (`.W` or `.L` only; `.B` illegal). Not Data, not Memory, not Control. |
//! | 2 | `010` | `0–7` | `(An)` | Control, Memory, Alterable | 0 | Data | `EA = An` |
//! | 3 | `011` | `0–7` | `(An)+` | Memory, Alterable | 0 | Data | `EA = An`; after access, `An ← An + step`, where `step = 4` (`.L`), `2` (`.W`), or `1` (`.B` for `A0–A6`), **`2` (`.B` for `A7`!)** |
//! | 4 | `100` | `0–7` | `-(An)` | Memory, Alterable | 0 | Data | `EA = An - step` (`step` as above, **`2` for `.B` on `A7`**). The bus uses that `EA`. Committing the new `An` is a separate event (§4.4). |
//! | 5 | `101` | `0–7` | `(d16,An)` | Control, Memory, Alterable | 1 | Data | `EA = An + sign_ext32(ext_word)` |
//! | 6 | `110` | `0–7` | `(d8,An,Xn.s)` | Control, Memory, Alterable | 1 | Data | `EA = An + index_val + sign_ext32(ext_word[7:0])` (see §4.2) |
//! | 7 | `111` | `000` | `(xxx).W` | Control, Memory, Alterable | 1 | Data | `EA = sign_ext32(ext_word)` (`$000000–$007FFF` or `$FF8000–$FFFFFF`) |
//! | 8 | `111` | `001` | `(xxx).L` | Control, Memory, Alterable | 2 | Data | `EA = (ext_word_hi << 16) | ext_word_lo` |
//! | 9 | `111` | `010` | `(d16,PC)` | Control, Memory (non-alterable) | 1 | **Program** | `EA = PC_ext + sign_ext32(ext_word)` where `PC_ext` is the address of the extension word (`P + 2`, or `P + 4` after immediate/MOVEM mask) |
//! | 10 | `111` | `011` | `(d8,PC,Xn.s)` | Control, Memory (non-alterable) | 1 | **Program** | `EA = PC_ext + index_val + sign_ext32(ext_word[7:0])` |
//! | 11 | `111` | `100` | `#<data>` | Memory (non-alterable) | 1 (`.B`/`.W`) or 2 (`.L`) | Program (ext) | `.B`: low byte `ext_word[7:0]` (high byte ignored); `.W`: `ext_word`; `.L`: `(ext_hi << 16) | ext_lo` |
//! | — | `111` | `101–111` | *(illegal)* | — | — | — | Always illegal instruction (vector 4). |
//!
//! ### 4.2 Brief Extension Word Format (Modes `110` and `111/011`)
//!
//! | Bits | Field | Meaning on MC68000 |
//! |---|---|---|
//! | 15 | `D/A` | `0` = Index register is `Dn`; `1` = Index register is `An` |
//! | 14–12 | `Reg` | Register number `0–7` |
//! | 11 | `W/L` | `0` = Sign-extend low 16 bits of index register to 32 bits; `1` = Use full 32-bit index register |
//! | 10–8 | `000` | **Ignored on MC68000** (scale factor / full extension word bits exist only on 68020+; MC68000 treats bits `10:8` as don't-care and never traps on nonzero values!) (`official`, `MC68000PRM §2.2`; `consensus`, `fx68k@0602ee4:fx68k.sv:1287,2008`) |
//! | 7–0 | `d8` | Signed 8-bit displacement, sign-extended to 32 bits |
//!
//! ### 4.3 Effective Address Bus-Cycle Micro-Op & Timing Table
//!
//! Notation used throughout this spec:
//! - `n` = 2-clock internal idle microcycle
//! - `np` = 4-clock Program read (extension word fetch or instruction prefetch)
//! - `nr` / `nR` = 4-clock Data read (word/byte, or LSW `nr` / MSW `nR` of a longword)
//! - `nw` / `nW` = 4-clock Data write (word/byte, or LSW `nw` / MSW `nW` of a longword)
//!
//! | `<ea>` Mode | Read `.B`/`.W` Clocks `(r/w)` | Read `.B`/`.W` Micro-Ops | Read `.L` Clocks `(r/w)` | Read `.L` Micro-Ops | Non-fetch address cycles only (`EA_nf`) |
//! |---|---|---|---|---|---|
//! | `Dn`, `An` | `0(0/0)` | *(none)* | `0(0/0)` | *(none)* | — |
//! | `(An)` | `4(1/0)` | `nr` | `8(2/0)` | `nR nr` | *(none)* `0(0/0)` |
//! | `(An)+` | `4(1/0)` | `nr` | `8(2/0)` | `nR nr` | *(none)* `0(0/0)` |
//! | `-(An)` | `6(1/0)` | `n nr` | `10(2/0)` | `n nR nr` | *(none)* `0(0/0)` (in `MOVEM`; `n` folded into `MOVE` dest) |
//! | `(d16,An)` | `8(2/0)` | `np nr` | `12(3/0)` | `np nR nr` | `np` `4(1/0)` |
//! | `(d8,An,Xn)` | `10(2/0)` | `n np nr` | `14(3/0)` | `n np nR nr` | `n np` `6(1/0)` (note: `LEA`/`PEA` add another `n`; see §6) |
//! | `(xxx).W` | `8(2/0)` | `np nr` | `12(3/0)` | `np nR nr` | `np` `4(1/0)` |
//! | `(xxx).L` | `12(3/0)` | `np np nr` | `16(4/0)` | `np np nR nr` | `np np` `8(2/0)` |
//! | `(d16,PC)` | `8(2/0)` | `np nr` | `12(3/0)` | `np nR nr` | `np` `4(1/0)` |
//! | `(d8,PC,Xn)` | `10(2/0)` | `n np nr` | `14(3/0)` | `n np nR nr` | `n np` `6(1/0)` |
//! | `#<data>` | `4(1/0)` | `np` | `8(2/0)` | `np np` | — |
//!
//! The last column is **only** the extension prefetch and the indexed idle. It is not a shared micro-op for `LEA`, `PEA`, `JMP`, `JSR`, and `MOVEM`. Those instructions schedule the extension and the following cycles differently (§6.1):
//!
//! - A program prefetch `np` loads `IRC` and advances `AU`. A PC-relative **operand** read uses the computed EA, program function code (`FC = 010` user or `110` supervisor), and does **not** enter `IRC` (`ref: fx68k@0602ee4:fx68k.sv:407-408,950`). The two must not be collapsed just because both are program-space reads.
//! - At instruction start, `IRC` already holds the word at `P + 2`. Consuming that word as an extension is paired with a later program read that refills the queue, except when the instruction discards the queue and refills from a new target.
//! - Indexed `JMP` / `JSR` consume the extension already in `IRC`. They do **not** put an extension fetch on the bus. Indexed `JMP` then idles for 6 clocks (`n nn`) and reads the target and `target + 2` (`14(2/0)`). UM Table 8-10 prints `14(3/0)` for that form; the bus has two reads, not three (`consensus`: §6.1; precise `ref: Moira@67e7a46`).
//! - `PEA (d16,PC)` is `16(2/2)` and `PEA (d8,PC,Xn)` is `20(2/2)`. Both program reads happen **before** the two stack writes (`ref: SingleStepTests/m68000@64b2531:v1/PEA.json.bin`, every PC-relative record; precise `ref: Moira@67e7a46`). UM Table 8-10 agrees with those totals.
//!
//! ### 4.4 Predecrement: address calculation versus the `An` update
//!
//! `EA = An_at_entry - step` is computed whether or not `An` has already been written back. On a **successful** instruction the families below are specified. For fault-time write-back use the form and access ordinal in §6.2.4.
//!
//! | Family | Successful-path rule |
//! |---|---|
//! | Source operand `-(An)`, and both sides of `ADDX` / `SUBX` / `ABCD` / `SBCD` | The 2-clock idle in the §4.3 read (`n nr`, or `n nR nr`) is the decrement. The read uses the decremented address. |
//! | `MOVE` **to** `-(An)`, including `MOVE An, -(An)` | The source is captured first. If the source is the same `An`, the stored value is the **original** `An`. The prefetch runs, then the write uses the decremented address, and the decremented `An` is committed with that write (`ref: mame@460cd42:m68000-sip.cpp` `move_l_as_paid_ip`). Word order for `.L` is low word at `An - 2`, then high word at `An - 4` (§5.3.8). |
//! | Read-modify-write **to** `-(An)` (`ADD` / `SUB` / `AND` / `OR` / `EOR` / `CLR` / `NEG` / `NEGX` / `NOT` / `BCHG` / `BCLR` / `BSET` / `NBCD` / `TAS` / …) | The read EA includes the predecrement idle, so the read and the later write both use the decremented address. |
//! | `MOVEM <list>, -(An)` | Addresses step downward once per register. If `An` itself is in the mask, the stored value is the **pre-instruction** `An`. `An` is written once, at the end, with the final address (`official`, `MC68000PRM` p. 4-128). |
//! | `LINK An, #d16` | Pushes the original `An`, including when `An` is `A7` (§5.3.8). |
//!
//! ---
//!
//! ## 5. Instruction Set, Opcodes, Semantics & Exact Flag Behaviour
//!
//! ### 5.1 Condition Code (`cc`) Table (`Bcc`, `DBcc`, `Scc`)
//!
//! | `cc` (hex) | Mnemonic | Condition | `Bcc` Note |
//! |---|---|---|---|
//! | `0` | `T` (True) | `true` | In Line 6 (`60xx`), encodes `BRA` |
//! | `1` | `F` (False) | `false` | In Line 6 (`61xx`), encodes `BSR` |
//! | `2` | `HI` (High) | `!C && !Z` | Unsigned `>` |
//! | `3` | `LS` (Low or Same) | `C || Z` | Unsigned `<=` |
//! | `4` | `CC` / `HS` | `!C` | Unsigned `>=` |
//! | `5` | `CS` / `LO` | `C` | Unsigned `<` |
//! | `6` | `NE` | `!Z` | `!=` |
//! | `7` | `EQ` | `Z` | `==` |
//! | `8` | `VC` | `!V` | Overflow clear |
//! | `9` | `VS` | `V` | Overflow set |
//! | `A` | `PL` | `!N` | Plus (`>= 0`) |
//! | `B` | `MI` | `N` | Minus (`< 0`) |
//! | `C` | `GE` | `N == V` | Signed `>=` |
//! | `D` | `LT` | `N != V` | Signed `<` |
//! | `E` | `GT` | `(N == V) && !Z` | Signed `>` |
//! | `F` | `LE` | `(N != V) || Z` | Signed `<=` |
//!
//! ### 5.2 Complete MC68000 Opcode Map & Flag Matrix
//!
//! Flag legend: `-` unaffected, `*` set by the equations in §5.2.1, `0` cleared, `1` set, `U` the rule in §5.3, `~` cleared if the result is nonzero and left unchanged if the result is zero. A star is not "set from the result alone": carry, borrow, overflow, and `X` need the operation. **When a row's Notes disagree with a star in that row, the Notes win.** `ADDQ` / `SUBQ` to `An` leave every CCR bit unchanged even though the columns show stars.
//!
//! All bit patterns not listed below (including invalid EA combinations for each instruction) raise **Illegal Instruction** (vector 4), except Line `A` (`1010 xxxx xxxx xxxx`, vector 10) and Line `F` (`1111 xxxx xxxx xxxx`, vector 11).
//!
//! **Privileged instructions** (raise Privilege Violation, vector 8, if `SR.S == 0`, checked at instruction decode before executing bus cycles):
//! `ORI to SR` (`$007C`), `ANDI to SR` (`$027C`), `EORI to SR` (`$0A7C`), `MOVE to SR` (`$46C0–$46FF` valid EAs), `MOVE USP` (`$4E60–$4E6F`), `RESET` (`$4E70`), `STOP` (`$4E72`), `RTE` (`$4E73`).
//! **`MOVE from SR` (`$40C0–$40FF`) is UNPRIVILEGED on the MC68000** (only privileged on 68010+) (`official`, `MC68000PRM p. 4-118`; `ref: fx68k@0602ee4:fx68k.sv:1858-1883`).
//!
//! #### Line 0 (`0000`) — Immediate, Bit Manipulation, MOVEP
//!
//! | Opcode Pattern | Instruction | Sizes | Allowed `<ea>` | X | N | Z | V | C | Notes |
//! |---|---|---|---|---|---|---|---|---|---|
//! | `0000 0000 0011 1100` | `ORI #imm8, CCR` | `.B` | CCR | * | * | * | * | * | `CCR \|= imm8 & $1F` |
//! | `0000 0000 0111 1100` | `ORI #imm16, SR` | `.W` | SR (priv) | * | * | * | * | * | `SR \|= imm16 & $A71F` |
//! | `0000 0000 ss mmm rrr` | `ORI #imm, <ea>` | B/W/L (`ss=00/01/10`) | Data Alt | - | * | * | 0 | 0 | `ea \|= imm` |
//! | `0000 0010 0011 1100` | `ANDI #imm8, CCR` | `.B` | CCR | * | * | * | * | * | `CCR &= imm8` |
//! | `0000 0010 0111 1100` | `ANDI #imm16, SR` | `.W` | SR (priv) | * | * | * | * | * | `SR &= imm16 & $A71F` |
//! | `0000 0010 ss mmm rrr` | `ANDI #imm, <ea>` | B/W/L | Data Alt | - | * | * | 0 | 0 | `ea &= imm` |
//! | `0000 0100 ss mmm rrr` | `SUBI #imm, <ea>` | B/W/L | Data Alt | * | * | * | * | * | `ea -= imm` |
//! | `0000 0110 ss mmm rrr` | `ADDI #imm, <ea>` | B/W/L | Data Alt | * | * | * | * | * | `ea += imm` |
//! | `0000 1000 00 mmm rrr` | `BTST #imm, <ea>` | `.L`(Dn) / `.B`(mem) | Data except `#imm` | - | - | * | - | - | Static bit test (§5.3.6). Note `BTST #imm, #imm` (`$083C`) is **illegal**! |
//! | `0000 1000 01 mmm rrr` | `BCHG #imm, <ea>` | `.L`(Dn) / `.B`(mem) | Data Alt | - | - | * | - | - | Static bit test & invert |
//! | `0000 1000 10 mmm rrr` | `BCLR #imm, <ea>` | `.L`(Dn) / `.B`(mem) | Data Alt | - | - | * | - | - | Static bit test & clear |
//! | `0000 1000 11 mmm rrr` | `BSET #imm, <ea>` | `.L`(Dn) / `.B`(mem) | Data Alt | - | - | * | - | - | Static bit test & set |
//! | `0000 1010 0011 1100` | `EORI #imm8, CCR` | `.B` | CCR | * | * | * | * | * | `CCR ^= imm8 & $1F` |
//! | `0000 1010 0111 1100` | `EORI #imm16, SR` | `.W` | SR (priv) | * | * | * | * | * | `SR ^= imm16 & $A71F` |
//! | `0000 1010 ss mmm rrr` | `EORI #imm, <ea>` | B/W/L | Data Alt | - | * | * | 0 | 0 | `ea ^= imm` |
//! | `0000 1100 ss mmm rrr` | `CMPI #imm, <ea>` | B/W/L | Data Alt | - | * | * | * | * | `ea - imm` (PC-rel illegal on 68000!) |
//! | `0000 rrr 100 mmm xxx` | `BTST Dn, <ea>` | `.L`(Dn) / `.B`(mem) | Data (incl. `#imm`, PC-rel) | - | - | * | - | - | Dynamic bit test. **`BTST Dn, #imm` is legal** and takes **`10(2/0)`** (§5.3.6), not 8. |
//! | `0000 rrr 101 mmm xxx` | `BCHG Dn, <ea>` | `.L`(Dn) / `.B`(mem) | Data Alt | - | - | * | - | - | Dynamic bit test & invert |
//! | `0000 rrr 110 mmm xxx` | `BCLR Dn, <ea>` | `.L`(Dn) / `.B`(mem) | Data Alt | - | - | * | - | - | Dynamic bit test & clear |
//! | `0000 rrr 111 mmm xxx` | `BSET Dn, <ea>` | `.L`(Dn) / `.B`(mem) | Data Alt | - | - | * | - | - | Dynamic bit test & set |
//! | `0000 ddd 1 m s 001 aaa` | `MOVEP.W/L` | W (`s=0`), L (`s=1`) | `(d16,Aa)` ↔ `Dd` | - | - | - | - | - | `m=0`: mem→reg; `m=1`: reg→mem. Each transfer is a **byte** cycle on the lane selected by `A0`, data space, MSB first, at `ea`, `ea+2`, and for `.L` also `ea+4` and `ea+6`. Even and odd addresses are both legal. A byte cycle never raises Address Error. |
//!
//! #### Lines 1, 2, 3 (`0001`, `0010`, `0011`) — MOVE & MOVEA
//!
//! | Opcode Pattern | Instruction | Sizes | Allowed Src / Dst | X | N | Z | V | C | Notes |
//! |---|---|---|---|---|---|---|---|---|---|
//! | `0001 rrr mmm MMM RRR` | `MOVE.B <ea>, <ea>` | `.B` | Src: all except `An`; Dst: Data Alt | - | * | * | 0 | 0 | `MOVE.B An, <ea>` is illegal! |
//! | `0011 rrr 001 MMM RRR` | `MOVEA.W <ea>, An` | `.W` | Src: all 12 modes | - | - | - | - | - | Sign-extends 16-bit source to 32-bit `An`; CCR unaffected. |
//! | `0011 rrr mmm MMM RRR` | `MOVE.W <ea>, <ea>` | `.W` | Src: all 12; Dst: Data Alt (`mmm != 001`) | - | * | * | 0 | 0 | Flags from 16-bit value. |
//! | `0010 rrr 001 MMM RRR` | `MOVEA.L <ea>, An` | `.L` | Src: all 12 modes | - | - | - | - | - | 32-bit load to `An`; CCR unaffected. |
//! | `0010 rrr mmm MMM RRR` | `MOVE.L <ea>, <ea>` | `.L` | Src: all 12; Dst: Data Alt (`mmm != 001`) | - | * | * | 0 | 0 | Flags from 32-bit value. See §5.3.8 for `-(An)` word write order. |
//!
//! #### Line 4 (`0100`) — Miscellaneous
//!
//! | Opcode Pattern | Instruction | Sizes | Allowed `<ea>` | X | N | Z | V | C | Notes |
//! |---|---|---|---|---|---|---|---|---|---|
//! | `0100 0000 ss mmm rrr` | `NEGX <ea>` | B/W/L (`ss=00..10`) | Data Alt | * | * | ~ | * | * | `0 - ea - X` |
//! | `0100 0000 11 mmm rrr` | `MOVE SR, <ea>` | `.W` | Data Alt | - | - | - | - | - | **Unprivileged on 68000!** Performs a dummy read of `<ea>` before writing `SR` (`nr np nw`). |
//! | `0100 0010 ss mmm rrr` | `CLR <ea>` | B/W/L | Data Alt | - | 0 | 1 | 0 | 0 | **Reads `<ea>` before writing 0!** (§5.3.7) |
//! | `0100 0100 ss mmm rrr` | `NEG <ea>` | B/W/L | Data Alt | * | * | * | * | * | `0 - ea` |
//! | `0100 0100 11 mmm rrr` | `MOVE <ea>, CCR` | `.W` | Data (all except `An`) | * | * | * | * | * | Loads low byte `& $1F` into CCR. |
//! | `0100 0110 ss mmm rrr` | `NOT <ea>` | B/W/L | Data Alt | - | * | * | 0 | 0 | `~ea` |
//! | `0100 0110 11 mmm rrr` | `MOVE <ea>, SR` | `.W` | Data (priv) | * | * | * | * | * | Loads word `& $A71F` into SR. |
//! | `0100 1000 00 mmm rrr` | `NBCD <ea>` | `.B` | Data Alt | * | U | ~ | U | * | `0 - ea - X` (BCD); see §5.3.3. |
//! | `0100 1000 0100 0 rrr` | `SWAP Dn` | `.W` | `Dn` | - | * | * | 0 | 0 | Swaps `Dn[31:16] ↔ Dn[15:0]`; `N`/`Z` from full 32-bit result! |
//! | `0100 1000 01 mmm rrr` | `PEA <ea>` | `.L` | Control (`mmm != 000`) | - | - | - | - | - | Pushes 32-bit EA onto stack (`SP-4` hi, `SP-2` lo). |
//! | `0100 1000 1000 0 rrr` | `EXT.W Dn` | `.W` | `Dn` | - | * | * | 0 | 0 | Sign-extend `Dn[7:0]` → `Dn[15:0]` (preserves `Dn[31:16]`). |
//! | `0100 1000 1100 0 rrr` | `EXT.L Dn` | `.L` | `Dn` | - | * | * | 0 | 0 | Sign-extend `Dn[15:0]` → `Dn[31:0]`. |
//! | `0100 1000 1s mmm rrr` | `MOVEM list, <ea>` | W (`s=0`), L (`s=1`) | Control Alt or `-(An)` | - | - | - | - | - | Reg → Mem (§5.3.8). |
//! | `0100 1010 ss mmm rrr` | `TST <ea>` | B/W/L | Data Alt | - | * | * | 0 | 0 | Tests `<ea>` (PC-rel & `#imm` & `An` illegal on 68000!). |
//! | `0100 1010 1111 1100` | `ILLEGAL` | — | — | - | - | - | - | - | Official illegal instruction (`$4AFC`, vector 4). |
//! | `0100 1010 11 mmm rrr` | `TAS <ea>` | `.B` | Data Alt | - | * | * | 0 | 0 | Test byte, set bit 7 via RMW (§5.3.8 & §7.1). |
//! | `0100 1100 1s mmm rrr` | `MOVEM <ea>, list` | W (`s=0`), L (`s=1`) | Control or `(An)+` | - | - | - | - | - | Mem → Reg; `.W` sign-extends to 32 bits (§5.3.8). |
//! | `0100 1110 0100 vvvv` | `TRAP #v` | — | — | - | - | - | - | - | Vector `32 + v` (`$80 + 4*v`). |
//! | `0100 1110 0101 0 rrr` | `LINK An, #d16` | `.W` | `An` | - | - | - | - | - | Push `An` (original value even if `An=A7`!), `An ← SP`, `SP ← SP + sext(d16)`. |
//! | `0100 1110 0101 1 rrr` | `UNLK An` | — | `An` | - | - | - | - | - | `SP ← An`, pop 32-bit → `An` (if `An=A7`, loaded value stays in `A7`). |
//! | `0100 1110 0110 d rrr` | `MOVE USP` | `.L` | `An` ↔ `USP` (priv) | - | - | - | - | - | `d=0`: `An → USP`; `d=1`: `USP → An`. |
//! | `0100 1110 0111 0000` | `RESET` | — | (priv) | - | - | - | - | - | Asserts external `/RESET` for 124 clocks (132 total); CPU state unchanged (§7.2). |
//! | `0100 1110 0111 0001` | `NOP` | — | — | - | - | - | - | - | `4(1/0)` clocks (`np`). |
//! | `0100 1110 0111 0010` | `STOP #imm16` | — | (priv) | * | * | * | * | * | Loads `SR ← imm16 & $A71F`, halts until trace/interrupt/reset (§5.3.9 & §7.3). |
//! | `0100 1110 0111 0011` | `RTE` | — | (priv) | * | * | * | * | * | On the 68000, always pops **6 bytes**: one word of `SR`, then the 32-bit `PC`, then the two-word refill (§6.1). There is no format word. A handler that built or rewrote a 14-byte Group 0 frame does not make `RTE` pop those 14 bytes; the three words at the current SSP are `SR` and `PC`, and any bytes above them stay in memory. |
//! | `0100 1110 0111 0101` | `RTS` | — | — | - | - | - | - | - | Pop 32-bit `PC`, full prefetch. |
//! | `0100 1110 0111 0110` | `TRAPV` | — | — | - | - | - | - | - | If `V=1`, vector 7 (see §5.3.10 for dummy supervisor read). |
//! | `0100 1110 0111 0111` | `RTR` | — | — | * | * | * | * | * | Pop 16-bit word → `CCR` (low 5 bits only), pop 32-bit `PC`, full prefetch. |
//! | `0100 1110 10 mmm rrr` | `JSR <ea>` | — | Control | - | - | - | - | - | Fetches target word 1 BEFORE pushing return `PC`! |
//! | `0100 1110 11 mmm rrr` | `JMP <ea>` | — | Control | - | - | - | - | - | `PC ← EA`, full prefetch. |
//! | `0100 rrr 110 mmm xxx` | `CHK <ea>, Dn` | `.W` | Data | - | U | U | U | U | Checks `0 <= Dn.W <= <ea>.W`; traps vector 6 if out of bounds (§5.3.4). |
//! | `0100 rrr 111 mmm xxx` | `LEA <ea>, An` | `.L` | Control | - | - | - | - | - | `An ← EA`. |
//!
//! #### Lines 5–F (`0101`..`1111`) — Quick, Branch, Arithmetic, Logic, Shift/Rotate
//!
//! | Opcode Pattern | Instruction | Sizes | Allowed `<ea>` | X | N | Z | V | C | Notes |
//! |---|---|---|---|---|---|---|---|---|---|
//! | `0101 qqq 0 ss mmm rrr` | `ADDQ #q, <ea>` | B/W/L (`ss=00..10`) | Alt (`.B` illegal on `An`) | * | * | * | * | * | `q=0` means `8`. **Destination `An`: the stars do not apply.** Full 32-bit add for both `.W` and `.L`. Every CCR bit unaffected (§5.2.1). |
//! | `0101 qqq 1 ss mmm rrr` | `SUBQ #q, <ea>` | B/W/L | Alt (`.B` illegal on `An`) | * | * | * | * | * | Same `An` rule as `ADDQ`. The stars do not apply to `An`. |
//! | `0101 cccc 1100 1 rrr` | `DBcc Dn, d16` | `.W` | `Dn` | - | - | - | - | - | If `!cc`: `Dn.W -= 1`; if `(i16)Dn.W != -1` branch to `PC_ext + sext(d16)`. |
//! | `0101 cccc 11 mmm rrr` | `Scc <ea>` | `.B` | Data Alt (`mmm != 001`) | - | - | - | - | - | Sets byte to `$FF` if `cc`, `$00` if `!cc`. Reads `<ea>` before writing (`nr np nw`)! |
//! | `0110 cccc dddddddd` | `BRA`/`BSR`/`Bcc` | `.B` (`d8!=0`) / `.W` (`d8=0`) | Relative | - | - | - | - | - | `c=0`: `BRA`; `c=1`: `BSR` (pushes `PC_after_instr`); `c=2..F`: `Bcc`. Base is `P + 2`. Note `d8 = $FF` is `-1` (odd PC → Address Error if taken!), NOT 32-bit disp (68020+ only). |
//! | `0111 rrr 0 dddddddd` | `MOVEQ #d8, Dn` | `.L` | `Dn` | - | * | * | 0 | 0 | `Dn ← sign_ext32(d8)`. |
//! | `1000 rrr 0 ss mmm xxx` | `OR <ea>, Dn` | B/W/L | Data | - | * | * | 0 | 0 | `Dn \|= ea` |
//! | `1000 rrr 1 ss mmm xxx` | `OR Dn, <ea>` | B/W/L | Memory Alt | - | * | * | 0 | 0 | `ea \|= Dn` |
//! | `1000 rrr 011 mmm xxx` | `DIVU <ea>, Dn` | `32/16→16r:16q` | Data | - | U | U | U | 0 | Unsigned divide (§5.3.1). |
//! | `1000 rrr 111 mmm xxx` | `DIVS <ea>, Dn` | `32/16→16r:16q` | Data | - | U | U | U | 0 | Signed divide (§5.3.1). |
//! | `1000 xxx 10000 m yyy` | `SBCD` | `.B` | `m=0`: `Dy,Dx`; `m=1`: `-(Ay),-(Ax)` | * | U | ~ | U | * | BCD subtract with extend (§5.3.3). |
//! | `1001 rrr 0 ss mmm xxx` | `SUB <ea>, Dn` | B/W/L | All (`.B` illegal on `An`) | * | * | * | * | * | `Dn -= ea` |
//! | `1001 rrr 1 ss mmm xxx` | `SUB Dn, <ea>` | B/W/L | Memory Alt | * | * | * | * | * | `ea -= Dn` |
//! | `1001 rrr s 11 mmm xxx` | `SUBA <ea>, An` | W (`s=0`), L (`s=1`) | All 12 | - | - | - | - | - | Sign-extends `.W` src; full 32-bit sub; CCR unaffected. |
//! | `1001 xxx 1 ss 00 m yyy` | `SUBX` | B/W/L | `m=0`: `Dy,Dx`; `m=1`: `-(Ay),-(Ax)` | * | * | ~ | * | * | `dst = dst - src - X`. |
//! | `1010 xxxx xxxx xxxx` | **Line-A** | — | — | - | - | - | - | - | Vector 10 (Unimplemented Line-A opcode). |
//! | `1011 rrr 0 ss mmm xxx` | `CMP <ea>, Dn` | B/W/L | All (`.B` illegal on `An`) | - | * | * | * | * | `Dn - ea` |
//! | `1011 rrr s 11 mmm xxx` | `CMPA <ea>, An` | W (`s=0`), L (`s=1`) | All 12 | - | * | * | * | * | Sign-extends `.W` src; full 32-bit `An - src`. |
//! | `1011 rrr 1 ss mmm xxx` | `EOR Dn, <ea>` | B/W/L | Data Alt | - | * | * | 0 | 0 | `ea ^= Dn` (when `mmm=001`, encodes `CMPM`). |
//! | `1011 xxx 1 ss 001 yyy` | `CMPM (Ay)+,(Ax)+` | B/W/L | `(Ay)+, (Ax)+` | - | * | * | * | * | `(Ax)+ - (Ay)+` (reads `(Ay)+` first, then `(Ax)+`). |
//! | `1100 rrr 0 ss mmm xxx` | `AND <ea>, Dn` | B/W/L | Data | - | * | * | 0 | 0 | `Dn &= ea` |
//! | `1100 rrr 1 ss mmm xxx` | `AND Dn, <ea>` | B/W/L | Memory Alt | - | * | * | 0 | 0 | `ea &= Dn` |
//! | `1100 rrr 011 mmm xxx` | `MULU <ea>, Dn` | `16×16→32` | Data | - | * | * | 0 | 0 | Unsigned multiply (§5.3.2). |
//! | `1100 rrr 111 mmm xxx` | `MULS <ea>, Dn` | `16×16→32` | Data | - | * | * | 0 | 0 | Signed multiply (§5.3.2). |
//! | `1100 xxx 10000 m yyy` | `ABCD` | `.B` | `m=0`: `Dy,Dx`; `m=1`: `-(Ay),-(Ax)` | * | U | ~ | U | * | BCD add with extend (§5.3.3). |
//! | `1100 xxx 1 ooooo yyy` | `EXG` | `.L` | `01000`: `Dx,Dy`; `01001`: `Ax,Ay`; `10001`: `Dx,Ay` | - | - | - | - | - | Swaps 32-bit registers. |
//! | `1101 rrr 0 ss mmm xxx` | `ADD <ea>, Dn` | B/W/L | All (`.B` illegal on `An`) | * | * | * | * | * | `Dn += ea` |
//! | `1101 rrr 1 ss mmm xxx` | `ADD Dn, <ea>` | B/W/L | Memory Alt | * | * | * | * | * | `ea += Dn` |
//! | `1101 rrr s 11 mmm xxx` | `ADDA <ea>, An` | W (`s=0`), L (`s=1`) | All 12 | - | - | - | - | - | Sign-extends `.W` src; full 32-bit add; CCR unaffected. |
//! | `1101 xxx 1 ss 00 m yyy` | `ADDX` | B/W/L | `m=0`: `Dy,Dx`; `m=1`: `-(Ay),-(Ax)` | * | * | ~ | * | * | `dst = dst + src + X`. |
//! | `1110 ccc d ss i tt rrr` | `ASd`/`LSd`/`ROXd`/`ROd` (reg) | B/W/L (`ss=00..10`) | `d=0` R / `1` L; `i=0` imm (`0→8`) / `1` `Dc & 63`; `tt=00` AS / `01` LS / `10` ROX / `11` RO | U | * | * | U | U | Exact count-0 and `V` rules in §5.3.5. |
//! | `1110 0tt d 11 mmm rrr` | `ASd`/`LSd`/`ROXd`/`ROd` (mem) | `.W` (shift by 1) | Memory Alt | U | * | * | U | U | Shifts 16-bit memory word by 1 bit (`ROd` leaves `X` unchanged; others set `X=C`). |
//! | `1111 xxxx xxxx xxxx` | **Line-F** | — | — | - | - | - | - | - | Vector 11 (Unimplemented Line-F opcode). |
//!
//! ## 6. Bus-Cycle-Level Micro-Op Timing Reference
//!
//! Every entry below lists the order of bus cycles and internal 2-clock idle slots from the start of execution (`IRD` holds the opcode, `IRC` already holds the word at `P + 2`) until the next instruction can begin.
//!
//! ### Notation
//!
//! | Token | Clocks | What happens |
//! |---|---|---|
//! | `n` | 2 | Idle. `/AS` stays high. `nn` is 4 clocks, `nnn` is 6, `n*k` is `k` idles (`2k` clocks). |
//! | `np` | 4 | Program read (`FC = 010` or `110`). Loads `IRC` and advances `AU` by 2, unless this read is refilling a new target that was just written into `AU`. |
//! | `nr` / `nR` | 4 | Data read. `nr` is a byte, a word, or the low word of a long. `nR` is the high word. Byte cycles assert one strobe (§2.3). Function code is data (`001` / `101`) except a PC-relative **operand**, which is program space and does not enter `IRC`. |
//! | `nw` / `nW` | 4 | Data write, same lane and function-code rules. `nW` is the high word. |
//! | `ns` | 4 | In exception entry, supervisor-data stack write (`FC = 101`) of one frame word. |
//! | `nS` | 4 | During exception entry, the stack write that also commits the new SSP (the `SR` word, or the Group 0 SSW). |
//! | `nU` / `nu` | 4 | In RTE, supervisor-data stack **read**. `nU` is the high word of a long pop; `nu` is the low word. `FC = 101`. |
//! | `nV` / `nv` | 4 | Exception vector read, supervisor data, at `vector × 4` and `vector × 4 + 2`. Reset's vector reads are supervisor **program** and are not these tokens (§1.2). |
//! | `ni` | 4, or the `/VPA` length | Interrupt acknowledge, `FC = 111`. 4 clocks on `/DTACK`. Autovector length is the open 9–18 vs 10–19 question (§9). |
//! | `[EA]` | §4.3 | Operand **read** for this instruction's size, including the predecrement idle and the extension prefetch, and including the operand read itself. |
//! | `EA_read` | same as `[EA]` | The clock cost of `[EA]`. |
//! | `EA_nf` | §4.3 last column | Address-calculation cycles that are **not** the operand transfer. `MOVEM`: `0` for `(An)` / `(An)+` / `-(An)`; one `np` (4) for `d16`, absolute short, or `(d16,PC)`; `n np` (6) for either indexed mode; `np np` (8) for absolute long. |
//! | `EA_dummy_read` | same clocks as a byte or word `[EA]` | Same address, function code, strobes, and predecrement idle as a real read. The data is discarded or overwritten. The read's side effects still happen (`MOVE from SR`, `Scc`). |
//! | `[IPL]` | 0 | Marks the microcycle that samples Group 1. It adds no clocks. Where it sits is §6.3. It is not always the last cycle of the instruction, and it is not always a program read. There is no §6.4. |
//!
//! Outside exception entry, ordinary stack pushes and pops (including subroutine calls and returns) use current data FC and the active stack. RTE is privileged. See §2.1 (USP/SSP) and MC68000UM Table 6-1 (function codes), `official`.
//!
//! `MOVEP` rows use `nR` / `nr` / `nW` / `nw` for **byte** cycles at `ea`, `ea+2`, and for `.L` also `ea+4`, `ea+6`, MSB first. They are not word transfers.
//!
//! `[EA]` is not one expansion for every instruction. `JMP` / `JSR` / `PEA` / `LEA` / `MOVEM` each have their own row.
//!
//! ### 6.1 Complete Per-Instruction Bus-Cycle Sequences
//!
//! | Instruction Family | Form / Variant | Total Clocks `(r/w)` | Exact Micro-Op Sequence |
//! |---|---|---|---|
//! | **EA Read** (helper `[EA]`) | `.B`/`.W` (`.L`) | See §4.3 | `(An)`/`(An)+`: `nr` (`nR nr`); `-(An)`: `n nr` (`n nR nr`); `d16(An)`/`(xxx).W`/`d16(PC)`: `np nr` (`np nR nr`); `d8(An,Xn)`/`d8(PC,Xn)`: `n np nr` (`n np nR nr`); `(xxx).L`: `np np nr` (`np np nR nr`); `#imm`: `np` (`np np`) |
//! | **`MOVE.B/W`** | `<ea>, Dn` | `4(1/0) + EA` | `[EA] [IPL]np` |
//! | **`MOVE.L` / `MOVEA.W/L`** | `<ea>, Dn/An` | `4(1/0) + EA` | `[EA] [IPL]np` |
//! | **`MOVE.B/W`** | `<ea>, (An)` or `(An)+` | `8(1/1) + EA` | `[EA] nw [IPL]np` |
//! | **`MOVE.L`** | `<ea>, (An)` or `(An)+` | `12(1/2) + EA` | `[EA] nW nw [IPL]np` (MSW first, then LSW) |
//! | **`MOVE.B/W`** | `<ea>, -(An)` | `8(1/1) + EA` | `[EA] np [IPL]nw` *(prefetch BEFORE write!)* |
//! | **`MOVE.L`** | `<ea>, -(An)` | `12(1/2) + EA` | `[EA] np nw [IPL]nW` *(prefetch BEFORE writes; LSW at `An-2` first, MSW at `An-4` second!)* |
//! | **`MOVE.B/W`** | `<ea>, d16(An)` or `(xxx).W` | `12(2/1) + EA` | `[EA] np nw [IPL]np` |
//! | **`MOVE.L`** | `<ea>, d16(An)` or `(xxx).W` | `16(2/2) + EA` | `[EA] np nW nw [IPL]np` |
//! | **`MOVE.B/W`** | `<ea>, d8(An,Xn)` | `14(2/1) + EA` | `[EA] n np nw [IPL]np` |
//! | **`MOVE.L`** | `<ea>, d8(An,Xn)` | `18(2/2) + EA` | `[EA] n np nW nw [IPL]np` |
//! | **`MOVE.B/W`** | `Dn/An/#imm, (xxx).L` | `16(3/1) + EA` | `[EA] np np nw [IPL]np` |
//! | **`MOVE.B/W`** | `<mem>, (xxx).L` | `16(3/1) + EA` | `[EA] np nw np [IPL]np` *(1 ext word fetched before write, 2 prefetches after!)* |
//! | **`MOVE.L`** | `Dn/An/#imm, (xxx).L` | `20(3/2) + EA` | `[EA] np np nW nw [IPL]np` |
//! | **`MOVE.L`** | `<mem>, (xxx).L` | `20(3/2) + EA` | `[EA] np nW nw np [IPL]np` |
//! | **`MOVEQ`** | `#d8, Dn` | `4(1/0)` | `[IPL]np` |
//! | **`ADD`/`SUB`/`AND`/`OR`** | `.B`/`.W` `<ea>, Dn` | `4(1/0) + EA` | `[EA] [IPL]np` |
//! | **`ADD`/`SUB`/`AND`/`OR`** | `.L` `Dn/An/#imm, Dn` | `8(1/0) + EA` | `[EA] [IPL]np nn` |
//! | **`ADD`/`SUB`/`AND`/`OR`** | `.L` `<mem>, Dn` | `6(1/0) + EA` | `[EA] [IPL]np n` |
//! | **`ADD`/`SUB`/`AND`/`OR`/`EOR`** | `.B`/`.W` `Dn, <mem>` | `8(1/1) + EA` | `[EA] np [IPL]nw` |
//! | **`ADD`/`SUB`/`AND`/`OR`/`EOR`** | `.L` `Dn, <mem>` | `12(1/2) + EA` | `[EA] np nw [IPL]nW` *(LSW at `ea+2` first, MSW at `ea` second!)* |
//! | **`EOR`** | `.B`/`.W` (`L`) `Dn, Dm` | `4(1/0)` (`8(1/0)`) | `[IPL]np` (`[IPL]np nn`) |
//! | **`ADDA`/`SUBA`** | `.W` `<ea>, An` | `8(1/0) + EA` | `[EA] [IPL]np nn` |
//! | **`ADDA`/`SUBA`** | `.L` `Dn/An/#imm, An` | `8(1/0) + EA` | `[EA] [IPL]np nn` |
//! | **`ADDA`/`SUBA`** | `.L` `<mem>, An` | `6(1/0) + EA` | `[EA] [IPL]np n` |
//! | **`ADDI`/`SUBI`/`ANDI`/`ORI`/`EORI`** | `.B`/`.W` `#imm, Dn` | `8(2/0)` | `np [IPL]np` |
//! | **`ADDI`/`SUBI`/`ANDI`/`ORI`/`EORI`** | `.L` `#imm, Dn` | **`16(3/0)`** | `np np [IPL]np nn` *(UM Table 8-5 prints `ANDI.L` as `14(3/0)`; silicon is 16. The other four immediates already print 16.)* |
//! | **`ADDI`/`SUBI`/`ANDI`/`ORI`/`EORI`** | `.B`/`.W` `#imm, <mem>` | `12(2/1) + EA` | `np [EA] np [IPL]nw` |
//! | **`ADDI`/`SUBI`/`ANDI`/`ORI`/`EORI`** | `.L` `#imm, <mem>` | `20(3/2) + EA` | `np np [EA] np nw [IPL]nW` |
//! | **`ORI`/`ANDI`/`EORI` to CCR/SR** | `#imm, CCR/SR` | `20(3/0)` | `np nn nn np [IPL]np` *(after the status write, program reads at `P+length` and `P+length+2`. For this 4-byte instruction that is `P+4`, then `P+6`. Queue retention of the first of those words is unknown, §3.2.)* |
//! | **`ADDQ`/`SUBQ`** | `.B`/`.W` `#q, Dn` | `4(1/0)` | `[IPL]np` |
//! | **`ADDQ`/`SUBQ`** | `.W`/`.L` `#q, An` or `.L` `#q, Dn` | **`8(1/0)`** | `[IPL]np nn` *(UM Table 8-5 prints `ADDQ.W #,An` as `4(1/0)*`; silicon is 8. `SUBQ.W #,An` already prints `8(1/0)*` and is not an erratum. `[IPL]` is the prefetch; the two idles follow it.)* |
//! | **`ADDQ`/`SUBQ`** | `.B`/`.W` (`.L`) `#q, <mem>` | `8(1/1)+EA` (`12(1/2)+EA`) | `[EA] np [IPL]nw` (`[EA] np nw [IPL]nW`) |
//! | **`CMP`** | `.B`/`.W` (`.L`) `<ea>, Dn` | `4(1/0)+EA` (`6(1/0)+EA`) | `[EA] [IPL]np` (`[EA] [IPL]np n`) |
//! | **`CMPA`** | `.W`/`.L` `<ea>, An` | `6(1/0) + EA` | `[EA] [IPL]np n` |
//! | **`CMPI`** | `.B`/`.W` `#imm, <ea>` | `8(2/0) + EA` | `np [EA] [IPL]np` |
//! | **`CMPI`** | `.L` `#imm, Dn` | `14(3/0)` | `np np [IPL]np n` |
//! | **`CMPI`** | `.L` `#imm, <mem>` | `12(3/0) + EA` | `np np [EA] [IPL]np` |
//! | **`CMPM`** | `.B`/`.W` (`.L`) `(Ay)+,(Ax)+` | `12(3/0)` (`20(5/0)`) | `nr nr [IPL]np` (`nR nr nR nr [IPL]np`) |
//! | **`ADDX`/`SUBX`** | `.B`/`.W` (`.L`) `Dy, Dx` | `4(1/0)` (`8(1/0)`) | `[IPL]np` (`[IPL]np nn`) |
//! | **`ADDX`/`SUBX`** | `.B`/`.W` `-(Ay), -(Ax)` | `18(3/1)` | `n nr nr np [IPL]nw` |
//! | **`ADDX`/`SUBX`** | `.L` `-(Ay), -(Ax)` | `30(5/2)` | `n nr nR nr nR nw np [IPL]nW` *(reads LSW first from both `-(Ay)` and `-(Ax)`!)* |
//! | **`ABCD`/`SBCD`** | `Dy, Dx` | `6(1/0)` | `[IPL]np n` |
//! | **`ABCD`/`SBCD`** | `-(Ay), -(Ax)` | `18(3/1)` | `n nr nr np [IPL]nw` |
//! | **`NBCD`** | `Dn` / `<mem>` | `6(1/0)` / `8(1/1)+EA` | `[IPL]np n` / `[EA] np [IPL]nw` |
//! | **`CLR`/`NEG`/`NEGX`/`NOT`** | `.B`/`.W` (`.L`) `Dn` | `4(1/0)` (`6(1/0)`) | `[IPL]np` (`[IPL]np n`) |
//! | **`CLR`/`NEG`/`NEGX`/`NOT`** | `.B`/`.W` (`.L`) `<mem>` | `8(1/1)+EA` (`12(1/2)+EA`) | `[EA] np [IPL]nw` (`[EA] np nw [IPL]nW`) |
//! | **`TST`** | `.B`/`.W`/`.L` `<ea>` | `4(1/0) + EA` | `[EA] [IPL]np` |
//! | **`TAS`** | `Dn` | `4(1/0)` | `[IPL]np` |
//! | **`TAS`** | `<mem>` | **`10(1/1) + EA_read`** | `[EA] n nw [IPL]np` with `/AS` held low across the read, the 2-clock modify, and the write (§3.1). `(An)` is `14(2/1)`. `-(An)` is `16(2/1)` because `EA_read` includes the decrement idle. Not `14 + EA_nf`. UM Table **8-6** prints `14(2/1)+`; adding Table 8-1 on top of that double-counts the data read. Moira's approximate table says 18 for `(An)`; precise execution says 14. |
//! | **`SWAP` / `EXT.W` / `EXT.L`** | `Dn` | `4(1/0)` | `[IPL]np` |
//! | **`EXG`** | `Rx, Ry` | `6(1/0)` | `[IPL]np n` |
//! | **`MOVE from SR`** | `Dn` / `<mem>` | `6(1/0)` / `8(1/1)+EA` | `[IPL]np n` / `[EA_dummy_read] np [IPL]nw` |
//! | **`MOVE to CCR/SR`** | `<ea>, CCR/SR` | `12(2/0) + EA_read` | `[EA] nn np [IPL]np`. The two program reads are at `P+length` and `P+length+2` (§3.2). UM Table 8-12 already prints MOVE to SR as `12(2/0)` and `12(2/0)+`. It prints MOVE to CCR as `12(1/0)` and `12(1/0)+`; the CCR line is the erratum. |
//! | **`MOVE USP`** | `An ↔ USP` | `4(1/0)` | `[IPL]np` |
//! | **`MULU`/`MULS`** | `<ea>, Dn` | `38+2m(1/0) + EA_read` | `[EA] [IPL]np n*(17+m)` *(§5.3.2 for `m`. The sample is the prefetch. The idles follow. `Dn` is written after the idles. An IPL change during the idles is not sampled here.)* |
//! | **`DIVU`/`DIVS`** | `<ea>, Dn` | See §5.3.1 | `[EA] n*k [IPL]np` (or trap vector 5 on `divisor == 0`) |
//! | **`BTST`** | `Dn, Dm` / `#imm, Dm` / `Dn, #imm` | `6(1/0)` / `10(2/0)` / **`10(2/0)`** | `[IPL]np n` / `np [IPL]np n` / `np [IPL]np n` |
//! | **`BTST`** | `Dn, <mem>` / `#imm, <mem>` | `4(1/0)+EA_read` / `8(2/0)+EA_read` | `[EA] [IPL]np` / `np [EA] [IPL]np` |
//! | **`BCHG`/`BSET`** | `Dn, Dm` / `#imm, Dm` | `6/8(1/0)` / `10/12(2/0)` | `[IPL]np n` (`bit<16`) or `[IPL]np nn` (`bit>=16`); prepend `np` for `#imm` |
//! | **`BCLR`** | `Dn, Dm` / `#imm, Dm` | `8/10(1/0)` / `12/14(2/0)` | `[IPL]np nn` (`bit<16`) or `[IPL]np nn n` (`bit>=16`); prepend `np` for `#imm` |
//! | **`BCHG`/`BCLR`/`BSET`** | `Dn, <mem>` / `#imm, <mem>` | `8(1/1)+EA` / `12(2/1)+EA` | `[EA] np [IPL]nw` (prepend `np` for `#imm`) |
//! | **`ASd`/`LSd`/`ROXd`/`ROd`** | Reg `.B`/`.W` (`.L`) | `6+2m` (`8+2m`) `(1/0)` | `[IPL]np n*(1+m)` (`[IPL]np n*(2+m)`). The sample is the prefetch. The counted idles follow it. The destination is written after the idles. |
//! | **`ASd`/`LSd`/`ROXd`/`ROd`** | Mem `.W` | `8(1/1) + EA` | `[EA] np [IPL]nw` |
//! | **`Scc`** | `Dn` false / true | `4(1/0)` / `6(1/0)` | `[IPL]np` / `[IPL]np n` |
//! | **`Scc`** | `<mem>` false or true | `8(1/1) + EA` | `[EA_dummy_read] np [IPL]nw` |
//! | **`BRA` / `Bcc` (taken)** | `.B` or `.W` | `10(2/0)` | `n np [IPL]np` |
//! | **`Bcc` (not taken)** | `.B` / `.W` | `8(1/0)` / `12(2/0)` | `nn [IPL]np` / `nn np [IPL]np` |
//! | **`BSR`** | `.B` or `.W` | `18(2/2)` | `n nS ns np [IPL]np` *(pushes MSW `SP-4`, LSW `SP-2`, then 2 target prefetches)* |
//! | **`DBcc`** | `cc` true (no branch) | `12(2/0)` | `n n np [IPL]np` |
//! | **`DBcc`** | `cc` false, branch taken | `10(2/0)` | `n np [IPL]np` |
//! | **`DBcc`** | `cc` false, counter == `-1` | `14(3/0)` | `n np np [IPL]np` *(first `np` fetches branch target word, discarded when `Dn == -1`!)* |
//! | **`LEA`** | `(An)` / `d16(An)` / `(xxx).W` / `d16(PC)` | `4(1/0)` / `8(2/0)` | `[IPL]np` / `np [IPL]np` |
//! | **`LEA`** | `d8(An,Xn)` / `d8(PC,Xn)` / `(xxx).L` | `12(2/0)` / `12(3/0)` | `n np n [IPL]np` / `np np [IPL]np` |
//! | **`PEA`** | `(An)` / `d16(An)` / `d8(An,Xn)` | `12(1/2)` / `16(2/2)` / `20(2/2)` | `np nS [IPL]ns` / `np np nS [IPL]ns` / `n np n np nS [IPL]ns` |
//! | **`PEA`** | `(d16,PC)` / `(d8,PC,Xn)` | `16(2/2)` / `20(2/2)` | `np np nS [IPL]ns` / `n np n np nS [IPL]ns`. Both program reads precede the writes (§4.3). |
//! | **`PEA`** | `(xxx).W` / `(xxx).L` | `16(2/2)` / `20(3/2)` | `np nS ns [IPL]np` / `np np nS ns [IPL]np` |
//! | **`JMP`** | `(An)` / `d16(An)` / `(xxx).W` / `d16(PC)` | `8(2/0)` / `10(2/0)` | `np [IPL]np` / `n np [IPL]np` |
//! | **`JMP`** | `d8(An,Xn)` / `d8(PC,Xn)` / `(xxx).L` | `14(2/0)` / `12(3/0)` | `n nn np [IPL]np` / `np np [IPL]np`. Indexed `JMP` consumes the extension already in `IRC` (no extension bus read), idles 6 clocks, then reads `target` and `target+2`. UM Table 8-10 prints `14(3/0)`. |
//! | **`JSR`** | `(An)` / `d16(An)` / `(xxx).W` / `d16(PC)` | `16(2/2)` / `18(2/2)` | `np nS ns [IPL]np` / `n np nS ns [IPL]np`. Order for `(An)`: target read, return high write, return low write, `target+2` read. The two target reads are not consecutive (§3.2). |
//! | **`JSR`** | `d8(An,Xn)` / `d8(PC,Xn)` / `(xxx).L` | `22(2/2)` / `20(3/2)` | `n nn np nS ns [IPL]np` / `np np nS ns [IPL]np` |
//! | **`RTS`** | — | `16(4/0)` | `nU nu np [IPL]np` |
//! | **`RTR` / `RTE`** | — | `20(5/0)` | `nU(SR or CCR) nU(PCh) nu(PCl) np [IPL]np`. UM Table 8-12 prints `RTR` as `20(2/0)` and `RTE` as `20(5/0)`. Silicon `RTR` is `20(5/0)`. `RTE` still pops exactly 6 bytes (§5.2). |
//! | **`LINK`** | `An, #d16` | `16(2/2)` | `np nS ns [IPL]np` |
//! | **`UNLK`** | `An` | `12(3/0)` | `nU nu [IPL]np` |
//! | **`MOVEP`** | `.W` (`.L`) mem → reg | `16(4/0)` (`24(6/0)`) | `np nR nr [IPL]np` (`np nR nR nr nr [IPL]np`) *(byte reads at `ea, ea+2, [+4, +6]`)* |
//! | **`MOVEP`** | `.W` (`.L`) reg → mem | `16(2/2)` (`24(2/4)`) | `np nW nw [IPL]np` (`np nW nW nw nw [IPL]np`) *(byte writes at `ea, ea+2, [+4, +6]`)* |
//! | **`MOVEM`** | `.W` (`.L`) mem → reg (`m` regs) | `(12+4m)(3+m/0)` / `(12+8m)(3+2m/0)`, then `+ EA_nf` | `np [EA_nf]` then `m` operand words, then the trailing extra word, then `[IPL]np`. Long: the operand words are high then low, and the extra read is one more word after the last low word (§5.3.8). |
//! | **`MOVEM`** | `.W` (`.L`) reg → mem (`m` regs) | `(8+4m)(2/m)` / `(8+8m)(2/2m)`, then `+ EA_nf` | `np [EA_nf] (nw)*m [IPL]np`. Long control modes write high then low, `(nW nw)*m`. `-(An)` writes low then high, `(nw nW)*m`. |
//! | **`NOP`** | — | `4(1/0)` | `[IPL]np` |
//! | **`RESET`** | — | `132(1/0)` | 128 idle clocks, including the 124-clock `/RESET` pulse (§7.2), then one program read at `P+4`. `D0–D7`, `A0–A7`, and `SR` are preserved. `PC` advances by one word (§7.2). |
//! | **`STOP`** | `#imm16` | `4(0/0)` + wait | `nn` (updates SR, enters `STOPPED` without prefetch) |
//! | **`CHK`** | no trap / upper-bound trap / `Dn < 0` trap | `10(1/0)` / `38(4/3)` / `40(4/3)`, each `+ EA_read` | No trap: `[EA] nnn [IPL]np`. Upper-bound trap: 4 internal clocks, then the 34-clock Group 2 frame (§6.2.3). `Dn < 0` trap: 6 internal clocks, then that same frame. Review sample: 200 operand-successful cases (28 / 128 / 44) matched these three (`docs/research/reviews/spec-m68000-review-sol.md`). |
//! | **`TRAP`** | `#v` | `34(4/3)` | `nn ns nS(SR) ns(PCh) nV nv np n [IPL]np`. Stacked PC is `P+2`. |
//! | **Illegal / Line-A / Line-F / Privilege** | — | `34(4/3)` | Same bus order as `TRAP` (§6.2.3). Stacked PC is `P`, the faulting instruction. Line-A is vector 10, Line-F is vector 11, generic illegal is vector 4, privilege is vector 8. |
//! | **`TRAPV`** | no trap / trap | `4(1/0)` / `34(5/3)` | No trap: `[IPL]np`. Trap: dummy program read at **`P+4`** (`FC` supervisor program), then `ns(PCl)` `nS(SR)` `ns(PCh)` `nV nv np n [IPL]np`. Stacked PC is `P+2` (§5.3.10). |
//! | **`DIVU` / `DIVS` divide by zero** | — | `38(4/3) + EA_read` | 4 internal clocks after the divisor read, then the 34-clock Group 2 frame. Flags are updated **before** the `SR` is stacked (§5.3.1). |
//!
//! *(Where `EA_nf` for `MOVEM`: `(An)`/`(An)+`/`-(An)`: `0`; `d16(An)`/`(xxx).W`/`d16(PC)`: `np` (4); `d8(An,Xn)`/`d8(PC,Xn)`: `n np` (6); `(xxx).L`: `np np` (8).)*
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod control;
mod data;
pub(crate) use control::{
    BranchStep, ChkStep, ControlEaStep, DbccStep, ExceptionVector, LinkStep, MovemStep,
    ResetVectorStep, ReturnStep, UnlkStep,
};
pub(crate) use data::{
    ArithmeticDirection, BitStep, CmpmStep, ExtendStep, ImmediateStep, MoveStep, MovepStep,
    StatusImmediateStep, TasStep,
};

use crate::alu::{sign_byte, sign_word};
use crate::state::{Store, Writeback};
use crate::{Cond, Entry, Kind, Mode, Scalars, Size};

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum EaReadStep {
    S1,
    S2,
}

impl EaReadStep {
    const fn ordinal(self) -> u8 {
        match self {
            EaReadStep::S1 => 1,
            EaReadStep::S2 => 2,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum MoveExtension {
    S1,
    S2,
}

impl MoveExtension {
    const fn ordinal(self) -> u8 {
        match self {
            MoveExtension::S1 => 1,
            MoveExtension::S2 => 2,
        }
    }
}

impl Scalars {
    pub(crate) const fn low_reg(&self) -> u8 {
        (self.ird & 7) as u8
    }
    pub(crate) const fn high_reg(&self) -> u8 {
        ((self.ird >> 9) & 7) as u8
    }

    pub(crate) fn quick(&self) -> u32 {
        let n = self.high_reg();
        u32::from(if n == 0 { 8 } else { n })
    }

    pub(crate) fn source(&self, entry: &Entry) -> u32 {
        match entry.ea {
            Some(Mode::Dn) => self.reg(self.low_reg()),
            Some(Mode::An) => self.reg(self.low_reg() | 8),
            _ => self.operand,
        }
    }

    pub(crate) fn offset(size: Size, reg: u8) -> u32 {
        if size == Size::Byte && reg == 15 {
            2
        } else {
            size.bytes()
        }
    }

    pub(crate) fn stage_reg(&mut self, reg: u8, size: Size, value: u32) {
        let mask = size.mask();
        let value = (self.reg(reg) & !mask) | (value & mask);
        self.result_reg = Some(Writeback { reg, value });
    }

    pub(crate) fn commit_reg(&mut self, reg: u8, value: u32) {
        self.commit_reg = Some(Writeback { reg, value });
    }

    pub(crate) fn count_enter(&self) -> Cond {
        if self.count == 0 {
            Cond::CountSkip
        } else {
            Cond::CountEnter
        }
    }

    pub(crate) fn count_next(&mut self) -> Cond {
        self.count = self.count.saturating_sub(1);
        if self.count == 0 {
            Cond::CountDone
        } else {
            Cond::CountMore
        }
    }

    fn indexed(&self, base: u32, extension: u16) -> u32 {
        let value = self.reg((extension >> 12) as u8);
        let index = if extension & 0x800 != 0 {
            value
        } else {
            sign_word(value as u16)
        };
        base.wrapping_add(index).wrapping_add(sign_byte(extension))
    }

    pub(crate) fn ext_count(mode: Option<Mode>) -> u8 {
        match mode {
            Some(Mode::AbsoluteLong) => 2,
            Some(
                Mode::Displacement
                | Mode::Index
                | Mode::AbsoluteWord
                | Mode::PcDisplacement
                | Mode::PcIndex,
            ) => 1,
            _ => 0,
        }
    }

    pub(crate) fn extension(&mut self, mode: Option<Mode>, reg: u8, index: u8) {
        let ext = self.irc;
        let base = self.reg(reg | 8);
        self.ea = match mode {
            Some(Mode::Displacement) => base.wrapping_add(sign_word(ext)),
            Some(Mode::Index) => self.indexed(base, ext),
            Some(Mode::PcDisplacement) => self.au.wrapping_sub(2).wrapping_add(sign_word(ext)),
            Some(Mode::PcIndex) => self.indexed(self.au.wrapping_sub(2), ext),
            Some(Mode::AbsoluteWord) => sign_word(ext),
            Some(Mode::AbsoluteLong) if index == 1 => u32::from(ext) << 16,
            Some(Mode::AbsoluteLong) => self.ea | u32::from(ext),
            _ => self.ea,
        };
    }

    fn predecrement(&mut self, reg: u8, size: Size) {
        self.ea = self.reg(reg).wrapping_sub(Self::offset(size, reg));
        self.write_reg(reg, self.ea);
    }

    pub(crate) fn ea_read(
        &mut self,
        entry: &Entry,
        kind: Kind,
        extension: EaReadStep,
        delay_post: bool,
    ) -> Cond {
        self.ea_read_at(entry, kind, extension.ordinal(), delay_post)
    }

    fn ea_read_at(&mut self, entry: &Entry, kind: Kind, extension: u8, delay_post: bool) -> Cond {
        let reg = 8 | self.low_reg();
        match kind {
            Kind::Fetch => {
                if entry.ea == Some(Mode::Immediate) {
                    let value = u32::from(self.irc);
                    self.operand = if entry.size == Size::Long && extension == 1 {
                        value << 16
                    } else if entry.size == Size::Long {
                        self.operand | value
                    } else {
                        value & entry.size.mask()
                    };
                } else {
                    self.extension(entry.ea, reg, extension);
                }
            }
            Kind::Idle if entry.ea == Some(Mode::Predecrement) => {
                self.predecrement(reg, entry.size);
            }
            Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::RmwRead => {
                let low = kind.is_low_read();
                let high = kind.is_high_read();
                if !low && matches!(entry.ea, Some(Mode::Indirect | Mode::Postincrement)) {
                    self.ea = self.reg(reg);
                }
                self.addr = self.ea.wrapping_add(if low { 2 } else { 0 });
                self.store = if high {
                    Store::OperandHigh
                } else if low {
                    Store::OperandLow
                } else {
                    Store::Operand
                }
                .raw();
                // A long MOVE to Dn advances An after its first completed read.
                let early_post = entry.size == Size::Long && entry.dst == Some(Mode::Dn);
                if !delay_post && entry.ea == Some(Mode::Postincrement) && (high == early_post) {
                    self.commit_reg(reg, self.ea.wrapping_add(Self::offset(entry.size, reg)));
                }
            }
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::SupervisorFetch
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwIdle
            | Kind::RmwWrite => {}
        }
        Cond::Next
    }

    pub(crate) fn move_extension(&mut self, entry: &Entry, index: MoveExtension) -> Cond {
        self.extension(entry.dst, self.high_reg(), index.ordinal());
        Cond::Next
    }

    pub(crate) fn memory_write(&mut self, kind: Kind, value: u32) {
        self.addr = self
            .ea
            .wrapping_add(if kind.is_write_low() { 2 } else { 0 });
        self.out = if kind.is_write_high() {
            value >> 16
        } else {
            value
        };
    }

    fn push_word(&mut self, kind: Kind, value: u32) {
        let low = kind.is_write_low();
        let sp = self.reg(15).wrapping_sub(4);
        self.addr = sp.wrapping_add(if low { 2 } else { 0 });
        self.out = if low { value } else { value >> 16 };
        if low {
            self.commit_reg(15, sp);
        }
    }

    fn pop_word(&mut self, offset: u32, store: Store) {
        self.addr = self.reg(15).wrapping_add(offset);
        self.store = store.raw();
    }
}
