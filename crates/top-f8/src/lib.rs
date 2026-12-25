// SPDX-License-Identifier: MPL-2.0
//! Fairchild F8 processor family: the 3850 CPU and the ROMC bus it shares
//! with its memory devices (Fairchild F3850, Mostek MK3850).
//!
//! # Used in
//!
//! Fairchild Channel F and Channel F System II, and the PAL machines built on
//! the same boards. The console pairs one 3850 with two 3851 program storage
//! units; cartridges add 3851s, or a 3853 static memory interface with
//! ordinary memory. The family research is in `docs/research/channelf/`.
//!
//! # Overview
//!
//! The F8 splits a processor in an unusual place. The 3850 holds the
//! accumulator, the status register W, the 6-bit indirect register ISAR, a
//! 64-byte scratchpad and two 8-bit I/O ports. It has **no address bus and no
//! program counter**. The program counter PC0, the one-level stack register
//! PC1 and the data counter DC0 exist in every memory device, each device
//! keeping its own copy. In each machine cycle the CPU puts a 5-bit command
//! on the ROMC lines; all devices obey it on their copies, and the one device
//! whose copy addresses its own memory drives the 8-bit data bus. \[1]\[3]
//! (official-doc).
//!
//! Clock. The CPU generates the two system clocks from its crystal or
//! external input: Φ at the input frequency (1 to 2 MHz, no division) and
//! WRITE, one pulse per machine cycle. A machine cycle is **short** (4 Φ) or
//! **long** (6 Φ). \[1] §2.3 and §2.5, \[3] (official-doc). The core never
//! counts time: [`Cycle::length`] tells the board how many Φ periods the
//! cycle takes.
//!
//! Every instruction ends with the fetch of the next opcode (ROMC 00), and
//! the work of a one-cycle instruction happens during that fetch. The cycle
//! counts in this header include that closing fetch, as the manuals' do.
//!
//! Evidence tags follow `docs/process/CLEAN-ROOM.md`. Everything here comes
//! from the manufacturer's documents \[1]\[2]\[3] unless a tag says otherwise.
//! Emulators were read afterwards for the gaps \[5]\[6]; no firmware listing
//! was read.
//!
//! # Register / port map
//!
//! ```text
//! In the CPU
//! A        7..0   accumulator
//! W        4..0   status: bit 4 ICB, 3 OVF, 2 ZERO, 1 CARRY, 0 SIGN
//! ISAR     5..0   scratchpad pointer: ISARU (bits 5..3), ISARL (bits 2..0)
//! r0..r63  7..0   scratchpad. r9 = J, r10:r11 = H, r12:r13 = K, r14:r15 = Q
//! port 0   7..0   I/O port on the CPU (INS 0 / OUTS 0)
//! port 1   7..0   I/O port on the CPU (INS 1 / OUTS 1)
//!
//! In every memory device (one copy each)
//! PC0     15..0   program counter
//! PC1     15..0   stack register: one return address
//! DC0     15..0   data counter
//! DC1     15..0   auxiliary data counter; 3852 and 3853 only, not the 3851
//!
//! W bit    meaning when 1
//! SIGN     bit 7 of the result is 0 (the complement of the sign bit)
//! CARRY    carry out of bit 7
//! ZERO     the result is zero
//! OVF      carry out of bit 7 differs from carry out of bit 6
//! ICB      interrupt requests are acknowledged
//!
//! ROMC  len  action in the memory devices (DB = data bus)
//! 00    S/L  DB <- (PC0); PC0 + 1                 opcode fetch
//! 01    L    DB <- (PC0); PC0 + signed DB         relative branch
//! 02    L    DB <- (DC0); DC0 + 1
//! 03    L/S  DB <- (PC0); PC0 + 1                 immediate operand
//! 04    S    PC0 <- PC1
//! 05    L    (DC0) <- DB; DC0 + 1
//! 06    L    DB <- DC0 high
//! 07    L    DB <- PC1 high
//! 08    L    PC1 <- PC0; PC0 <- DB:DB             reset; the CPU drives 0
//! 09    L    DB <- DC0 low
//! 0A    L    DC0 + signed DB
//! 0B    L    DB <- PC1 low
//! 0C    L    DB <- (PC0); PC0 low <- DB
//! 0D    S    PC1 <- PC0 + 1
//! 0E    L    DB <- (PC0); DC0 low <- DB
//! 0F    L    DB <- vector low; PC1 <- PC0; PC0 low <- DB
//! 10    L*   freeze the interrupt priority chain   (* the core uses S: U-4062)
//! 11    L    DB <- (PC0); DC0 high <- DB
//! 12    L    PC1 <- PC0; PC0 low <- DB
//! 13    L    DB <- vector high; PC0 high <- DB; the device drops its request
//! 14    L    PC0 high <- DB
//! 15    L    PC1 high <- DB
//! 16    L    DC0 high <- DB
//! 17    L    PC0 low <- DB
//! 18    L    PC1 low <- DB
//! 19    L    DC0 low <- DB
//! 1A    L    port addressed in the previous cycle <- DB
//! 1B    L    DB <- port addressed in the previous cycle
//! 1C    L/S  nothing
//! 1D    S    DC0 <-> DC1 in devices that have DC1
//! 1E    L    DB <- PC0 low                         (used by no instruction)
//! 1F    L    DB <- PC0 high                        (used by no instruction)
//! ```
//!
//! The ROMC table is \[1] Table 2-5 and \[3] Table 5 (official-doc).
//!
//! # Behaviour and quirks
//!
//! ## 1. Machine cycles
//!
//! A short cycle is 4 periods of Φ and a long cycle is 6. An instruction is a
//! fixed list of cycles, each with one ROMC state, except that a conditional
//! branch chooses its second cycle by its test. \[1] §2.5 and Table 2-7.
//!
//! ## 2. The memory side of the bus
//!
//! 1. Every device updates its own PC0, PC1 and DC0 in every cycle, whether
//!    or not it drives the bus ([`AddressRegisters::commit`]).
//! 2. States that read memory are answered by the device whose own register
//!    points into its address space. If no device answers, the CPU latches an
//!    undriven bus; what it reads is board-specific.
//! 3. States 06, 07, 09 and 0B (and 1E, 1F) put a register byte on the bus.
//!    Only the device whose address space contains that register's value
//!    answers, so a register that points at unpopulated space cannot be
//!    read back. \[1] §4.3.
//! 4. The 3851 has no DC1 and ignores state 1D. After `XDC`, a 3851 and a
//!    3852/3853 on the same bus hold different DC0 values, and two devices
//!    can answer a DC0 read at once. \[1] §4.3.3 (official-doc). What the bus
//!    carries then is U-4063.
//! 5. States 0C, 0E and 11 do not advance PC0; `DCI` adds explicit 03 cycles
//!    for that.
//! 6. An I/O port is addressed by the byte on the bus in the cycle before
//!    state 1A or 1B: the operand of `IN`/`OUT` (state 03) or the port number
//!    the CPU drives during state 1C for `INS`/`OUTS`.
//!
//! ## 3. Instruction set
//!
//! ### 3.1 Scratchpad operand `r`
//!
//! The low four bits of the `r` rows select: 0 to 11 the scratchpad byte of
//! that number; 12 the byte ISAR points at; 13 the same, then ISARL + 1;
//! 14 the same, then ISARL − 1; 15 is not allowed. Only the low octal digit
//! of ISAR steps, wrapping inside its group of eight, and the step happens
//! after the access. \[1] Table 2-6, \[2] Table 6-2.
//!
//! ### 3.2 Opcode table
//!
//! Cycles list the ROMC state of each cycle with its length, closing fetch
//! included. Status columns are OVF, ZERO, CARRY, SIGN: `*` set from the
//! result, `0`/`1` forced, `-` unchanged. `P` marks a privileged instruction
//! (§6.2). \[1] Table 2-7, cross-checked with \[3] Table 3 (official-doc).
//!
//! ```text
//! opcode   mnemonic            cycles                 phi OZCS  notes
//! 00-03    LR A,KU|KL|QU|QL    S00                    4   ----
//! 04-07    LR KU|KL|QU|QL,A    S00                    4   ----
//! 08       LR K,P              L07 L0B S00            16  ----  K <- PC1
//! 09       LR P,K              L15 L18 S00            16  ----  PC1 <- K
//! 0A       LR A,IS             S00                    4   ----
//! 0B       LR IS,A             S00                    4   ----
//! 0C       PK                  L12 L14 S00            16  ----  PC1 <- PC0; PC0 <- K    P
//! 0D       LR P0,Q             L17 L14 S00            16  ----  PC0 <- Q
//! 0E       LR Q,DC             L06 L09 S00            16  ----
//! 0F       LR DC,Q             L16 L19 S00            16  ----
//! 10       LR DC,H             L16 L19 S00            16  ----
//! 11       LR H,DC             L06 L09 S00            16  ----
//! 12       SR 1                S00                    4   0*01
//! 13       SL 1                S00                    4   0*0*
//! 14       SR 4                S00                    4   0*01
//! 15       SL 4                S00                    4   0*0*
//! 16       LM                  L02 S00                10  ----  A <- (DC0); DC0 + 1
//! 17       ST                  L05 S00                10  ----  (DC0) <- A; DC0 + 1
//! 18       COM                 S00                    4   0*0*
//! 19       LNK                 S00                    4   ****  A + CARRY
//! 1A       DI                  S1C S00                8   ----
//! 1B       EI                  S1C S00                8   ----                          P
//! 1C       POP                 S04 S00                8   ----  PC0 <- PC1              P
//! 1D       LR W,J              S1C S00                8   ****  all five bits           P
//! 1E       LR J,W              S00                    4   ----
//! 1F       INC                 S00                    4   ****
//! 20       LI ii               L03 S00                10  ----
//! 21-23    NI|OI|XI ii         L03 S00                10  0*0*
//! 24       AI ii               L03 S00                10  ****
//! 25       CI ii               L03 S00                10  ****  ii - A, A unchanged
//! 26       IN pp               L03 L1B S00            16  0*0*
//! 27       OUT pp              L03 L1A S00            16  ----                          P
//! 28       PI aaaa             L03 S0D L0C L14 S00    26  ----  A <- high byte          P
//! 29       JMP aaaa            L03 L0C L14 S00        22  ----  A <- high byte          P
//! 2A       DCI aaaa            L11 S03 L0E S03 S00    24  ----
//! 2B       NOP                 S00                    4   ----
//! 2C       XDC                 S1D S00                8   ----
//! 2D-2F    (undefined)                                                                  U-4060
//! 30-3E    DS r                L00                    6   ****  r + FF; long fetch
//! 40-4E    LR A,r              S00                    4   ----
//! 50-5E    LR r,A              S00                    4   ----
//! 60-67    LISU n              S00                    4   ----
//! 68-6F    LISL n              S00                    4   ----
//! 70-7F    LIS n               S00                    4   ----  70 is CLR
//! 80-87    BT t,d   taken      S1C L01 S00            14  ----  (t AND W) != 0
//!                   not taken  S1C S03 S00            12
//! 88       AM                  L02 S00                10  ****
//! 89       AMD                 L02 S00                10  ****  decimal, §4.4
//! 8A-8C    NM|OM|XM            L02 S00                10  0*0*
//! 8D       CM                  L02 S00                10  ****  (DC0) - A
//! 8E       ADC                 L0A S00                10  ----  DC0 + signed A
//! 8F       BR7 d    taken      L01 S00                10  ----  ISARL != 7
//!                   not taken  S03 S00                8
//! 90-9F    BF t,d   taken      S1C L01 S00            14  ----  (t AND W) = 0; 90 is BR
//!                   not taken  S1C S03 S00            12
//! A0-A1    INS 0|1             S1C S00                8   0*0*
//! A4-AF    INS p               L1C L1B S00            16  0*0*
//! B0-B1    OUTS 0|1            S1C S00                8   ----
//! B4-BF    OUTS p              L1C L1A S00            16  ----                          P
//! C0-CE    AS r                S00                    4   ****
//! D0-DE    ASD r               S1C S00                8   ****  decimal, §4.4
//! E0-EE    XS r                S00                    4   0*0*
//! F0-FE    NS r                S00                    4   0*0*
//! -        interrupt           (10) L1C L0F L13 S00   22+       §6.1
//! -        reset               S1C L08 S00            14        §6.4
//! ```
//!
//! ### 3.3 Branch target
//!
//! State 01 adds the displacement while PC0 addresses the displacement byte,
//! so the target is the address of the opcode plus one plus the signed
//! displacement. A branch that is not taken skips the byte with a short 03.
//!
//! ### 3.4 Undefined codes
//!
//! `2D`–`2F`, the `r = 15` codes (`3F 4F 5F CF DF EF FF`) and ports 2 and 3
//! of `INS`/`OUTS` (`A2 A3 B2 B3`) are absent from the instruction tables.
//! The core runs all of them as a one-cycle no-operation, as the two
//! reference emulators do \[5]\[6] (consensus; not measured, U-4060).
//!
//! ## 4. Arithmetic and status
//!
//! 1. Additions (`AS AI AM LNK INC DS`) set all four bits from the binary
//!    sum. `DS` adds `FF`, so CARRY is 1 unless the byte was 0.
//! 2. Logic, shifts, `COM` and port input set ZERO and SIGN and clear OVF
//!    and CARRY. A shifted-out bit is not kept in CARRY.
//! 3. `CI` and `CM` compute operand + NOT A + 1 (operand minus accumulator)
//!    and keep only the status. CARRY 1 means no borrow. \[2] §6.8.
//! 4. `ASD` and `AMD` expect the program to have added `66` to one operand.
//!    They add in binary, record the status, then add ten to each digit that
//!    produced no carry, without a carry between the digits. \[2] §6.4, §6.6.
//!    The manual calls only CARRY and ZERO meaningful afterwards. All four
//!    bits come from the binary sum, as in \[5] and \[6] (consensus, U-4061).
//! 5. `LR W,J` loads all five bits of W, ICB included; `LR J,W` stores them.
//!    `PI` and `JMP` overwrite A with the high byte of the address.
//!
//! ## 5. Sequencer
//!
//! [`F3850::request`] gives the pending cycle and [`F3850::complete_cycle`]
//! retires it with the data bus byte and the sampled inputs. The opcode in
//! progress was latched by the closing fetch of the instruction before it;
//! branch tests are taken at that moment, after the earlier instruction's
//! work, which is equivalent to testing in the branch's own first cycle
//! because nothing changes W or ISAR in between.
//!
//! ## 6. Interrupt and reset
//!
//! 1. Acknowledge: in the slot of the closing fetch the CPU issues state 10
//!    instead of 00, so PC0 still addresses the instruction that did not run.
//!    Then L1C, L0F (PC1 takes PC0, low vector byte), L13 (high vector byte,
//!    ICB cleared), S00. \[1] Figs. 3-11 and 3-12 show state 10 first; Table
//!    2-7 starts the list at 1C (official-doc, internally inconsistent: the
//!    length of the 10 cycle and the instant INT REQ is sampled are U-4062).
//! 2. No request is acknowledged at the end of a privileged instruction:
//!    `PK PI POP JMP OUT EI`, `LR W,J` and `OUTS` to any port other than
//!    ports 0 and 1. \[2] §8.2.1. The first instruction of a service routine
//!    and the first instruction after reset always run as well, because ICB
//!    is 0.
//! 3. The core uses the INT REQ level sampled at the end of the previous
//!    cycle to decide in the closing cycle (single-source (model choice),
//!    U-4062).
//! 4. Reset: ICB cleared, then S1C, L08 (PC1 takes PC0, PC0 becomes 0), S00.
//!    A, ISAR, the scratchpad, the port latches, DC0 and DC1 are not
//!    initialised. \[1] §2.1.8, \[2] §7.7 (U-4064 for power-on contents).
//!
//! ## 7. I/O ports
//!
//! 1. Ports are inverted in both directions: a logic 1 is the low level at
//!    the pin. Each bit is an output latch wired-AND with the outside world
//!    at the pin and read back through an input buffer, so in program terms
//!    an input reads `latch OR outside`; a program writes 0 to a bit before
//!    using it as an input. \[1] §2.4.6, \[2] §6.16–6.18 (official-doc for the
//!    rules, the formula is our derivation).
//! 2. Ports 0 and 1 are inside the CPU and use short cycles with `INS` and
//!    `OUTS`. The core keeps their latches ([`F3850::port_latch`]); the board
//!    supplies the value an input reads ([`Inputs::port_pins`]). `IN` and
//!    `OUT` with operand 0 or 1 reach the same ports through the long
//!    sequence; the core recognises the port number it fetched.
//! 3. Ports 4 and above belong to memory devices. Each 3851 has four port
//!    addresses chosen by its mask: two I/O ports, an interrupt control port
//!    and a timer, the last two write-only: see [`Psu3851`]. The 3853 uses
//!    `0C`–`0F`: see [`Smi3853`].
//!
//! # Known unknowns
//!
//! - U-4060 — Undefined opcodes and ports 2 and 3 of `INS`/`OUTS`. Use §3.4.
//! - U-4061 — OVF and SIGN after `ASD`/`AMD`, and results for non-decimal input. Use §4.4.
//! - U-4062 — Interrupt acknowledge: length of the state-10 cycle and the INT REQ sample instant. Use §6.1 and §6.3.
//! - U-4063 — DC0 divergence between devices with and without DC1 after `XDC`, and the bus value when two devices answer. Use §2.4.
//! - U-4064 — Power-on contents of the CPU and address registers, and the unused bits of `LR A,IS` and `LR J,W`. Use zero.
//! - U-4065 — 3851 details (a timer load right after a time-out, reads of write-only ports, power-on). See the `psu` module.
//!
//! # References
//!
//! 1. Fairchild Camera and Instrument, *F8 User's Guide*, document 67095665
//!    (1976), <https://archive.org/details/bitsavers_fairchildf_10195648>:
//!    §2 (3850: clocks, registers, Table 2-5 ROMC states, Table 2-6 operand
//!    codes, Table 2-7 instruction execution), §3 (3851: ports, timer,
//!    interrupt, Figs. 3-11 and 3-12), §4.3 (address registers and DC1),
//!    §5 (3853).
//! 2. Fairchild Camera and Instrument, *F8 Guide to Programming* (1977),
//!    <https://archive.org/details/bitsavers_fairchildfng1977_5888299>:
//!    ch. 2 (registers), ch. 6 (instructions, with worked status examples),
//!    §7.7 (reset), §8.2 (interrupts and privileged instructions).
//! 3. Fairchild, *F3850 Central Processing Unit* data sheet (1982),
//!    <https://archive.org/details/bitsavers_fairchildfralProcessingUnitdatasheet1982_5876308>:
//!    Table 3 (instruction execution), Table 5 (ROMC states), Table 7 (port
//!    characteristics).
//! 4. `TopEmu`, `docs/research/channelf/hardware.md` and `plan.md`.
//! 5. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/devices/cpu/f8/f8.cpp:227` (decimal add), `:636` and `:1684`
//!    (undefined codes), read for behaviour only.
//! 6. `BizHawk` at commit `b477505714cbfb0656f2022e3c904c007dbe2ab1`,
//!    `src/BizHawk.Emulation.Cores/CPUs/FairchildF8/F3850.Execute.cs:81` and
//!    `:210` (undefined codes), `F3850.Operations.cs:143` (decimal add), read
//!    for behaviour only.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod backplane;
mod cpu;
mod decode;
mod disasm;
mod interrupt;
mod psu;
mod romc;
mod sequence;
mod smi;

pub use alu::{ARITHMETIC, CARRY, ICB, OVERFLOW, SIGN, ZERO};
pub use backplane::{AddressRegisters, BusUse};
pub use cpu::{Bus, Cycle, F3850, Inputs, Registers, Snapshot};
pub use decode::{DECODE, Op, Reg, decode};
pub use disasm::Instruction;
pub use interrupt::InterruptLogic;
pub use psu::{Psu3851, PsuMask, PsuPins, PsuState, ROM_LEN};
pub use romc::{CycleLength, Romc};
pub use smi::{Smi3853, SmiPins, SmiState};
