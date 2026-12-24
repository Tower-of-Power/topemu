// SPDX-License-Identifier: MPL-2.0
//! Toshiba TLCS-900/H CPU — TMP95C061 (TMP95C061F reference device).
//!
//! # Used in
//!
//! SNK Neo Geo Pocket and Neo Geo Pocket Color, main processor. SNK specifies
//! the core and on-chip memory \[7]. The standalone 061F has **no** internal
//! ROM/RAM \[6] p.1. Use its CPU and interrupt interface here. Identification
//! with that exact packaged MCU is a modelling convention \[9]\[10].
//!
//! # Overview
//!
//! System mode, maximum register mode only. A 32-bit ALU and four-byte
//! instruction queue share a little-endian 16-bit bus interface. Programs,
//! data and I/O share 16 MiB. Keep 32-bit addresses for arithmetic and stack
//! frames, present only A23..0 on each beat. The core issues reads/writes,
//! accepts a resolved interrupt or DMA offer and signals standby. Issue #320
//! owns arbitration, pin timing, peripherals and the clock gear. SNK specifies
//! 6.144 MHz through 384 kHz, halving at each gear (0..4). See §7 for states
//! versus input clocks. \[1] pp.1–5,9,16 \[2] pp.28–31 \[6] §§3.1–3.4 \[7]
//!
//! Unless qualified, hardware statements below are `official` (Toshiba or
//! SNK). Timing decomposition and sample placement identified as conventions
//! are proposed test contracts. The companion `docs/specs/ngp/tlcs900h.extract.json`
//! is the per-form encoding and timing table. The engine uses those local states.
//!
//! # Register / port map
//!
//! Hex throughout for codes and addresses. B/W/L mean 8/16/32 bits.
//! Narrow writes replace just the selected lanes. \[1] pp.4–13 \[3] pp.42–46
//!
//! ```text
//! R code (3 bits)   0    1    2    3    4    5    6    7       R/W
//! B                 W    A    B    C    D    E    H    L
//! W                WA   BC   DE   HL   IX   IY   IZ   SP
//! L               XWA  XBC  XDE  XHL  XIX  XIY  XIZ  XSP
//!
//! r code (8 bits)    +0..3     +4..7     +8..B     +C..F       R/W
//! 00,10,20,30        XWA       XBC       XDE       XHL         banks 0..3
//! D0                 XWA'      XBC'      XDE'      XHL'        previous
//! E0                 XWA       XBC       XDE       XHL         current
//! F0                 XIX       XIY       XIZ       XSP         shared
//!
//! SR bits            15 14:12 11 10 9:8  7 6 5 4 3 2 1 0
//!                    1   IFF   1  0 RFP  S Z 0 H 0 V N C
//!                    SYS       MAX       <------ F ----->      F' same layout
//! PC                 next code byte, changed by control flow
//! cr (LDC only)      00+4j DMASj.L   10+4j DMADj.L            j=0..3
//!                    20+4j DMACj.W   22+4j DMAMj.B           DMA state
//!                    3C INTNEST.W                             nesting depth
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Register selection and reset
//!
//! - In each group of four bytes, offsets 0,1 are the low and high byte
//!   of the low word (A,W for XWA), 2,3 the corresponding Q bytes of the
//!   upper word (QA,QW). Thus E0 addresses A, WA or XWA by width, E2
//!   addresses QA or QWA. W codes are even, L multiples of four. Resolve
//!   aliases at operand selection. Previous means `(RFP−1) mod 4`, even
//!   after a nonsequential bank change. LDF loads bits 1:0, INCF and DECF
//!   rotate modulo four without affecting F. EX F,F' swaps only the flags.
//!   PUSH/POP SR and RETI expose/restore F, bank and mask. Bits marked 0/1
//!   are fixed (mask writes, \[1] pp.6–10 and \[8]). Toshiba
//!   advises executing POP SR with interrupts disabled \[5] p.121.
//! - Hold RESET low for at least ten states with stable clock. On release
//!   load PC low, middle, high bytes from FFFF00..02, XSP=00000100,
//!   IFF=7, RFP=0, SYS=MAX=1. Use the explicit vector diagram over the
//!   stray 8000H text in §3.1.1. Other CPU registers retain their values
//!   on reset per \[6] pp.7,13. On cold start clear otherwise unspecified
//!   storage including INTNEST and F/F', giving SR=F800, PC top byte zero,
//!   empty queue and no HALT (`single-source (ares)` \[8]\[9], compare
//!   \[10] which also clears F and INTNEST on reset). BIOS program entry
//!   and ares' persisted-RAM shutdown detour are outside hardware reset.
//!
//! ## 2. Addressing and decoding
//!
//! \[1] pp.14–22 \[3] pp.40–46 \[5] pp.156–171. Consume low byte first,
//! including literals. The low varying bits of each opcode range select R,
//! condition cc, small literal or bit number as named. `#` uses operand width,
//! except the W modulus field (§4). `#3` is embedded except for EI/LDF
//! (one following byte), `#4` uses a following byte's low nibble. A bare
//! address a8/a16/a24 is zero extended. d8/d16 and register indexes are
//! signed. Add offsets modulo 2³². A parenthesised address denotes memory.
//!
//! ```text
//! First byte / following fields       meaning                  extra states
//! C8..CF / D8..DF / E8..EF            reg B/W/L, r via R              0
//! C7 / D7 / E7 + r                    reg B/W/L, explicit code       1
//! 8x / 9x / Ax / Bx                   src B/W/L or dst, x=0..7 (R)   0
//! same, x=8..F + d8                   (R+d8)                         1
//! Cx / Dx / Ex / Fx                   src B/W/L or dst, as below
//!  x=0,1,2 + a8,a16,a24               (absolute)                     1,2,3
//!  x=3 + b ending in bits 00          (r32 at b)                     1
//!  x=3 + b ending in bits 01 + d16    (r32 at b−1 + d16)             3
//!  x=3 + 03,07 + base + index         (r32 + r8,r16 respectively)    3
//!  x=4,5 + b                          (−r32),(r32+)                  1
//! F3 13 d16 + 20..27 / 30..37         LDAR.W/L, start+4+d16          0
//! ```
//!
//! For prefixed forms read the operation byte **after** the address
//! fields (the LDAR row already includes this final byte). R as a base
//! always means the L view. For auto-update, b bits 7:2 name the aligned
//! base, 1:0 encode step 1,2,4 for 0,1,2 (normally operand size). Subtract
//! before selecting the address or select the old address and add once.
//! Latch one address for read-modify-write. On aliasing use the updated
//! base for subsequent register accesses (`single-source (ares)` \[8],
//! U-1305). Add each extra cost just once, even on a false condition.
//! LDAR has its own five-byte form. Other relative targets use PC after
//! all bytes, including DJNZ's optional register extension. \[3] pp.43,77
//! \[4] pp.85–90 \[8]
//!
//! ## 3. Data movement and control flow
//!
//! \[3] pp.57–59,77–81 \[4] pp.82–100,107 \[5] pp.118–130,138,151,158,164,166.
//!
//! - LD copies between registers, immediate and register, or register and
//!   memory (BWL). The short literal 0..7 is unsigned. BW also supports
//!   immediate to memory and memory to memory with one fixed a16 operand.
//!   LDX writes B to a8 from six bytes `F7 pad a8 pad value pad`, ignoring
//!   all three pad values. LDA.W/L copies the effective address, LDAR.W/L
//!   the relative address, with no operand read. LDC moves BWL between r
//!   and control space in either direction. EX swaps BW register pairs or
//!   memory and register. MIRR reverses all 16 bits. EXTZ/EXTS fill the
//!   upper half of W/L with zero/sign from the low half. PAA increments
//!   an odd W/L to the next even value. NOP only advances the stream.
//! - PUSH captures the source (including XSP itself), reserves the operand
//!   size downward from XSP then writes there.
//!   POP reads there, loads the destination and advances XSP by that size.
//!   BWL registers, BW memory, A, F, SR and push-only BW literals are
//!   available. LINK saves an L register, copies the resulting XSP into it
//!   then adds signed d16 to XSP. UNLK restores XSP from that register and
//!   pops it. No implicit alignment. For XSP itself use the ordering above
//!   (\[8] `single-source (ares)`, U-1305).
//! - For cc=0..7 test false, S xor V, Z or (S xor V), C or Z, V, S, Z,
//!   C respectively. Codes 8..F negate these, so 8 is unconditional.
//!   SCC writes 1/0 to BW. JR/JRL add d8/d16 if true. DJNZ decrements
//!   B or W (default register B) and takes d8 if nonzero. JP and CALL
//!   use a16/a24 or a conditional effective address **without** reading
//!   through it. CALR uses d16. A taken call pushes the next PC.L.
//!   RET (including conditional B0 F0..FF) pops PC.L only if taken.
//!   RETD pops then adds signed d16 to XSP. No flags change except
//!   explicit flag/status transfers. Interrupt flow is in §6.
//!
//! ## 4. ALU and flags
//!
//! \[1] pp.7–8 \[3] pp.47–56,59–76 \[4] pp.83,92,101–113
//! \[5] pp.115–117,125–126,130–137,139–147,150,152–155,160–165.
//! Unmentioned flags survive. S is the result MSB, Z tests the entire
//! width for zero. N records subtraction for BCD.
//! H is carry or borrow across bit 3→4 even on W. V means signed overflow
//! for arithmetic, even population parity for logic/rotates. Arithmetic H
//! and parity V are undefined on L (signed overflow V is still defined).
//! Use zero for undefined flag outputs below (`single-source (ares)` \[8]).
//!
//! 1. ADD/ADC, SUB/SBC, AND/XOR/OR and CP support BWL `R,r`, `r,#`,
//!    `R,(M)`, `(M),R` and BW `(M),#`. CP also accepts BW `r,#3`. First
//!    operand is destination or minuend. ADD/SUB use no carry input,
//!    ADC adds old C, SBC subtracts old C. Reduce modulo operand width.
//!    Set S,Z,H,V and C (unsigned carry or borrow), clear N for addition,
//!    set N for subtraction. CP subtracts without storing. NEG.B/W subtracts
//!    from zero. INC/DEC use 1..8 (field 0 means 8), preserve C, update
//!    remaining arithmetic flags on B register or BW memory, preserve
//!    **all** flags on W/L register. Logic sets S,Z,parity, clears N,C
//!    and sets H only for AND. CPL.B/W complements all bits, sets H,N.
//! 2. DAA.B after packed decimal arithmetic retains N. For valid inputs,
//!    after addition add 06 if H or low digit >9 and 60 if C or original
//!    byte >99 hex. After subtraction subtract 06 if H and 60 if C.
//!    Keep incoming C or set it on correction carry, set H from bit 4
//!    changing and S,Z,parity from the corrected byte. Thus 59+13 gives
//!    6C then 72. INC/DEC lack decimal carry. Outside the table on p.68,
//!    use both digit tests also for N=1 and retain C or correction borrow
//!    (\[8] `single-source (ares)`, U-1304).
//! 3. MUL/MULS and DIV/DIVS use unsigned/signed B or W sources (r, memory
//!    or literal). RR is twice that width. B selects WA,BC,DE,HL via odd
//!    short codes 1,3,5,7 (\[3] p.74). W selects any short L. For
//!    immediate forms r encodes the widened destination. B with C7 uses
//!    aligned word codes F0,F4,F8,FC for IX,IY,IZ,SP (official \[3] p.74).
//!    Multiply the pair's low half by the source and replace the whole
//!    pair, flags intact.
//!    Divide the whole pair, quotient low and remainder high, truncating
//!    toward zero (remainder has dividend sign). Set only V on zero divisor
//!    or quotient outside the destination half's signed/unsigned range,
//!    clear it otherwise. No trap. In DIV.B, `0100h ÷ 01h` must set V
//!    because the quotient `0100h` exceeds `FFh` (\[3] p.73). ares tests the
//!    high bits of the remainder, so this exact division leaves V clear
//!    \[8]. Mednafen and MAME use unsigned maxima even for signed quotients.
//!    MAME changes the B result for dividends at least 512 times the
//!    unsigned divisor. Retain truncated halves on
//!    overflow (`single-source (ares)` \[8] vs \[10]). For zero,
//!    old low becomes remainder, complemented old high becomes quotient
//!    (\[8]\[10]\[11] consensus on zero, U-1304).
//! 4. MULA uses a W prefix but selects an L accumulator. Add the signed
//!    product of words at XDE and XHL to it, then subtract two from XHL.
//!    Set S,Z,V on the sum (MAME clears V, \[10]). MINC1/2/4 and MDEC1/2/4
//!    operate on W without flags. For step s, encode modulus m as W literal
//!    m−s, m a power of two from 2s through 32768. MINC adds s except
//!    at residue m−s where it subtracts m−s. MDEC subtracts s except at
//!    residue zero where it adds m−s. Thus MDEC1 with literal 7 at 1230
//!    yields 1237. Follow \[4] pp.101–106 and \[11]. ares, RACE and MAME
//!    test the upper boundary for decrement too \[8]\[10]\[12].
//! 5. BIT and TSET set Z to the **inverse** of the old bit, H=1,N=0,
//!    S,V undefined, preserve C. TSET then sets the bit. Follow the TSET
//!    example in \[5] p.150 and MAME \[10]. ares copies the old bit directly
//!    to Z for TSET but inverts it for BIT \[8]. RES, SET, CHG
//!    clear, set or toggle without flags. All use immediate bit numbers,
//!    encoded in four bits for BW registers, three for B memory. For B
//!    registers only the low three immediate bits select the bit (§6.4).
//!    BS1F/BS1B scan W from bit 0/15 respectively and write the first set
//!    bit's LSB-based index to A, V=0. No hit gives V=1 and undefined A
//!    (retain A \[8]).
//! 6. ANDCF/ORCF/XORCF combine C with the addressed bit into C. LDCF
//!    copies bit to C, STCF copies C to bit. Same widths as BIT, also
//!    accepting A bits 3:0 as index. For B with A index 8..15 STCF leaves
//!    data intact, the other four have undefined C. Preserve C and omit
//!    operand traffic for this case (\[8] `single-source (ares)`, U-1305).
//!    RCF/SCF clear/set C and clear H,N. CCF complements C, ZCF writes
//!    inverse Z to C, both clear N and leave H undefined.
//! 7. RLC/RRC circulate the outgoing bit, RL/RR shift in old C. SLA/SLL
//!    shift left with zero fill, SRA preserves sign, SRL zero fills.
//!    Use the low four bits of A or immediate on BWL registers (0 means
//!    16), exactly one step on BW memory. C gets the last bit out. Set
//!    S,Z,parity and clear H,N. RLD rotates the three nibbles (A low,
//!    memory high, memory low) left one place, RRD right. A high and C
//!    survive, S,Z,parity reflect A, H=N=0. Source map p.170 duplicates
//!    RLD at 07, use RRD there per pp.135,165.
//!
//! ## 5. Block operations
//!
//! \[3] pp.63–66 \[4] pp.93–94,96–97 \[5] p.159. Always do one element.
//! I/D mean post-increment/decrement by 1 (B) or 2 (W). LDI/LDD read XHL
//! memory then write XDE memory, or XIY to XIX, advancing both pointers.
//! Clear H,N and preserve S,Z,C. CPI/CPD compare A/WA against memory at
//! any short L base (default XHL), advance that pointer, set S,Z,H as for
//! subtraction and N=1, preserve C. In both families decrement BC.W after
//! pointer updates and set V iff the new BC is nonzero. Thus starting at
//! zero permits 65536 elements for independent counters and pointers.
//!
//! LDIR/LDDR continue while V. CPIR/CPDR continue while V and not Z.
//! Sample after each transfer (explicit on pp.94,97). For compares use
//! the same boundary and for interrupted repeats stack the instruction
//! start, keeping completed updates (\[10]\[12] vs whole loops in \[8]\[11],
//! U-1302). An interrupt after the final element saves the next PC.
//! For the XBC compare base
//! the pointer aliases BC, so e.g. CPI.B's increment cancels the decrement
//! (\[8] ordering). Bound *one iteration* in the table. The usual finite
//! n formula does not bound an aliased or externally restarted run.
//! Do not add a dummy read solely on the strength of the comment in \[8].
//!
//! ## 6. Exceptions, interrupts and HALT
//!
//! \[1] p.6 \[3] pp.72,78 \[4] p.82 \[5] pp.129,148–149,164,167–171
//! \[6] pp.9–13,17–18,22–27. No user/supervisor transition or automatic
//! bank rotation.
//!
//! 1. EI replaces IFF immediately (omitted operand 0), DI is EI 7.
//!    For an enabled controller offer of priority 1..6 accept iff level
//!    **≥ IFF**, per the CPU mask table and EI 3 example despite “higher”
//!    wording in \[6]. Level 7 NMI/watchdog always qualifies. A DMA grant
//!    consumes the offer without a CPU frame or HALT release. The MCU
//!    determines priority, tie, request clear and DMA routing. Obtain the
//!    vector offset once on acceptance. The controller may supply default
//!    28 if the request disappears during acknowledge (\[6] p.22).
//! 2. Push return PC.L then old SR.W. Thus new XSP points to SR, PC starts
//!    two bytes higher. Set IFF=min(level+1,7), increment INTNEST.W, read
//!    the pointer at FFFF00+vector, redirect and flush. Entries are four
//!    bytes with 24 significant bits, byte 3 irrelevant to addressing.
//!    New requests during entry wait through the first handler instruction.
//!    RETI pops SR then PC, advances XSP by six in total, decrements
//!    INTNEST and polls against restored IFF. MAME inhibits one instruction
//!    after EI and RETI, ares allows immediate polling \[8]–\[10]. EI is
//!    documented, RETI and the exact edge remain U-1301.
//! 3. SWI 0..7 (default 7) uses offset 4×number and saves the next PC.
//!    SWI 0 shares the reset vector but stacks normally. Retain IFF,
//!    increment INTNEST and defer the next poll through the first handler
//!    instruction (counter per ares, MAME omits it and clamps RETI at zero,
//!    U-1303). INTUNDEF shares SWI 2 at FFFF08, independent of masking.
//!    Blank codes (including 1F, 50..57, C6/D6/E6/F6, invalid selectors,
//!    missing suboperations and prohibited sizes) take that exit. Consume
//!    through the rejected byte and use the same frame and cost as SWI 2
//!    (\[8] `single-source (ares)`, U-1303). MAME logs and continues \[10].
//!    Dummy slots 01,04 and register suffixes 1A,1B,3B,3F are explicitly
//!    discouraged, distinct from blanks. Route them there too per \[8].
//! 4. Undocumented operand aliases (`single-source (ares)` \[8], U-1305)
//!    keep the normal operation. Ignore unimplemented immediate high bits,
//!    align misaligned r codes down to access width, read unmapped registers
//!    as zero and drop writes. Step code 3 does no update. Outside the
//!    extract's canonical block prefixes retain prefix effects, choose
//!    XIY→XIX for lead low bits 5, XHL→XDE otherwise, or compare via
//!    lead low three bits. A non-B0 destination prefix before RET cc still
//!    evaluates the prefix. For noncanonical even B multiply/divide codes
//!    use the addressed byte and enclosing pair. These aliases carry no official
//!    timing guarantee.
//! 5. HALT retains the next PC. The MCU selects RUN (dummy cycles, sample
//!    on rising CLK), IDLE (clock stopped, asynchronous NMI/INT0 wake,
//!    synchronous restart) or STOP (oscillator warm-up before restart).
//!    Wait for MCU release or reset. Do not fetch instructions while halted.
//!    ares checks in 16-clock chunks, MAME charges eight units per idle
//!    pass \[9]\[10]. Neither loop establishes the silicon sampling edge.
//!
//! ## 7. States, queue, bus and gear
//!
//! One state is two oscillator periods (80 ns at 25 MHz). T1 and T2
//! together make one zero-wait **external** transaction. A dummy cycle
//! lasts one state. \[2] pp.30–39 \[6] pp.52,191. Use local states through
//! decode. As in `top-core::ngp::mcu` item 16, one CPU state costs
//! `2^(gear+1)` master ticks (6.144 MHz). Latch gear per beat and apply
//! a change to subsequent work. \[7] gives speeds, \[9] scales by
//! the low three bits at 80 and starts at gear 4. Reset gear, codes 5..7,
//! change phase and whether SNK MHz counts states or input clocks are
//! `single-source (ares)` choices pending U-1306. Avoid applying gear twice.
//!
//! ADR-0019 uses a 12.288 MHz grid, twice the master rate above.
//! Request starts, completions, bounds and samples use grid ticks. One
//! state takes `4 << gear` ticks. The phase origin is zero until a rate
//! change, then the end of the last charged span. HALT RUN polls on
//! positive even state edges from that origin (provisional U-1306).
//!
//! Nominal execution starts with four queued bytes, even PC and data
//! addresses, 16-bit memory and no waits. Longer forms use §8.1 to pay
//! for demand reads from internal states. Add §2 extras once. Slashes separate
//! B/W/L where used. Full width and operand matrix in the extract, from
//! \[5] pp.156–167. Each count includes its operand cycles.
//!
//! ```text
//! NOP, bank, flag operations      2       EI / DI / HALT          3 / 4 / 6
//! LD R,#                         2/3/5    LD r,#                  3/4/6
//! ALU R,r                        2/2/2    ALU r,#                 3/4/6
//! LD either way, ALU R,(M)       4/4/6    modifying ALU (M),R     6/6/10
//! MUL / MULS reg B,W             11,14 / 9,12     MULA            19
//! DIV / DIVS reg or imm B,W      15,23 / 18,26    memory source   +1
//! MINC / MDEC                    5 / 4    DAA                     4
//! LDI,LDD / CPI,CPD              8 / 6    repeats over n items    7n+1 / 6n+1
//! register shifts or rotates     3+floor(count/4)    BW memory     6
//! JR,JRL / DJNZ taken:miss       5:2 / 6:4
//! JP / CALL / RET cc taken:miss  7:4 / 12:4 / 12:4
//! SWI / hardware IRQ / RETI     19 / 18 / 12
//! ```
//!
//! - Split by width and alignment in ascending address order. On 8-bit
//!   memory every byte uses the low lane. On 16-bit memory an even byte uses
//!   low, odd high, aligned pair both. Odd W is B+B, even L W+W, odd L
//!   B+W+B. Mask each address to 24 bits. Use the §8.2 descriptor at each
//!   beat address (board decode and boundary uncertainty in U-1324/U-1326).
//!   Internal ROM/RAM use 16 bits without waits. Internal I/O uses 8 bits
//!   with an extra synchronization state if CLK high at ALE rise. \[2] pp.29–31.
//! - For external memory insert TW between T1 and T2 on **each** beat.
//!   TMP95C061 codes 00/01/10/11 add 2/1/1+external/0 states. In 10,
//!   extend while WAIT low, holding address and strobes. ares' bus timing
//!   indices 0 and 1 charge the opposite extras, and index 2 omits external
//!   stretching. Use the device book for the controller interface, not ares
//!   indices as raw register bits. \[2] figs.7.1–7.5 \[6] p.52 \[9].
//! - IRQ entry has its own printed MAX totals. For stack/vector widths
//!   16/16, 16/8, 8/16, 8/8 use 18,22,24,23 states respectively \[6] p.11.
//!   The last disagrees with simple splitting (28). Keep that discrepancy
//!   visible, U-1307. For the 8/8 case use the shorter internal
//!   budget in the extract, pending a trace.
//! - Timing disagreements (\[8]–\[12]). ares allows refill in a clock
//!   budget and charges accesses separately. MAME fills four bytes on
//!   redirect/demand then reads one per consumed byte, charging table
//!   cycles. For example NOP offers four ares clocks vs MAME's two units.
//!   DI offers eight clocks vs MAME's common EI cost 3. JP a24 offers
//!   ten clocks vs MAME 6 states and Toshiba 6. MULA budgets 38 clocks
//!   **before** two reads vs 19 inclusive. IRQ and SWI share 34 clocks
//!   before frame traffic vs MAME 18 and 19 respectively. MAME subtracts
//!   one from 8/7 on each continuing transfer/compare, matching Toshiba.
//!   ares budgets 14 clocks per element for both before data traffic, plus
//!   two setup clocks (four on CPDR). Mednafen uses 10+14n for LDIR
//!   and CPIR, RACE returns 14 continuing and 10 terminal. These raw
//!   emulator counts are not interchangeable. Integer shift rounding is
//!   `consensus` \[8]\[10].
//!
//! ## 8. Proposed micro-op alphabet (ADR-0004 §§0,2,5)
//!
//! The manual fixes totals and transfer semantics, not a trace for each
//! opcode. This ordered decomposition is a **convention** (U-1300).
//! It uses Toshiba's external-beat cost as the nominal unit even for
//! internal memory. Keep the table independent of any implementation.
//! Expand in program order as defined in EXTRACT-FORMAT v2.
//!
//! In `docs/specs/CPU-VECTOR-FORMAT.md`, `xssp` is XSP, `bank` is RFP
//! and `f_alt` is F′. Mask `xnsp` through the disagreement ledger. Compare
//! raw `sr` with bits 15 and 11 fixed at 1 and bit 10 at 0. With `entry: "cold"`
//! the queue is empty, so the first fetch always adds time to §7 totals.
//! MAME's byte-wide test RAM requires 8-bit beats even for aligned words.
//!
//! ```text
//! symbol                 states     operation
//! f, dN                  demand     consume opcode or N inline bytes at PC
//! pB,pW                  2+wait     physical program refill, one beat
//! iN,ik                  N,k        internal states available for refill
//! idle                   1          no request, no refill
//! rB,rW,rL / wB,wW,wL    2/2/4      operand read / write, nominal
//! rDE,rHL                2 each     MULA word reads via XDE then XHL
//! pushB/W/L, popB/W/L    2/2/4      stack write/read, separate from data
//! pushSR, popSR          2          status stack slot
//! pushPC, popPC          4          return address stack slot
//! v, vReset              4, demand  interrupt pointer, reset low 3 bytes
//! x, halt                0          commit redirect/flush, enter standby
//! ```
//!
//! 1. `f,dN,x,halt` are actions, never zero-time bus micro-ops. For each
//!    byte consume the queue head and advance PC once. If empty, demand
//!    a beat first. Fill at PC+occupancy, W on even wide memory, B otherwise,
//!    low address first. Each demand is a separate one-beat transfer.
//!    A miss on the leading `f` costs the full beat.
//!    For any later miss (`dN` or suffix `f`), issue the beat immediately
//!    and accumulate its quoted states against this instruction's next
//!    internal window. Reduce that window by the accumulated cost down
//!    to zero, then clear the cost. Only excess time delays later events.
//!    Never carry a charge into another window or instruction.
//!    In the remaining states refill speculatively at the earliest opportunity
//!    only if the entire quote fits and at least two of four slots are free,
//!    even for a byte at an odd refill address. Idle away the residue.
//!    The quote is two states plus programmed waits. Any extra hold extends
//!    elapsed time without consuming more window states. Writes do not snoop
//!    queued code. Flush on `x` including taken branches to fallthrough.
//!    The final `i2` after `x` offers the target read, never charge it twice.
//!    Queue capacity and taken-only target fetch \[1] pp.1–2, policy based
//!    on \[8] with placement and residual time provisional (U-1300).
//! 2. Before issue, the composition supplies a pure, side-effect-free
//!    descriptor (bus width and programmed waits per address) from board
//!    decode and MCU chip-select state. At each window or transfer start
//!    the engine latches descriptors for the possible byte addresses
//!    (at most four) as machine state. This lets it test fit and select
//!    lanes before `Start` without a speculative bus call. Dynamic WAIT
//!    is resolved only on the issued beat. Expand transfers to §7 beats,
//!    each with a distinct byte offset and lane mask.
//!    Thus `pushPC` writes low then high word after reserving
//!    four bytes. `v` reads both words, `vReset` reads W+B on a wide bus
//!    (cold startup latency unspecified, U-1307). For two-memory LD read
//!    the source before writing the destination. No implicit data read
//!    for LDA or JP. Each extra split beat adds two states plus waits.
//! 3. Default poll is an in-cycle sample on the last physical beat or
//!    last idle of the selected path, even if a single call completes it.
//!    Use the start of the final state as provisional edge, shifted by
//!    waits. Latch pending inputs there, decide acceptance with the
//!    retiring register state. No poll between prefix and opcode, between
//!    split beats or within exception entry. §5 repeats poll on each
//!    iteration. HALT RUN polls once per rising CLK (two-state period),
//!    other wake events come from #320. Exact phase U-1301, \[2] fig.7.7
//!    explicitly warns about bus/execution overlap.
//! 4. The M-NGP ADR (#325) must amend ADR-0004 §§2 and 5 to admit the
//!    descriptor latch and a bounded loop micro-op for each window and
//!    transfer. The engine selects static beat, idle and exit edges from
//!    the latch and counters. Bound a transfer by four beats and an `iN`
//!    window by N budgeted states and at most four refill beats. Save the
//!    latch, counters and pending demand cost across stops and restores,
//!    along with queue, PC, instruction start, decoded fields, EA, partial
//!    data, condition, repeat position, gear, request ID, sample status,
//!    edge, sampled value and phase. Each expanded step has at most one
//!    bus cycle and one in-cycle sample. No pre-cycle sample is used.
//!    The action precedes `Start`, runs once and returns a condition
//!    without reading inputs or calling the bus. The engine runs `Start`
//!    with a stable request, `InCycle` once if due, then `Finish` and a
//!    single commit. Respect exclusive bounds before samples and requests.
//!    Pending retries cannot repeat an update. Use explicit taken, miss,
//!    repeat, final, illegal and entry edges. Unroll shifts to at most
//!    16 steps. Re-enter repeat at an element boundary, never spin inside
//!    an action. Compare ordered expanded events and sample indices.
//! 5. With §7 entry conditions, `LD XWA,#32` (`f d4 i5`) demands one
//!    word at byte five, leaving three internal states (2+3 = 5). LDX
//!    (`f d5 i6 wB`) uses both bytes of that word (2+4+2 = 8). LDAR's
//!    suffix `f` likewise uses two of its seven states. JR taken `f d1 i3 x i2`
//!    costs five states, miss `f d1 i2` two. INC.W (XIX) expands from
//!    `f f i2 rW wW` to six states aligned, ten odd. RETI is
//!    `f i4 popSR popPC x i2` (4+2+4+2 = 12 states).
//!
//! # Known unknowns
//!
//! - U-1300 — Placement of refills, internal slots and simultaneous bus work.
//! - U-1301 — Interrupt sample phase, pending requests at RETI and vector races.
//! - U-1302 — Interrupted repeats, self-aliasing counters and possible extra reads.
//! - U-1303 — Dummy encodings, INTUNDEF frame and software nesting.
//! - U-1304 — Undefined flags, invalid BCD and exceptional division results.
//! - U-1305 — Reserved operand codes, overlap and suppressed bit traffic.
//! - U-1306 — Gear phase and the relation between SNK clock and Toshiba state.
//! - U-1307 — Reset fetches and narrow-bus entry timing.
//!
//! # References
//!
//! Toshiba page numbers are printed CPU900H numbers (2001-03-16)
//! except \[6], which has its own pagination.
//!
//! - \[1] Toshiba, [TLCS-900/H CPU, architecture and addressing](https://toshiba.semicon-storage.com/info/docget.jsp?did=7755&prodName=TMP95C001FG), pp.1–22.
//! - \[2] Toshiba, [Instructions, data formats, basic timings](https://toshiba.semicon-storage.com/info/docget.jsp?did=7757&prodName=TMP95C001FG), pp.23–39.
//! - \[3] Toshiba, [Appendix A, encoding and ADC–EXTZ](https://toshiba.semicon-storage.com/info/docget.jsp?did=7759&prodName=TMP95C001FG), pp.40–81.
//! - \[4] Toshiba, [Appendix A, HALT–NOP](https://toshiba.semicon-storage.com/info/docget.jsp?did=7761&prodName=TMP95C001FG), pp.82–114.
//! - \[5] Toshiba, [Appendix A, OR–ZCF](https://toshiba.semicon-storage.com/info/docget.jsp?did=7763&prodName=TMP95C001FG), pp.115–155 and
//!   [Appendices B–C, lists and maps](https://toshiba.semicon-storage.com/info/docget.jsp?did=7765&prodName=TMP95C001FG), pp.156–171.
//! - \[6] Toshiba, [TMP95C061F](https://bitsavers.trailing-edge.com/components/toshiba/_dataSheet/TMP95c061-ds.pdf), pp.1,7–13,17–18,22–27,52,163,191.
//! - \[7] SNK, [System Programming, Main CPU](https://neogeopocket.es/articles/desarrollo-docs/system-programming/#main-cpu) and
//!   [System Calls, VECT_CLOCKGEARSET](https://neogeopocket.es/articles/desarrollo-docs/system-calls/#vector-definitions),
//!   Neo Geo Pocket España transcriptions.
//! - \[8] [ares TLCS-900/H](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/component/processor/tlcs900h),
//!   `registers.cpp:1–130`, `control-registers.cpp:1–75`, `tlcs900h.hpp:358–376`,
//!   `tlcs900h.cpp:18–45`, `memory.cpp:14–45`, `prefetch.cpp:3–65`,
//!   `algorithms.cpp:1–119`, `instruction.cpp:32–238,240–346,540–594,627–766,932–988,1105–1111,1234–1292,1599–1766`,
//!   `instructions.cpp:16–48,71–159,184–250,259–302,364–411,465–492,547–601`.
//! - \[9] [ares NGP](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ngp),
//!   `system/system.hpp:47`, `cpu/cpu.cpp:43–100,323`, `cpu/cpu.hpp:729`,
//!   `cpu/io.cpp:629–631,1457–1459`, `cpu/interrupts.cpp:29–103`, `cpu/memory.cpp:28–138`.
//! - \[10] [MAME TLCS-900](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a/src/devices/cpu/tlcs900),
//!   `tlcs900.cpp:89–104,222–236,279–326`, `tlcs900.h:661–674`,
//!   `900htbl.hxx:14–18,185–186,859,1189–1196,1265–1266`,
//!   `900tbl.hxx:669–799,1304–1369,1450–1453,1599–1604,2009–2034,2115–2123,2464–2479,3151–3160,3173–3203`,
//!   `tmp95c061.cpp:490–583` and [NGP board](https://github.com/mamedev/mame/blob/c94e98df8fa5e863db1cd7eca379200a96936d6a/src/mame/snk/ngp.cpp)
//!   `ngp.cpp:13–32,854`.
//! - \[11] [Mednafen NGP via Beetle](https://github.com/libretro/beetle-ngp-libretro/tree/a50d5ac288a81f2104ddf43195a4efdd15c72227/mednafen/ngp/TLCS-900h),
//!   `TLCS900h_interpret.c:175–241`, `TLCS900h_interpret_reg.c:758–805`,
//!   `TLCS900h_interpret_src.c:163–198,287–314`.
//! - \[12] [RACE](https://github.com/libretro/RACE/blob/c660d9ab5aafb47aefff90182ca90d319ad9b077/tlcs900h.c),
//!   `tlcs900h.c:1118–1144,1303–1325,2620–2645`.
//!
//! **Research provenance.** The spec author read ares processor and NGP
//! integration source, MAME CPU, TMP95C061 and NGP driver source, Mednafen
//! NGP interpreter source in Beetle and RACE's TLCS-900/H source (\[8]–\[12]).
//! This author may also implement this CPU. The implementation is written
//! from this spec, the extract and independent tests, with nothing copied.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod actions;
mod debug;
mod disasm;
mod engine;
mod state;
mod tables;
mod timing;
pub use debug::{DebugPokeError, DebugRegister};
pub use disasm::disassemble;
pub use engine::*;
pub use state::*;
use tables::Act;
use timing::Op;
pub use timing::beat;

const MASK: u32 = 0xff_ffff;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Base,
    Short,
    Extended,
    Ind,
    Disp8,
    Abs8,
    Abs16,
    Abs24,
    ExtInd,
    Disp16,
    Index8,
    Index16,
    Pre,
    Post,
    Ldar,
}
#[derive(Clone, Copy)]
struct Prefix {
    space: usize,
    mode: Mode,
    bytes: u8,
    window: u8,
    digest: u64,
}
impl Prefix {
    const BASE: Self = Self {
        space: 0,
        mode: Mode::Base,
        bytes: 0,
        window: 0,
        digest: tables::DECODE_DIGEST,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operand {
    None,
    Short,
    Reg,
    Pair,
    Wide,
    Control,
    A,
    Wa,
    Flags,
    Alt,
    Status,
    Mem,
    Address,
    Direct,
    Fixed,
    Pointer,
    Dest,
    Source,
    Literal,
    Small,
    Nibble,
    Condition,
    Rel8,
    Rel16,
    Abs,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Path {
    Normal,
    Branch,
    Element,
    Mask,
    Index,
}
struct Form {
    act: Act,
    mnemonic: &'static str,
    left: Operand,
    right: Operand,
    width: u8,
    inline: u8,
    path: Path,
    body: &'static [Op],
    other: &'static [Op],
}

fn lookup(prefix: Prefix, opcode: u8) -> Option<&'static (u8, Form)> {
    let id = tables::DISPATCH[prefix.space][usize::from(opcode)];
    tables::FORMS.get(usize::from(id.checked_sub(1)?))
}
fn short(n: u8, width: u8) -> u8 {
    let n = n & 7;
    if width == 1 {
        0xe0 + (n / 2) * 4 + (n ^ 1) % 2
    } else {
        0xe0 + n * 4
    }
}
fn mask(w: u8) -> u32 {
    match w {
        1 => 255,
        2 => 65535,
        _ => u32::MAX,
    }
}
fn sx(x: u32, w: u8) -> u32 {
    match w {
        1 => x as i8 as u32,
        2 => x as i16 as u32,
        _ => x,
    }
}
#[derive(Clone, Copy)]
struct Instruction<'a> {
    bytes: &'a [u8; 10],
    prefix: Prefix,
    form: &'static Form,
}
impl Instruction<'_> {
    fn opcode(self) -> u8 {
        self.bytes[usize::from(self.prefix.bytes)]
    }
    fn imm(self) -> u32 {
        let i = usize::from(self.prefix.bytes) + 1;
        let b = self.bytes;
        u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
            & match self.form.inline {
                0 => 0,
                1 => 255,
                2 => 65535,
                3 => MASK,
                _ => u32::MAX,
            }
    }
    fn reg(self, operand: Operand) -> u8 {
        let w = self.form.width;
        match operand {
            Operand::Reg | Operand::Wide => {
                if self.prefix.mode == Mode::Extended {
                    self.bytes[1]
                } else {
                    short(self.bytes[0], w)
                }
            }
            Operand::Pair | Operand::Short => short(self.opcode(), w),
            Operand::Pointer => short(self.bytes[0], 4),
            Operand::Dest | Operand::Source => {
                let src = if self.bytes[0] & 7 == 5 { 0xf4 } else { 0xec };
                if operand == Operand::Dest {
                    src - 4
                } else {
                    src
                }
            }
            _ => 0xe0,
        }
    }
    fn small(self) -> u8 {
        if matches!(self.form.act, Act::Ei | Act::Ldf) {
            self.imm() as u8 & 7
        } else {
            self.opcode() & 7
        }
    }
}

/// Inspect the opcode without executing it or fetching through a bus.
/// Returns the mnemonic and complete byte count. Incomplete input returns
/// `None`. For INTUNDEF, the count ends at the rejected byte.
#[must_use]
pub fn decode(input: &[u8]) -> Option<(&'static str, usize)> {
    let (instruction, len) = decode_form(input)?;
    let name = instruction.map_or("INTUNDEF", |(_, form)| {
        if form.act == Act::Ei && input[1] & 7 == 7 {
            "DI"
        } else {
            form.mnemonic
        }
    });
    Some((name, len))
}
type Decoded = Option<(Prefix, &'static Form)>;
fn decode_form(input: &[u8]) -> Option<(Decoded, usize)> {
    let lead = *input.first()?;
    let mut id = tables::LEAD[usize::from(lead)];
    if id == 255 {
        id = tables::selector(lead, *input.get(1)?);
        if id == 0 {
            return Some((None, 2));
        }
    }
    let prefix = tables::PREFIXES[usize::from(id)];
    let n = usize::from(prefix.bytes);
    let Some((_, form)) = lookup(prefix, *input.get(n)?) else {
        return Some((None, n + 1));
    };
    let len = n + 1 + usize::from(form.inline);
    (input.len() >= len).then_some((Some((prefix, form)), len))
}
