// SPDX-License-Identifier: MPL-2.0
//! Hudson Soft `HuC6280` / `HuC6280A` — CPU, MMU, timer, IRQ controller and I/O port.
//!
//! # Used in
//!
//! PC Engine, TurboGrafx-16, `SuperGrafx`, and the CPU side of CD-ROM², Super
//! CD-ROM², Duo, Arcade Card and LD-ROM² systems. The board supplies memory,
//! controller pins, video devices and external IRQ lines. The on-chip PSG
//! has its own specification. \[1]\[2]\[3] (official for chip functions,
//! single-source (Mesen2) for the reference system integration).
//!
//! # Overview
//!
//! An 8-bit CMOS 65C02-family core with a 16-bit logical PC and a 21-bit
//! external address bus. The oscillator runs at 21,477,270 Hz in the
//! reference system. High speed uses one CPU cycle per 3 master clocks
//! (about 7.16 MHz), low speed one per 12 master clocks (about 1.79 MHz).
//! The timer uses the /3 clock at either speed. Each byte of an ordinary
//! instruction, stack access or vector is translated separately. Keep CPU
//! cycles and master clocks distinct. \[1]\[2]\[3]\[4]\[5] (official for
//! CPU and timer structure, consensus for dividers).
//!
//! # Register / port map
//!
//! | CPU register | Width | Meaning |
//! |---|---:|---|
//! | A, X, Y | 8 | Accumulator and indices |
//! | S | 8 | Stack offset in logical page $21 |
//! | PC | 16 | Logical program counter |
//! | P | 8 | From bit 7 to bit 0, N V T B D I Z C. B is synthesized in stack images |
//! | MPR0–7 | 8 each | Physical page selections for logical $0000–1FFF through $E000–FFFF |
//! | MPR latch | 8 | Last value driven by a nonzero-mask TAM or TMA |
//! | I/O buffer | 8 | Held bits from on-chip peripheral register accesses |
//!
//! Register layout and MMU are official \[1]. MPR and I/O latch behavior
//! follows notes 2 and 10.
//!
//! The following offsets are in physical bank $FF ($1FE000 + offset).
//! If MPR0 is $FF the offsets are also logical addresses. In any other
//! mapped window, use the same low 13 bits. \[1]\[2]\[3]\[4] (official
//! for the chip map, consensus for mirroring and board decode).
//!
//! | Offset | Read | Write / decode |
//! |---|---|---|
//! | $0000–03FF | VDC or `SuperGrafx` VPC/VDC | Video device, CPU wait per note 12 |
//! | $0400–07FF | VCE | VCE, CPU wait per note 12 |
//! | $0800–0BFF | I/O buffer | PSG, also latch full written byte |
//! | $0C00–0FFF, even | Timer count in bits 6:0, held bit 7 | Reload latch in bits 6:0 |
//! | $0C00–0FFF, odd | Same timer read | Enable in bit 0 |
//! | $1000–13FF | Port K | Port O. Console uses bit 0 SEL and bit 1 CLR |
//! | $1400–17FF, low 2 bits 0/1 | I/O buffer | Latch full byte |
//! | $1400–17FF, low 2 bits 2 | Disable mask in bits 2:0, held 7:3 | Disable mask in bits 2:0 |
//! | $1400–17FF, low 2 bits 3 | Raw IRQ requests in bits 2:0, held 7:3 | Any value acknowledges timer IRQ |
//! | $1800–1BFF | CD/board decode, $FF if absent | CD/board decode |
//! | $1C00–1FFF | $FF on the base hardware profile | Unmapped |
//!
//! # Behaviour and quirks
//!
//! ## 1. Startup and vector map
//!
//! RESET sets I, clears D and T, selects low speed, forces MPR7 to $00,
//! disables the timer and clears its request and all IRQ disable bits.
//! The CPU reads logical $FFFE, then $FFFF, which translate to physical
//! $001FFE and $001FFF. The resulting little-endian word is the first PC.
//! MPR0–6, A/X/Y/S and N/V/Z/C have no defined reset value. Use the
//! deterministic reference power-cycle image: zero for those fields, the
//! I/O and MPR latches, timer reload/count and all IRQ requests. Timer
//! prescaler starts at 3072 master clocks. The chip's port O outputs high
//! on /RESET. At the board boundary initialize controller devices as
//! specified by the board. The reference's reset operation reconstructs
//! the console and reads the two vector bytes during construction,
//! outside its normal CPU cycle stream. Use those two reads in that
//! order as initialization. Detailed /RESET pin bus timing is U-1600.
//! \[1]\[2]\[3]\[4]\[6] (official for guaranteed reset state and vector,
//! single-source (Mesen2) for deterministic fill and reset sequencing).
//!
//! | Source in priority order | Logical vector (low, then high) |
//! |---|---|
//! | RESET | $FFFE–FFFF |
//! | NMI | $FFFC–FFFD |
//! | BRK | $FFF6–FFF7 |
//! | Timer | $FFFA–FFFB |
//! | IRQ1 | $FFF8–FFF9 |
//! | IRQ2 | $FFF6–FFF7 |
//!
//! The NMI pin is falling-edge-triggered and ignores I on the bare chip.
//! Retail PC Engine-family CPU integration has no NMI source. RESET and
//! BRK also ignore I and the controller mask. All non-reset vector
//! addresses use current MPR7. Bare-chip NMI edge qualification during
//! waits and interrupt entry is U-1610. \[1]\[2]\[3]\[4] (official for priority and
//! vector addresses, consensus for the PC Engine NMI integration).
//!
//! ## 2. Translation, stack and mapper instructions
//!
//! Logical address bits 15:13 select one MPR. That register supplies
//! physical bits 20:13, and logical bits 12:0 pass through unchanged.
//! Logical addresses and PC wrap at 16 bits. Zero-page address formation
//! is $2000 plus an 8-bit offset. An indexed zero-page offset and the
//! next byte of a zero-page pointer wrap at 8 bits before adding $2000.
//! Stack addresses are $2100 plus S, with modulo-256 decrement after a
//! push and increment before a pull. Push a word high then low, pull low
//! then high. These accesses use MPR1, which software can point at RAM,
//! ROM or I/O. Indexed absolute or indirect data calculations wrap at
//! 16 bits, including the second byte of an indirect JMP pointer.
//! \[1]\[2]\[3]\[4] (official for the MMU and stack, consensus for wrapping).
//!
//! TAM ($53) loads A into all MPRs selected by the immediate mask (bit i
//! selects `MPRi`). A nonzero mask also latches A. A zero mask changes
//! neither the latch nor the registers. TMA ($43) with a nonzero mask
//! bitwise ORs the selected MPR values, writes the result to both A and
//! the latch, and with a zero mask loads the held latch into A. Apply the
//! update at instruction completion, so the first subsequent fetch uses
//! the new map. Neither operation changes arithmetic flags. The manual
//! defines single-bit masks. Mednafen uses the highest selected MPR and
//! leaves A unchanged for mask zero. MAME matches that selection. ares
//! implements AND and documents its uncertainty. Geargrafx agrees with
//! Mesen2's OR and latch rules, which are the baseline (U-1601).
//! \[1]\[2]\[3]\[4]\[5]\[6]\[12] (official for single-bit masks, reference
//! divergence for multiple selections, hardware report for the zero-mask latch).
//!
//! ## 3. Opcode data and cycle vocabulary
//!
//! The adjacent `opcodes.csv` is the decode extract. It contains one row
//! for each hex byte $00–FF, including reserved opcodes. `bytes` counts
//! the consumed program bytes including the opcode. `base_cycles` counts
//! the cycles below including F, before conditional costs and board
//! waits. `extra_cycles` uses `-` for no CPU surcharge, `|` for independent
//! surcharges and `6*N` for the block body. BRA's taken cost is already
//! included. `flags` lists the possible writes other than the universal
//! consumption of T. P means a status pull. ADC/SBC preserve V in decimal
//! mode. The `sequence` field selects the recipe in notes 4 and 5.
//!
//! | Token | One CPU cycle |
//! |---|---|
//! | F | Opcode read at PC, then increment PC |
//! | O | Operand read at PC, then increment PC |
//! | D | Dummy read at current PC, with all mapped side effects and no PC increment |
//! | I | Internal cycle with no bus transaction |
//! | R(a), W(a) | One data read or write at logical address a |
//! | BR(a), BW(a) | One block-body source read or destination write at logical address a |
//! | P(v), Q | One stack byte push of v or pull as in note 2 |
//! | V(a) | Vector byte read at logical address a |
//! | S(port) | Special VDC strobe with the fetched immediate byte |
//!
//! Writes take a single byte. Unless a sequence explicitly takes PC
//! elsewhere, F and O account for all PC movement. O,O fetches a word
//! low then high. Within the nominal CPU cycle first advance board time,
//! then sample eligible IRQs (note 8), then apply its access or internal
//! action. The video device can add wait time (note 12). D is a real
//! address transaction. I never reads the last address or the next byte.
//! The CPU's indexed operations use internal cycles in place of extra
//! indexed dummy transactions and add no page-crossing cost. Reserved
//! bytes $0B, $1B, $2B, $33, $3B, $4B, $5B, $5C, $63, $6B, $7B, $8B,
//! $9B, $AB, $BB, $CB, $DB, $DC, $E2, $EB, $FB, $FC are single-byte
//! two-cycle NOPs (F,D), like $EA. The `HuC6280` has no WAI or STP opcode.
//! The CSV keeps $00 as two bytes because BRK reads the signature byte.
//! \[1]\[2]\[3]\[4]\[7] (official and consensus for decode of documented
//! instructions, measured NOP totals on TurboGrafx-16 \[3], single-source
//! (Mesen2) for detailed traces where sources differ, U-1602).
//!
//! Relative to the WDC 65C02, `HuC6280`-specific decode includes the
//! swaps and register clears, ST0/1/2, TAM/TMA, CSH/CSL, BSR, SET, TST
//! and the five block transfers. These replace some CMOS reserved
//! encodings. `HuC6280` retains the CMOS (zp) mode, bit set/reset and
//! bit branches, STZ, BRA, stack X/Y operations and indexed indirect
//! JMP. It assigns T to P bit 5, moves zero page, stack and vectors,
//! and gives every access its mapped address. Use this spec's fixed
//! address/branch costs, dummy/idle slots, interrupt entry, reserved
//! decode and flag rules when reusing any 65C02 semantics.
//! \[1]\[2]\[3]\[8] (official for instruction sets, single-source
//! (Mesen2) for the full execution cut).
//!
//! ## 4. Address preparation and ordinary sequences
//!
//! Every CSV row starts with F. In the following address table, `z` is
//! the zero-page offset operand, `w` is the absolute operand, and `u8` / `u16`
//! mean truncation, and `ptr(p)` is the little-endian word read from
//! $2000+p and $2000+u8(p+1) in that order. The notation for ptr in the
//! address column refers to the same two R cycles already listed in the
//! preparation column.
//!
//! | Mode | Assembly operand | Preparation after F | Value or address |
//! |---|---|---|---|
//! | imp | none | D | implicit registers |
//! | acc | A | D | A |
//! | imm | #imm | O | fetched byte |
//! | zp, zx, zy | zp / zp,X / zp,Y | O,I | $2000 + u8(z + 0/X/Y) |
//! | abs, ax, ay | abs / abs,X / abs,Y | O,O,I | u16(w + 0/X/Y) |
//! | ix | (zp,X) | O,I,R(pointer low),R(pointer high),I | ptr(u8(z+X)) |
//! | zi | (zp) | O,I,R(pointer low),R(pointer high),I | ptr(z) |
//! | iy | (zp),Y | O,I,R(pointer low),R(pointer high),I | u16(ptr(z)+Y) |
//! | iz, izx | #mask,zp / #mask,zp,X | O(mask),O(z),I | $2000 + u8(z + 0/X) |
//! | ia, iax | #mask,abs / #mask,abs,X | O(mask),O(low),O(high),I | u16(w + 0/X) |
//! | ai, axi | (abs) / (abs,X) | O,O,I | pointer address u16(w + 0/X) |
//! | rel, zr, blk, pad | relative / zp,relative / three words / BRK signature | see complete recipes in note 5 | — |
//!
//! For these sequences append the following to the address preparation.
//! Here e is the effective address. The action finishes on the last
//! listed cycle unless note 6 adds further work.
//!
//! | Sequence | Suffix and action |
//! |---|---|
//! | implied | No suffix. Includes accumulator operations, flag changes, transfers, clears and NOP |
//! | read | R(e) for memory forms. Immediate already has its byte. Apply the operation in note 6 |
//! | write | W(e) with the selected register or zero for STZ |
//! | modify | R(e),I,W(e) with modified result |
//! | modify-bit | R(e),I,I,W(e) with bit cleared/set. Use the digit in RMBn/SMBn |
//! | test | I,R(e),I. TST uses the fetched mask and the read byte |
//! | push | P(register). PHP pushes P with B=1 and T=0 |
//! | pull | I,Q. PLP restores P with bit 4 cleared in the reference register image |
//! | swap | I. Swap X/Y for SXY, A/X for SAX, A/Y for SAY |
//! | map-read | I,I. Complete TMA (note 2) |
//! | map-write | I,I,I. Complete TAM (note 2) |
//! | speed | Select new speed after D, then I at the new speed |
//! | vdc-strobe | I,S(0/2/3 for ST0/1/2), with board wait per note 12 |
//! | jump | Assign PC to e after normal absolute preparation |
//! | jump-indirect | R(e),R(u16(e+1)),I. Assign PC from those bytes after the second R |
//!
//! The RMW recipes issue one read and one write. CMOS 65C02 recipes
//! commonly have an extra dummy read at the modified address. Here the
//! intermediate slot is internal, and there is no NMOS write-back of
//! the old byte either. ares puts the internal slot(s) before the data
//! read for ordinary RMW and RMB/SMB, and puts both indirect JMP idles
//! before its pointer reads. Keep the Mesen2 order above. \[2]\[3]\[4]\[7]\[8]
//! (consensus for basic access counts and totals, single-source (Mesen2)
//! for exact ordering where the traces differ, U-1602).
//!
//! ## 5. Control flow and composed sequences
//!
//! Here each recipe includes F. A relative displacement is a signed
//! 8-bit addend to the PC after its displacement read. Use the full
//! logical PC for the sum and wrap at 16 bits. BPL/BMI test N=0/1,
//! BVC/BVS V=0/1, BCC/BCS C=0/1 and BNE/BEQ Z=0/1. The bit number
//! in BBRn/BBSn selects the tested bit at the zero-page address.
//!
//! | Sequence | Cycle order and result |
//! |---|---|
//! | branch | F,O. If taken, D,I then install target. Untaken leaves PC after O |
//! | branch-always | F,O,I,I then install target |
//! | branch-bit | F,O(z),I,O(displacement),I,R($2000+z). If the selected bit is clear for `BBRn` or set for `BBSn`, I,I then install target |
//! | call | F,O(target low),I,P(return high),P(return low),O(target high),I. Return word is the address of target high in the instruction. Install target after the final I |
//! | call-relative | F,O,I,P(return high),P(return low),I,I,I. Return word is the address of the displacement. Install the relative target after the final I |
//! | return-subroutine | F,D,I,Q(low),Q(high),I,I. Then PC = u16(pulled word + 1) |
//! | return-interrupt | F,D,I,Q(P),Q(low),Q(high),I. Restore P (clear B in the reference image) immediately after its pull, and PC after its high pull |
//! | break | F,O(signature),P(PC high),P(PC low),P(status),V($FFF6),V($FFF7),I. See note 8 for status, priority and timing |
//! | block | See note 7 for the complete sequence including F |
//!
//! Branches never add a boundary-crossing cycle, at either 256-byte
//! or 8 KiB boundaries. BSR takes eight cycles versus JSR's seven.
//! ares has the same totals for these paths but places several idles
//! or reads differently, including the second operand fetch of JSR.
//! Keep the order above. \[1]\[2]\[3]\[4]\[7]\[9] (official for instruction
//! semantics, consensus for base totals, single-source (Mesen2) for
//! exact ordering when in conflict, U-1602).
//!
//! ## 6. Flags, T mode and BCD
//!
//! Unless listed here or in the opcode row, retain the previous flag,
//! subject to T consumption. N is bit 7 and Z tests zero in the byte
//! result when a rule says NZ. Any explicit P restore uses the value
//! pulled, with bit 4 masked off. PHP and BRK force bit 4 in the stack
//! image, hardware interrupt entry forces it clear. Mesen2 keeps B
//! clear in the internal P image. A hardware-visible implementation
//! must synthesize these stack images regardless of the debugger's
//! rendering of B. \[1]\[2]\[3]\[7] (official and measured for stack images,
//! single-source (Mesen2) for the internal B representation).
//!
//! | Op family | Operation and flags |
//! |---|---|
//! | LDA/LDX/LDY | Copy operand to named register, NZ |
//! | TAX/TAY/TXA/TYA/TSX | Transfer first named register to second, NZ. S is the 8-bit stack offset |
//! | TXS | X to S, no arithmetic flags |
//! | PLA/PLX/PLY | Copy pulled byte to named register, NZ |
//! | STA/STX/STY/STZ | Write A/X/Y/zero, no arithmetic flags |
//! | CLA/CLX/CLY | Zero the named register and preserve arithmetic flags |
//! | SXY/SAX/SAY | Swap registers and preserve arithmetic flags |
//! | INC/DEC, INX/DEX, INY/DEY | Add/subtract one modulo 256, NZ |
//! | ASL/ROL | Shift left by one, outgoing bit 7 to C, incoming bit 0 is zero (ASL) or old C (ROL), NZ |
//! | LSR/ROR | Shift right by one, outgoing bit 0 to C, incoming bit 7 is zero (LSR) or old C (ROR), NZ |
//! | CMP/CPX/CPY | Subtract byte from A/X/Y mod 256 for NZ, C=1 if register >= byte. No register write |
//! | ORA/AND/EOR | Byte OR/AND/XOR, NZ |
//! | BIT including #imm | N=operand bit 7, V=bit 6, Z tests A AND operand for zero |
//! | TST | N=memory bit 7, V=bit 6, Z=(mask AND memory)==0 |
//! | TSB/TRB | Result is old byte OR A / old byte AND complement of A. Write result. N/V are old byte bits 7/6. Z tests the result |
//! | RMBn/SMBn | Clear/set the selected memory bit, no arithmetic flags |
//! | CLC/SEC, CLD/SED, CLI/SEI, CLV | Clear/set C, D or I, or clear V, as named |
//! | SET | Set T for the next instruction |
//!
//! Unlike the WDC 65C02, BIT immediate updates N and V, and TSB/TRB
//! set NZV as described above. `MacDonald`'s report assigns N/V to the
//! modified TSB/TRB byte and the manual describes bits from memory.
//! Mesen2, Mednafen and ares use the read byte. D has no effect on a
//! compare, shift or logical instruction. \[1]\[2]\[3]\[4]\[5]\[8]
//! (consensus for flag effects above, single-source (Mesen2) baseline
//! where contradicted by the hardware report, U-1603).
//! Z follows the written result in \[3] and in the captured `cpu-oracle`
//! trace. The vectors in \[7], generated from an unpinned Mesen build,
//! record Z from A AND the old byte instead. The vector test names that
//! exception.
//!
//! **T lifetime and access order.** Latch the old T and clear P.T at
//! instruction start, before F in the reference. Only ADC, AND, ORA and
//! EOR use that latch to redirect the ALU. Complete the ordinary
//! operand fetch/read first, then append R($2000+X),I,W($2000+X).
//! Use the read byte at $2000+X as the accumulator input and write the
//! result there. A is preserved. Set flags from the operation's result.
//! The nominal surcharge is three CPU cycles, with the decimal cycle
//! for ADC inserted before that write. With T clear, the four
//! operations use A. If T is set before any other opcode
//! (including SBC, PHP, BRK and reserved NOPs), its usual operation
//! runs and T is consumed. PLP and RTI may set a fresh T from the stack.
//! An IRQ accepted after SET and before the next opcode pushes T=1
//! before clearing it for the handler. RTI can restore that pending T.
//! ares reads the X-addressed byte before the instruction operand.
//! MAME extends T mode to SBC. Follow Mesen2's operand-first order and
//! the four instructions defined by Hudson. \[1]\[2]\[3]\[4]\[7]\[12] (official for the four
//! eligible operations and interrupt preservation, single-source
//! (Mesen2) for read order and the exact internal cycles, U-1602).
//!
//! **ADC and SBC.** Let a be the accumulator input (the T-memory byte
//! for ADC in T mode), b the operand, and c the old carry (0/1). Binary
//! ADC calculates a+b+c, writes the low byte, sets C for a sum over 255
//! and V for signed overflow. Binary SBC calculates a−b−(1−c), writes
//! the low byte, sets C for a nonnegative difference and V for signed
//! overflow. Signed overflow tests whether the corresponding exact sum
//! or difference on signed input bytes is outside −128..127. Both
//! update NZ from the resulting byte. D selects the following separate
//! integer arithmetic even if one of the source nibbles is outside
//! 0–9. No signed overflow flag update occurs in decimal mode.
//!
//! - Decimal ADC: add the low digits and c. If this sum is at least 10,
//!   add 6 to it and feed one carry into the sum of the two high digits.
//!   If the high sum is at least 10, add 6 to the high sum and set C.
//!   Otherwise clear C. Pack the low four bits of each corrected digit.
//! - Decimal SBC: subtract low digits and (1−c). If negative, subtract
//!   6 from that digit and feed one borrow into subtraction of the high
//!   digits. If the high difference is negative, subtract 6 from it and
//!   clear C. Otherwise set C. Pack the low four bits of each digit.
//! - In both cases set N and Z from the adjusted byte. Decimal adds
//!   one cycle after the ordinary operand access. It is D at next PC if
//!   the old T latch was clear. It is I if the old T latch was set,
//!   including SBC (which still uses and writes A). For T-mode ADC the
//!   extra I goes after R($2000+X),I and before W($2000+X).
//!
//! The digit rules include invalid BCD inputs as modeled by Mesen2.
//! Example with initial V=1: decimal $09+$00 with c=1 gives $10 and
//! preserves V. Decimal $00−$01 with c=1 gives $99 with C=0, N=1 and
//! preserves V. The manual's carry prose for subtraction is ambiguous
//! against the implemented no-borrow convention and opcode summary.
//! \[1]\[2]\[3]\[5]\[7] (official for the cycle surcharge, measured for
//! preserving V, single-source (Mesen2) for the extra-cycle bus choice
//! and exact invalid-digit behavior, U-1602 and U-1604).
//!
//! ## 7. Block transfers
//!
//! Seven encoded bytes: opcode, source low/high, destination low/high,
//! length low/high. A length of zero means 65,536 iterations. Source and
//! destination use logical addresses, translated on each access. The
//! table lists the current addresses for iteration k, starting at k=0.
//! All address arithmetic wraps at 16 bits.
//!
//! | Opcode | Mnemonic | Source | Destination |
//! |---|---|---|---|
//! | $73 | TII | src+k | dst+k |
//! | $C3 | TDD | src−k | dst−k |
//! | $D3 | TIN | src+k | dst |
//! | $E3 | TIA | src+k | dst+(k mod 2) |
//! | $F3 | TAI | src+(k mod 2) | dst+k |
//!
//! The alternator steps to base+1 even if the base is odd. Execute one
//! read and one write in order per iteration, so a later read observes
//! earlier overlapping writes. The setup pushes registers through MPR1
//! before fetching the six operand bytes. The pulls read the actual
//! stack memory, so a transfer overwriting the saved slots can change
//! the final X/A/Y. This also matters when operands overlap those slots.
//!
//! | Phase | Sequence | Nominal clocks in CPU cycles |
//! |---|---|---:|
//! | Setup | F,D,I,P(Y),P(A),P(X),O(src low),O(src high),O(dst low),O(dst high),O(len low),O(len high),I | 13 |
//! | Each byte | I,BR(src),I,BW(dst),I,I | 6 |
//! | Finish | I,Q(X),Q(A),Q(Y) | 4 |
//!
//! Latch the byte from BR for BW. Update source/destination, parity
//! and remaining length after the last I of the iteration before
//! deciding whether to loop. Transfers cost 17+6*N nominal CPU cycles
//! plus access waits. For example, 1 byte costs 23 cycles and a length
//! word of zero costs 393,233 cycles. All arithmetic flags are
//! preserved. The real chip uses X/Y/A as the low halves of its
//! source/destination/length while transferring. For reference
//! execution those working values can be held separately from the
//! architectural registers. The device clocks and IRQ samples continue
//! during the transfer. Take IRQs only after the final pull, with no
//! acceptance boundary in the setup or loop. ares fetches the six
//! operand bytes before pushing the stack and places all four
//! per-byte internal cycles after the write. Use Mesen2's order.
//! \[1]\[2]\[3]\[4]\[7] (official for count, register use and address
//! updates, measured for no IRQ service and stack ordering, single-source
//! (Mesen2) for exact phases, U-1602).
//!
//! **Block reads in the hardware window.** Keep BR distinguishable
//! from ordinary R across the CPU/board boundary. On a reported
//! TurboGrafx-16 measurement, block reads of the on-chip PSG, timer,
//! port and IRQ groups return zero without accessing the selected
//! peripheral or changing the I/O buffer. Mednafen, Geargrafx and ares
//! apply that rule for physical $1FE800–1FF7FF, including mirrors.
//! The hardware report names offsets $0800 through $1400 and does
//! not establish every mirror. Video and CD/board windows still get
//! their normal access behavior. BW accesses use ordinary writes and
//! update the I/O buffer in the on-chip groups. Pinned Mesen2 routes
//! BR through the ordinary read path, including read side effects
//! and data, so use that behavior for the Mesen2 baseline. Preserve
//! the BR qualifier so the measured distinction can be enabled when
//! the board contract resolves U-1605. The preamble's dummy and the
//! setup/restore stack accesses use their D/P/Q kinds.
//! \[2]\[3]\[4]\[5]\[6] (hw-measured for the reported range, secondary
//! emulator consensus for the full decode, single-source (Mesen2) for
//! the baseline divergence).
//!
//! ## 8. Interrupt acceptance and entry
//!
//! Raw controller state is bit 0 IRQ2, bit 1 IRQ1, bit 2 timer. IRQ1
//! follows the VDC request (both VDCs through the VPC on `SuperGrafx`).
//! IRQ2 is the external HuCard/expansion line, including CD when
//! fitted. IRQ1 and IRQ2 are level-sensitive active-low chip pins.
//! The CPU samples logical asserted bits. The timer request is a
//! sticky latch set by underflow, cleared only by acknowledgement or
//! reset. `eligible = raw & !disable & 7`. The P.I flag masks all
//! three for instruction acceptance. Masking leaves raw requests
//! readable. Entering a handler does not itself clear the source.
//! \[1]\[2]\[3]\[4] (official for masks and vectors, consensus for
//! level-sensitive inputs and the timer latch).
//!
//! For the reference trace, sample eligible bits on each CPU cycle
//! after advancing device clocks, before its access or register update.
//! Store zero when P.I is set. At retirement use the last such sample.
//! If its timer bit is set, require the timer bit to still be eligible
//! after the final effect (use raw and the current controller mask).
//! Then choose sampled IRQ1, then sampled IRQ2. Those two use the
//! sample even if their source falls at the last access. No new sample
//! made after a final effect can retroactively accept an IRQ. BRK uses
//! its own vector unconditionally. Select the vector before beginning
//! entry and keep it through all stack and vector cycles. \[1]\[2]\[4]
//! (official for final bus-cycle sampling and priority, single-source
//! (Mesen2) for the video-wait and timer recheck rules, U-1606).
//!
//! In particular CLI clears I after the sample of its final cycle,
//! so asserted requests normally get the next instruction first. SEI
//! can still enter on a sample taken with old I=0. PLP likewise polls
//! before installing P. RTI restores P early, so its later cycles
//! sample restored I and a still-asserted IRQ can immediately re-enter.
//! A final write acknowledging timer after CLI can cancel that IRQ.
//! A final VDC status read which clears IRQ1 still permits entry if
//! the preceding sample saw the request. The nominal video read wait
//! does not replace that sample, while the video write's post-access
//! idle does (note 12). \[2]\[4] (single-source (Mesen2) for the precise
//! reference rules, U-1606).
//!
//! A hardware IRQ takes eight nominal cycles after the completed
//! instruction: D,D,P(PC high),P(PC low),P(status),V(low),V(high),I.
//! Both dummy reads address the same next PC. For BRK use the eight
//! cycles in note 5, pushing PC at opcode address+2. Push the current D
//! and T, with B=0 for hardware IRQ or B=1 for BRK, then set I and
//! clear D and T before the vector reads. BRK has already consumed T
//! as an opcode, so its pushed T is clear. Vector high completes the
//! new PC before the internal tail. RTI pops P, PCL, PCH and resumes
//! at the restored PC. Further hardware requests wait for a later
//! instruction boundary. ares uses three lead-in idles for a hardware
//! IRQ and puts BRK's idle before the pushes. Keep the Mesen2 order.
//! \[1]\[2]\[3]\[4]\[7] (official for stack and vector semantics,
//! single-source (Mesen2) for exact cycle placement, U-1602).
//!
//! ## 9. Timer registers and phase
//!
//! Timer reload is written in bits 6:0 at even offsets in $0C00–0FFF,
//! and does not change the live count. At odd offsets bit 0 enables
//! the timer. The reference resets the prescaler to 3072 and copies
//! reload to count on *either* transition of enable (including 1→0).
//! Rewriting the current enable state leaves count and phase intact.
//! The prescaler advances only while enabled. Decrement once per
//! 3072 master clocks regardless of CPU speed, including elapsed
//! wait time. A tick at nonzero count decrements it. A tick at zero
//! reloads the current latch and asserts the timer request, even
//! with I or the timer disable bit set. Period in master clocks is
//! (reload+1) × 3072. Acknowledge and count are independent. Same-access
//! timing follows note 3: a clock tick can happen before the access
//! effect, so a same-cycle acknowledge can clear a newly set request.
//!
//! Both timer addresses read the live count, except when the count
//! is zero and the remaining prescale time is 15 master clocks or
//! less, when the reference supplies $7F. Read-time comparison is
//! after the cycle's advancement. Combine the seven-bit result with
//! bit 7 of the I/O buffer and store the composite back to that buffer.
//! Timer disable keeps the pending IRQ and, according to `MacDonald`'s
//! measurement and Geargrafx, freezes the old count rather than copying
//! reload. Mesen2's 1→0 path instead copies reload. The manual and
//! `MacDonald` also differ in what is reported around reload, and the
//! exact read window is unsettled. Keep Mesen2's rules here (U-1607).
//! \[1]\[2]\[3]\[4]\[5]\[6] (official for divisor, reload latch and
//! underflow, single-source (Mesen2) for stop readback and reference
//! choice of read window, also modeled by Geargrafx).
//!
//! ## 10. I/O buffer and controller port
//!
//! The I/O buffer holds eight bits from the on-chip peripheral range
//! $1FE800–1FF7FF. Every write there replaces all eight held bits,
//! including writes to the two unused IRQ slots. PSG reads and IRQ
//! slots 0/1 return the held byte. Timer reads replace bits 6:0.
//! IRQ slot 2 reads replace bits 2:0 with the active-high disable
//! mask. Slot 3 reads replace bits 2:0 with raw requests, independent
//! of the disable mask or P.I. Write to slot 2 updates its low three
//! disable bits. A write to slot 3 clears only the timer request and
//! updates the held byte. Reads of the controller port replace the
//! entire held byte. Other reads/writes (including external memory,
//! VDC/VCE and CD) do not update this latch. The latch is separate
//! from the MPR latch and from unmapped external bus values. ares
//! composes these read bytes without storing back. Mesen2 and Mednafen
//! store back. Geargrafx and Mednafen start the I/O buffer at $FF.
//! The deterministic Mesen2 startup value is $00 (U-1608).
//! \[1]\[2]\[3]\[4]\[5]\[6] (official for IRQ fields, consensus for
//! readback fields and write latching, single-source (Mesen2) startup).
//!
//! The CPU exposes an 8-bit latched output and 8-bit input. The board
//! assigns the input bits. Input 3:0 is the connected peripheral's
//! active-low nibble (or $F with no peripheral). Bits 5:4 read as 1.
//! Bit 6 is 0 for US TurboGrafx-16 and 1 for Japanese PC Engine-family
//! boards. Bit 7 is 0 when a CD unit is present, 1 when absent. On
//! output the console uses bit 0 SEL and bit 1 CLR. For a standard
//! two-button pad, CLR=1 returns a zero nibble. With CLR=0 and SEL=1,
//! nibble bits 0 through 3 are Up, Right, Down, Left. With SEL=0 they
//! are I, II, Select, Run. `MacDonald`'s directions table swaps Right
//! and Down relative to Mesen2. Use the reference pad mapping.
//! Peripheral-specific protocols belong to the board. The reference
//! uses the US bit in Auto mode and treats
//! a CD object supplied for `HuCard` save RAM as present without
//! requiring a disc or enabled drive timing. Supply region and
//! attached-CD capability from the board and use those values for
//! a chosen reference configuration. \[1]\[2]\[3]\[4]\[6]
//! (official for electrical port interface, measured/consensus for
//! pin assignment, single-source (Mesen2) for Auto and save-RAM policy).
//!
//! ## 11. Speed switches
//!
//! CSH ($D4) selects /3 and CSL ($54) selects /12. Both execute F,D at
//! the old speed, then switch and execute I at the new speed. Excluding
//! a wait on F or D, low→high costs 27 master clocks and high→low
//! costs 18. Same-speed CSH costs 9 and same-speed CSL costs 36.
//! The timer runs continuously on the master clock and keeps its
//! prescale phase. Apply changes to future cycles only. \[1]\[2]\[3]\[4]\[5]
//! (official for speed selection, consensus for transition cycle and
//! no extra speed-change penalty, single-source (Mesen2) for the
//! dummy read on cycle two).
//!
//! ## 12. VDC/VCE waits and direct strobes
//!
//! An ordinary read or write in physical $1FE000–1FE7FF adds one current
//! CPU cycle to its nominal cycle. This includes instruction fetch,
//! real dummy reads and block reads or writes landing there. On a
//! read the extra time elapses before reading the device with no extra
//! CPU IRQ sample. On a write apply the device effect, then take the
//! extra idle and sample IRQs after advancing that idle. There is one
//! transaction even when the access stretches. Note 8 defines sampling.
//! A separate VDC VRAM contention hold may extend the device effect
//! until its pending VRAM operation completes. The reference advances
//! that hold in 3-master-clock quanta and takes no CPU IRQ sample
//! within it. Video specifies when that hold is needed (including VDC
//! data reads waiting for a queued VRAM read and selected VRAM register
//! writes waiting for queued reads/writes). Geargrafx charges two
//! fixed extra cycles for block VDC accesses versus Mesen2's one.
//! Retain the Mesen2 baseline and track exact WAIT timing in U-1609.
//! \[2]\[3]\[5]\[6]\[10] (measured for video wait existence, single-source
//! (Mesen2) for fixed-wait placement, sampling and contention timing).
//!
//! ST0/ST1/ST2 issue S to VDC ports 0/2/3 (register select, data low,
//! data high) without consulting any MPR. Treat the transaction as a
//! dedicated strobe with PC-independent target. On a base board its
//! usual physical equivalents are $1FE000/$1FE002/$1FE003. `SuperGrafx`
//! routes it to VDC1 or VDC2 using the VPC selection bit at offset $0E.
//! It takes F,O,I,S plus the video write wait (five CPU cycles with the
//! fixed wait, before any waits on code fetches or VDC contention).
//! It does not update the internal I/O buffer. Some instruction
//! tables include the wait in the opcode's cost. The CSV counts the
//! four nominal cycles so the board can add the wait exactly once.
//! \[1]\[2]\[3]\[4]\[9] (official for strobe address pins, consensus
//! for VDC routing and total cost, single-source (Mesen2) for the
//! exact placement before the access and after the strobe).
//!
//! ## 13. Generator and continuation contract
//!
//! This extract provides the independent instruction side of ADR-0004
//! §5.2. The implementation issue (#505) can expand each CSV row with
//! its address and sequence recipes to produce the ordered expectation,
//! leaving the execution graph as a separate input. Keep the opcode,
//! operand, real dummy, data, stack, vector, special strobe, block
//! access and internal cycle tags distinct in validation. Every read
//! or write is one byte. Recipes specify logical address sources.
//! Translate at the access, except S. Each CPU cycle's IRQ sample is
//! before the cycle effect, with the retirement policy of note 8. A
//! video wait is external timing, with its sample policy from note 12.
//!
//! Check these properties before emitting execution tables:
//!
//! 1. Exactly 256 unique byte entries and every row has one F. F plus
//!    O count equals encoded length for every path. All listed modes
//!    and sequence names resolve and all extra-cycle cases are reachable.
//! 2. Compare the entire ordered access and sample sequence, including
//!    dummy address classes, PC increments, stack byte order, and all
//!    exits. Validate ordinary taken/untaken, bit taken/untaken, T and
//!    D independently and together where applicable (including the
//!    SBC decimal dummy-versus-idle distinction). Assert there is no
//!    page-cross path adding a cycle. Check direct strobes and BRK,
//!    and validate hardware IRQ entry as its own eight-cycle path.
//! 3. Check block setup, a six-cycle byte body and the four-cycle
//!    exit separately. Include first, next and final iterations and
//!    both alternating phases. Bound the iteration count at 65,536
//!    and retain a distinct transfer access identity. Assert the
//!    time equation before device waits and one retirement per transfer.
//! 4. A resumable core must retain the decoded continuation and only
//!    commit each event once, including if halted before a bus response.
//!    At a mid-instruction cut keep enough state for the next event:
//!    operand/address latches, branch path, T latch, sampled IRQs,
//!    divider, and any pending video strobe/read/wait phase. For a block
//!    transfer retain source/destination, remaining count with zero
//!    disambiguated, alternation phase and byte in transit, along with
//!    the actual stack state. Preserve timer prescale, requests, masks,
//!    I/O buffer and MPR latch across state save and reload.
//!
//! When #505 introduces the generator path, use the CPU's own
//! microprogram, committed deterministic output and reviewed action
//! and continuation locks. Changes to operation and continuation
//! identities use the versioning rules in ADR-0003 and ADR-0004.
//! The existing tablegen extract readers are CPU-specific. This CSV is
//! the `HuC6280` specification input for that work. \[11] (`TopEmu`
//! implementation contract). The hardware evidence is in notes 1–12.
//!
//! ## 14. `SingleStepTests` corpus
//!
//! `SingleStepTests` publishes an MIT-licensed `HuC6280` corpus, pinned in
//! reference \[7]. It has 256 files named `v1/NN.json.bin`, one per
//! opcode. The files are packed binary with an upstream transcoder to
//! plain JSON arrays. A JSON case has `name`, `opcode`, `initial`,
//! `final`, `num_cycles` and `cycles`. Each state gives A/X/Y/S/P/PC,
//! the eight MPR bytes in register order, and sparse RAM pairs
//! [physical address, byte]. Each recorded cycle is [physical address,
//! byte, pin string], with separate r, w and d (dummy) indicators.
//! An internal cycle has neither read nor write and decodes as
//! [0,0,"---"]. Binary files start with a 32-bit case count. Each
//! case has a 32-bit record size, a 50-byte name, a 32-bit opcode,
//! two states, a 32-bit total cycle count and a 32-bit stored
//! cycle count followed by the recorded cycle words. Each state
//! starts with its 32-bit size, followed by five one-byte registers
//! in A/X/Y/S/P order, a 16-bit PC, eight one-byte MPRs, a 32-bit RAM
//! pair count, then packed 32-bit addresses with one-byte values.
//! Multibyte fields in the sampled records are little-endian. A
//! cycle word packs read, write and dummy into bits 0, 1 and 2,
//! the address into 23:3 and data into 31:24.
//! Use the committed transcoder and data as the format authority. The
//! README shows a dummy-read sentinel for some idle slots, whereas
//! the inspected binary samples use no pins for those slots. Compare
//! the data in the pinned files.
//!
//! The generator is Mesen-derived and its revision is not specified
//! in the corpus README. The harness is flat physical RAM plus MPR
//! translation. It has no PC Engine I/O effects, master-clock speeds,
//! video waits or external interrupt inputs. The corpus stores at
//! most 500 RAM pairs and 500 cycle records per test, but also gives
//! the full nominal `num_cycles`. Compare truncated block traces as
//! prefixes and supplement long transfers and register-side effects
//! with focused cases. The inspected ST0 and ST2 records have F,O,I,I
//! and no video strobe, so those records cannot assert the direct
//! write or its wait. The format does not expose the persistent MPR
//! latch. Include board-facing cases for the ST family, sequential
//! TAM/TMA with a zero mask, IRQ acceptance and timer races, and
//! block-source I/O. \[7] (primary evidence for the corpus and
//! inspected traces, Mesen-derived rather than independent silicon
//! verification).
//!
//! # Known unknowns
//!
//! - U-1600 — Power/reset pin bus sequence and undefined startup values.
//! - U-1601 — Multi-bit TMA combination on silicon.
//! - U-1602 — Per-cycle internal versus dummy bus order across reference divergences.
//! - U-1603 — TSB/TRB N/V source on silicon.
//! - U-1604 — Decimal arithmetic for invalid digits and T+D SBC timing.
//! - U-1605 — Scope of on-chip block-read suppression versus the Mesen2 baseline.
//! - U-1606 — Exact interrupt qualification at late acknowledgements and waits.
//! - U-1607 — Timer stop readback and transient $7F read window.
//! - U-1608 — Cold I/O buffer value and unused IRQ register writes on hardware.
//! - U-1609 — VDC/VCE WAIT duration and bus phase at both speeds.
//! - U-1610 — Bare-chip NMI edge qualification during waits and entry.
//!
//! # References
//!
//! - \[1] Hudson Soft, [`HuC6280` CMOS 8-bit Microprocessor Hardware Manual](https://github.com/MiSTer-devel/TurboGrafx16_MiSTer/blob/e3578f036b377e987c28302de1b5ec9881b088ad/docs/HuC6280%20-%20CMOS%208-bit%20Microprocessor%20Hardware%20Manual.pdf),
//!   HB-1–11 (CPU, mapper and transfer), HB-12–19 (interrupt/reset/ports),
//!   HB-20–22 (timer), HB-24–26 onward (registers, opcode map and instructions).
//! - \[2] [Mesen2 at 20ba206cef5ba207c21203176d02cb9f43dda9fb](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/PCE),
//!   primary reference at stock speed. `Core/PCE/PceCpu.h:19-26,242-253`
//!   (vectors and register images), `PceCpu.cpp:12-51,55-113,116-282,314-491`
//!   (decode, init, CPU and interrupt cycles),
//!   `PceCpu.Instructions.cpp:5-161,178-394,397-613,615-809,811-1014`
//!   (ALU, bus sequences, block and bit operations),
//!   `PceTypes.h:5-35,182-203` (register/flag definitions),
//!   `PceConstants.h:7` (nominal oscillator),
//!   `PceMemoryManager.h:37,94-143` and
//!   `PceMemoryManager.cpp:64-79,113-117,161-316,352-384`
//!   (translation, pads, peripheral wait, divider and latches),
//!   `PceTimer.cpp:6-57`, `PceConsole.cpp:34-38,91-101,127-135`,
//!   `PceControlManager.cpp:43-70` and `Input/PceController.h:90-116`
//!   (timer, initialization and controller).
//! - \[3] Charles `MacDonald`, [PC Engine / TurboGrafx-16 technical notes](https://github.com/asterick/TurboSharp/blob/c726a2dafe8316ad249ffd3503016569a844a89a/Text/pcetech.txt),
//!   TurboGrafx-16 observations, `Text/pcetech.txt:117-306,308-396,399-449,470-567`.
//! - \[4] [ares at 99a40a48677075c4b6b120ef69c656fe48fbed98](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares),
//!   `ares/component/processor/huc6280/huc6280.cpp:36-64`,
//!   `instruction.cpp:4-65,68-338`, `instructions.cpp:1-160,162-412`
//!   and `algorithms.cpp:1-160` under that processor directory,
//!   `ares/pce/cpu/cpu.cpp:26-82`, `cpu.hpp:48-79`, `io.cpp:17-173`
//!   under the PCE CPU directory (init, CPU sequences and integration).
//! - \[5] [Mednafen pce at 974fe085a9842be2069afc95beaf469a90e9ae44](https://github.com/libretro/beetle-pce-libretro/tree/974fe085a9842be2069afc95beaf469a90e9ae44/mednafen/pce),
//!   `mednafen/pce/huc6280.cpp:167-255,467-482,642-708`,
//!   `mednafen/pce/huc6280_ops.inc:501-531`, `mednafen/pce/pce.cpp:90-145,159-201`
//!   (arithmetic, mapper, clock switching, timer and I/O).
//! - \[6] [Geargrafx at 9e871983493275a77c56829a33d432d940e18f39](https://github.com/drhelius/Geargrafx/tree/9e871983493275a77c56829a33d432d940e18f39/src),
//!   `src/memory.cpp:101-119,318-343,371-398`,
//!   `src/memory_inline.h:42-142,304-365`, `src/huc6280_inline.h:249-318`,
//!   `src/input_inline.h:73-110` (I/O, TMA selection, video waits and timer).
//! - \[7] [SingleStepTests/huc6280 at 4ce378e04e243437e6f74dfe76c3cb7c70e45bf1](https://github.com/SingleStepTests/huc6280/tree/4ce378e04e243437e6f74dfe76c3cb7c70e45bf1),
//!   MIT (`LICENSE:1-21`), `README.md:1-10,64-103`,
//!   `transcode_json.py:9-34,37-74,77-133` and sampled `v1/*.json.bin`
//!   records (instruction vectors and format).
//! - \[8] [WDC W65C02S data sheet](https://www.westerndesigncenter.com/wdc/documentation/w65c02s.pdf),
//!   §§4, 5 and 7 (addressing modes, opcode matrix and CMOS caveats). Local comparison
//!   in top-6502's 65SC02 header and the 65C816 address/stack recipes.
//! - \[9] [pce-devel `HuC6280` Instruction Set](https://github.com/pce-devel/huc/wiki/HuC6280-Instruction-Set),
//!   BSR, ST0/ST1/ST2, block move, and opcode timing tables (community reference).
//! - \[10] Mesen2 as in \[2], `Core/PCE/PceVdc.cpp:1093-1153,1170-1204`,
//!   `PceVpc.cpp:51-99,113-166,349-378` (VDC stalls, VDC selection and IRQ). Charles
//!   `MacDonald`, [WAIT observation](https://forums.magicengine.com/en/viewtopic.php?p=10397#10397).
//! - \[11] `TopEmu` ADR-0003 and ADR-0004 §§3–5, and `tools/tablegen`
//!   (m68000/Z80 microprogram validation, output and identity locks).
//! - \[12] [MAME at 83e7f7b5b91124bb5ce351468b944e8415277726](https://github.com/mamedev/mame/blob/83e7f7b5b91124bb5ce351468b944e8415277726/src/devices/cpu/h6280/h6280.cpp),
//!   `src/devices/cpu/h6280/h6280.cpp:1477-1518,1809-1847` (SBC in T
//!   mode divergence, TMA priority and TRB/TSB flags).
//!
//! Provenance: Stage 1 inspected the vendor manual, public hardware notes,
//! the pinned Mesen2, Mednafen pce, Geargrafx, ares and MAME passages, and
//! the public `SingleStepTests` metadata and sampled records. This author
//! has reference-source exposure. Stage 2 implements from this header,
//! the extract and project fixtures without consulting emulator source.
//! No external source code or fixture data is included in this extract.

#![no_std]
#![forbid(unsafe_code)]

/// Nominal NTSC-family master clock, in hertz. \[2]\[3]
pub const MASTER_CLOCK_HZ: u32 = 21_477_270;

/// Master clocks per high-speed CPU cycle. \[1]\[2]\[3]
pub const FAST_CYCLE_TICKS: u8 = 3;

/// Master clocks per low-speed CPU cycle. \[1]\[2]\[3]
pub const SLOW_CYCLE_TICKS: u8 = 12;

/// Master clocks per timer decrement or reload tick. \[1]\[2]\[3]
pub const TIMER_PERIOD_TICKS: u16 = 3_072;

/// Logical page size and physical bank size, in bytes. \[1]
pub const PAGE_BYTES: u16 = 0x2000;

/// Logical base of the 8-bit zero-page offset. \[1]\[2]
pub const ZERO_PAGE: u16 = 0x2000;

/// Logical base of the 8-bit stack offset. \[1]\[2]
pub const STACK_PAGE: u16 = 0x2100;

/// Reset vector low-byte address in logical space. \[1]\[2]
pub const RESET_VECTOR: u16 = 0xFFFE;

/// NMI vector low-byte address in logical space. \[1]\[2]
pub const NMI_VECTOR: u16 = 0xFFFC;

/// Timer IRQ vector low-byte address in logical space. \[1]\[2]
pub const TIMER_VECTOR: u16 = 0xFFFA;

/// IRQ1 vector low-byte address in logical space. \[1]\[2]
pub const IRQ1_VECTOR: u16 = 0xFFF8;

/// IRQ2 and BRK vector low-byte address in logical space. \[1]\[2]
pub const IRQ2_VECTOR: u16 = 0xFFF6;

mod alu;
mod bus;
mod cpu;
mod io;
mod micro;
#[rustfmt::skip]
mod tables;

pub use bus::{
    Access, AccessKind, Bus, Direction, Event, Lines, Memory, MemoryRun, Phase, Progress, Read,
    Retirement, Target, Transfer,
};
pub use cpu::{Cpu, Registers, Snapshot, Speed, translate};
pub use io::Io;
pub use micro::{Mode, Opcode, opcode};
