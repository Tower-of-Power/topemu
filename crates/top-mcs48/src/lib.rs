// SPDX-License-Identifier: MPL-2.0
//! # Intel MCS-48 single-chip microcomputer (8048, 8035, 8049, 8039)
//!
//! **Used in:** Magnavox Odyssey², Philips Videopac G7000 and its
//! relatives, Videopac+ G7400 (8048 with a 1 KiB mask ROM that holds the
//! console firmware).
//!
//! ## Overview
//!
//! An 8-bit accumulator machine with program and data memory in separate
//! address spaces. The oscillator input is divided by 3 to give the state
//! clock and a machine cycle has 5 states, so **one machine cycle is 15
//! oscillator periods**. Every instruction takes one or two machine
//! cycles. (Official \[1] ch. 2.)
//!
//! | Part | Internal ROM | Internal RAM |
//! |---|---|---|
//! | 8048 | 1,024 bytes | 64 bytes |
//! | 8035 | none | 64 bytes |
//! | 8049 | 2,048 bytes | 128 bytes |
//! | 8039 | none | 128 bytes |
//!
//! Pins that matter to a board: `BUS` (8 bits, multiplexed address and
//! data), port 1 and port 2 (quasi-bidirectional; port 2 bits 0–3 also
//! carry program address bits 8–11 during an external fetch), `ALE`,
//! `PSEN` (external program fetch), `RD` and `WR` (external data), `PROG`
//! (expander strobe), the test inputs T0 and T1, `INT` (active low) and
//! `RESET`.
//!
//! This core advances one machine cycle per call to [`Mcs48::cycle`] and
//! performs the bus activity of that cycle through the [`Bus`] trait, so a
//! board can place each strobe against its own clocks.
//!
//! ## Registers and memory map
//!
//! ```text
//! A      8-bit accumulator
//! PC     12 bits. Bit 11 is the memory bank, see note 3
//! PSW    b7 CY  b6 AC  b5 F0  b4 BS  b3 reads 1  b2-b0 stack pointer
//! F1     user flag, not in PSW
//! DBF    memory bank flip-flop (SEL MB0 / SEL MB1), not in PSW
//! T      8-bit timer/counter, with a 5-bit prescaler in timer mode
//!
//! Internal RAM
//!   $00-$07  register bank 0 (R0-R7)
//!   $08-$17  stack, 8 levels of 2 bytes
//!   $18-$1F  register bank 1 (R0-R7)
//!   $20-$3F  general (to $7F on the 8049 and 8039)
//!
//! Program memory (12-bit address)
//!   $000  reset      $003  external interrupt      $007  timer interrupt
//! ```
//!
//! ### Opcode map
//!
//! Bytes/cycles are 1/1 unless noted. `--` has no documented instruction
//! on the 8048 (26 codes, U-4199). `r` is the low three bits (R0–R7) and
//! `i` the low bit (`@R0`, `@R1`). (Official \[1] ch. 4, checked against
//! the opcode table of \[3].)
//!
//! ```text
//!      x0/x1          x2            x3            x4        x5         x6         x7         x8-xF
//! 0x   NOP / --       OUTL BUS,A*   ADD A,#n+     JMP+      EN I       --         DEC A      INS A,BUS* IN A,P1* IN A,P2* -- MOVD A,P4-P7*
//! 1x   INC @Ri        JB0+          ADDC A,#n+    CALL+     DIS I      JTF+       INC A      INC Rr
//! 2x   XCH A,@Ri      --            MOV A,#n+     JMP+      EN TCNTI   JNT0+      CLR A      XCH A,Rr
//! 3x   XCHD A,@Ri     JB1+          --            CALL+     DIS TCNTI  JT0+       CPL A      -- OUTL P1,A* OUTL P2,A* -- MOVD P4-P7,A*
//! 4x   ORL A,@Ri      MOV A,T       ORL A,#n+     JMP+      STRT CNT   JNT1+      SWAP A     ORL A,Rr
//! 5x   ANL A,@Ri      JB2+          ANL A,#n+     CALL+     STRT T     JT1+       DA A       ANL A,Rr
//! 6x   ADD A,@Ri      MOV T,A       --            JMP+      STOP TCNT  --         RRC A      ADD A,Rr
//! 7x   ADDC A,@Ri     JB3+          --            CALL+     ENT0 CLK   JF1+       RR A       ADDC A,Rr
//! 8x   MOVX A,@Ri*    --            RET*          JMP+      CLR F0     JNI+       --         ORL BUS,#n+ ORL P1,#n+ ORL P2,#n+ -- ORLD P4-P7,A*
//! 9x   MOVX @Ri,A*    JB4+          RETR*         CALL+     CPL F0     JNZ+       CLR C      ANL BUS,#n+ ANL P1,#n+ ANL P2,#n+ -- ANLD P4-P7,A*
//! Ax   MOV @Ri,A      --            MOVP A,@A*    JMP+      CLR F1     --         CPL C      MOV Rr,A
//! Bx   MOV @Ri,#n+    JB5+          JMPP @A*      CALL+     CPL F1     JF0+       --         MOV Rr,#n+
//! Cx   -- / --        --            --            JMP+      SEL RB0    JZ+        MOV A,PSW  DEC Rr
//! Dx   XRL A,@Ri      JB6+          XRL A,#n+     CALL+     SEL RB1    --         MOV PSW,A  XRL A,Rr
//! Ex   -- / --        --            MOVP3 A,@A*   JMP+      SEL MB0    JNC+       RL A       DJNZ Rr,a+
//! Fx   MOV A,@Ri      JB7+          --            CALL+     SEL MB1    JC+        RLC A      MOV A,Rr
//!
//!   * one byte, two cycles        + two bytes, two cycles
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Flags.** `ADD` and `ADDC` set CY from bit 7 and AC from bit 3.
//!    `RLC`/`RRC` rotate through CY. `CLR C`/`CPL C` change CY only.
//!    `INC`, `DEC`, `DJNZ`, the logic instructions, `SWAP`, `RL`, `RR`,
//!    `XCH` and `XCHD` change no flag. `JZ`/`JNZ` test the accumulator;
//!    there is no zero flag. (Official \[1] ch. 4.)
//! 2. **Decimal adjust.** If the low digit is above 9 or AC is set, 6 is
//!    added to the accumulator; then, if the high digit is above 9 or CY
//!    is set, 6 is added to the high digit; CY is set on overflow and
//!    cleared otherwise. (Official \[1] p. 4-12.) The text leaves two
//!    cases open (U-4200); this core keeps CY set when it was set on
//!    entry and sets it when the first step carries out of the byte, the
//!    reading under which multi-byte decimal addition works and the
//!    behaviour of the reference \[5].
//! 3. **Program counter and memory banks.** Incrementing changes the low
//!    11 bits only, so execution wraps inside a 2 KiB bank. `JMP` and
//!    `CALL` copy DBF into bit 11; `SEL MB0`/`SEL MB1` change only DBF.
//!    `RET` and `RETR` restore the saved address and leave DBF alone.
//!    While an interrupt is in service, `JMP` and `CALL` force bit 11 to
//!    0; DBF can still be changed and the change survives `RETR`.
//!    (Official \[1] §2.1, ch. 4.) `RET` forces it to 0 there too, while
//!    `RETR` ends the service first and restores all 12 bits (reference
//!    \[5]).
//! 4. **Page rules.** Conditional jumps and `DJNZ` replace PC bits 0–7.
//!    The manual states that a `DJNZ` or `MOVP` at location 255 of a page
//!    acts on the following page. This core takes the page from the
//!    address of the operand byte for jumps, and from the incremented PC
//!    for `MOVP A,@A` and `JMPP @A`. `MOVP3 A,@A` reads page 3 of
//!    the lower bank from anywhere (reference \[5]). The cases the manual does not state are U-4201.
//!    (Official \[1] pp. 4-14, 4-23 for the stated cases; inferred for
//!    the rest.)
//! 5. **Stack.** A call or an interrupt stores PC and PSW bits 7–4 at RAM
//!    `8 + 2 × SP` and increments SP modulo 8. The low byte of the pair
//!    is PC bits 7–0 and the high byte is PSW bits 7–4 with PC bits 11–8
//!    (the order comes from a figure and is `unverified` as text, \[1]
//!    §2.1.7). `RET` restores PC only; `RETR` also restores PSW bits 7–4
//!    and ends the interrupt. `MOV PSW,A` writes the stack pointer too.
//! 6. **Interrupts.** `INT` is level sensitive and is sampled once per
//!    instruction, in its last machine cycle. With an interrupt in
//!    service nothing else is accepted until `RETR`. The external request
//!    has priority; a timer request stays latched. Entry behaves as a
//!    `CALL` to location 3 or 7. `JNI` reads the pin whatever the enable
//!    state. (Official \[1] §2.1.9.) Entry takes two cycles (reference
//!    \[5]). A timer request is sampled like the pin, so one raised in the
//!    last cycle of an instruction waits for the end of the next one;
//!    this follows from a hardware test, see note 8. The sample state
//!    inside the cycle is U-4203.
//! 7. **Timer flag and timer request.** Every overflow from `$FF` to
//!    `$00` sets the timer flag, which `JTF` tests and clears. An
//!    overflow also latches an interrupt request, but only while timer
//!    interrupts are enabled; the latch is cleared by the call to
//!    location 7 and by `DIS TCNTI`. (Official \[1] §2.1.10.)
//! 8. **Timer and counter.** `STRT T` clears the prescaler, which starts
//!    one cycle later and counts one step per 32 machine cycles. With
//!    the timer at `$FF`, a `MOV A,T` behind 31 `NOP`s still reads `$FF`
//!    and behind 32 reads 0, and the interrupt is taken after 34
//!    one-cycle instructions. (Measured on an 8048, reported in the notes
//!    of \[5], whose own timer runs two cycles early.) `STRT CNT` counts high-to-low
//!    transitions of T1, sampled once per machine cycle. `MOV T,A` does
//!    not clear the prescaler. (Official \[1] §2.1.10.) T1 is
//!    sampled at the start of state 3 (single-source \[2], U-4203).
//! 9. **Ports.** Port 1 and port 2 outputs are latched and inputs are
//!    not: a read returns the latch combined by AND with the
//!    level outside. `ANL` and `ORL` on a port work on the latch
//!    (reference \[5], U-4202).
//!    `BUS` is latched by `OUTL BUS,A`, read with a strobe by
//!    `INS A,BUS`, and its latch is lost by `MOVX`. During an external
//!    program fetch the low nibble of port 2 carries address bits 8–11 and
//!    the latched value returns afterwards. (Official \[1] §2.1.4.)
//! 10. **Expander.** `MOVD`, `ANLD` and `ORLD` talk to an 8243 on the low
//!     nibble of port 2 with `PROG`. The access goes through the port 2
//!     latch, whose low nibble keeps the data written, or ones after a
//!     read (reference \[5], U-4202).
//! 11. **Reset.** PC, stack pointer, register bank and memory bank are
//!     cleared; both ports are set to all ones; interrupts are disabled;
//!     the timer is stopped and its flag cleared; F0 and F1 are cleared;
//!     the T0 clock output is off. A, CY, AC, RAM and the timer value are
//!     not affected. (Official \[1] §2.1.12.)
//! 12. **Undefined opcodes.** Nothing is documented. This core treats the
//!     26 codes as one-cycle instructions without effect and reports them
//!     (U-4199).
//! 13. **Positions inside a machine cycle.** A cycle has five states of
//!     three oscillator periods. (Official \[1] §2.1.11 and the cycle
//!     timing and instruction timing figures, pages 2-10 and 2-11 of the
//!     1978 edition.)
//!     - The opcode is read in state 1 and PC is incremented in state 2.
//!     - A conditional jump samples its condition in state 3 of its first
//!       cycle. The timer counts in state 4, so `JTF` does not see an
//!       overflow of its own first cycle.
//!     - `STRT` and `STOP` act in state 5, after the count.
//!     - `OUTL` changes its latch in state 5 of the first cycle. `ANL` and
//!       `ORL` on a port or `BUS` do so in state 4 of the second.
//!     - `MOVX`: the address is on `BUS` from state 3 of the first cycle;
//!       `RD` or `WR` falls in the middle of state 5 and rises at the end
//!       of state 2 of the second. `INS` and `IN` read in that state 2,
//!       and `PROG` rises at its end.
//!     - `ALE` is high from the middle of state 3 to the middle of state
//!       4, which is where `INT` is sampled. This core takes all pins at
//!       the start of state 3.
//!     - The end of a `MOVX` strobe and the sample fall on the same
//!       boundary. The strobe comes first: the sample of that cycle sees
//!       what the access changed. The figure shows this order for `INT`,
//!       since `ALE` rises after `RD` and `WR`. For T0 and T1 it is a
//!       choice (U-4203).
//!
//! ## Known unknowns
//!
//! - U-4199 — behaviour of the 26 undefined opcodes on NMOS parts.
//! - U-4200 — `DA A` carry in the two cases the manual leaves open.
//! - U-4201 — page of a jump at a page end, `JMPP` at 255, `MOVP3` in the
//!   upper bank.
//! - U-4202 — `ANL`/`ORL` port source, port 2 nibble after an expander
//!   access.
//! - U-4203 — sample point of T1 in counter mode, and interrupt entry
//!   length.
//!
//! ## References
//!
//! 1. Intel, *MCS-48 Microcomputer User's Manual*, 1976 edition
//!    (<https://archive.org/details/Intel_MCS-48_Microcomputer_Users_Manual>)
//!    and 1978 edition (<https://archive.org/details/manuallib-id-2619470>),
//!    chapter 2 "The single component MCS-48 system" and chapter 4
//!    "Instruction set". Official. Read as text, and the
//!    figures of pages 2-10 and 2-11 as images.
//! 2. *Grokking the MCS-48 System*, v3.5.2
//!    (<https://devsaurus.github.io/mcs-48/mcs-48.pdf>). A compilation of
//!    later Intel manual and data sheet material. Single-source; used
//!    where \[1] is silent.
//! 3. Wikipedia, "Intel MCS-48", instruction set table
//!    (<https://en.wikipedia.org/wiki/Intel_MCS-48>). Cross-check of the
//!    opcode map.
//! 4. Tower of Power, `docs/research/odyssey2/README.md` §2.1 and
//!    `docs/research/odyssey2/plan.md` (decisions D3 and D12).
//! 5. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/devices/cpu/mcs48/mcs48.cpp:11-46` (notes with hardware tests),
//!    `:475-635` (stack, jumps, expander), `:710-725` (`DA A`), `:860-945`
//!    and the interrupt and timer code after the opcode table. Read for
//!    behaviour; no code was taken.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod bus;
mod cpu;
mod disasm;
mod exec;
mod table;

#[cfg(test)]
mod tests;

pub use bus::{Bus, ExpanderOp, Fetch, Inputs, Port, ProgramSource};
pub use cpu::{Mcs48, Model, Phase, RAM_MAX, Registers, Step, TimerMode};
pub use disasm::Instruction;
pub use table::{Entry, Mnemonic, Operand, TABLE, decode};

/// Oscillator periods per machine cycle (state clock = oscillator ÷ 3,
/// five states per cycle). Official \[1] ch. 2.
pub const OSCILLATOR_PERIODS_PER_CYCLE: u32 = 15;
/// Machine cycles per timer count in timer mode. Official \[1] §2.1.10.
pub const TIMER_PRESCALE: u8 = 32;
/// States from the start of a cycle to the sample of the input pins
/// (note 13).
pub const SAMPLE_STATES: u8 = 2;
/// States from the start of a cycle to the end of `RD`, `WR` and `PROG`,
/// and to the port reads (note 13).
pub const EXTERNAL_STATES: u8 = 2;
/// States from the start of a cycle to the latch change of `OUTL`.
const OUTL_STATES: u8 = 4;
/// States from the start of a cycle to the latch change of `ANL` and `ORL`
/// on a port or `BUS`.
const LOGIC_STATES: u8 = 3;
/// Program address of the reset entry.
pub const VECTOR_RESET: u16 = 0x000;
/// Program address called by an external interrupt.
pub const VECTOR_EXTERNAL: u16 = 0x003;
/// Program address called by a timer/counter interrupt.
pub const VECTOR_TIMER: u16 = 0x007;
