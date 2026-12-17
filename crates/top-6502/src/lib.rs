// SPDX-License-Identifier: MPL-2.0
//! MOS Technology MCS6502 / MCS6507 and Ricoh RP2A03 / RP2A07 — NMOS CPU.
//!
//! # Used in
//!
//! Atari VCS / 2600 (6507), Famicom and NTSC NES (2A03), PAL NES (2A07).
//! The plain NMOS profile is the full-pin reference. Lynx CMOS is reserved
//! below. \[1]\[3]\[6]\[9]\[16] (official pinouts, consensus high for boards).
//!
//! # Overview
//!
//! An 8-bit processor with a 16-bit program counter, little-endian words,
//! one external transfer per active clock and no isolated I/O space. The
//! 6502 generates two phases from its input clock. One VCS CPU cycle spans
//! three TIA color clocks (135 Md ticks). One Ricoh CPU cycle spans 12 NTSC
//! or 16 PAL master clocks. Boards supply time and resolve read data,
//! including undriven bits. \[1]\[3]\[6]\[9]\[16] (consensus high).
//!
//! # Register / port map
//!
//! ```text
//! Register  Bits       Read / write meaning
//! PC        15..0      next instruction-stream byte, wraps at $FFFF
//! A X Y      7..0      accumulator, X and Y index registers
//! S          7..0      stack offset, page $01, wraps within page
//! P          7..0      N V 1 B D I Z C in a stack image (see §4)
//! Address   15..0 out  logical byte address, package width below
//! Data       7..0 I/O  sampled on reads, driven on writes
//! R/W        1    out  high for read, low for write
//! SYNC       1    out  opcode fetch on full 6502
//! RDY        1    in   low holds a read
//! RES IRQ    1 ea in   active low reset and maskable request
//! NMI SO     1 ea in   falling edges request NMI and set V respectively
//! $FFFA/B    low/high  NMI vector in external memory
//! $FFFC/D    low/high  reset vector
//! $FFFE/F    low/high  IRQ and BRK vector
//! ```
//!
//! Full NMOS view, no CPU-owned memory registers. \[1]\[2]\[3] (official),
//! \[7] (high for stacked P). Internal signals need not be package pins.
//!
//! # Behaviour and quirks
//!
//! ## 1. Board profiles
//!
//! ```text
//! Profile          Address  Decimal  Interrupt inputs   Hold eligibility
//! NMOS 6502        A0–15    yes      IRQ NMI SO         reads
//! Atari 6507       A0–12    yes      none               reads
//! Ricoh 2A03/2A07  A0–15    no       IRQ NMI, no SO     reads (internal RDY)
//! Lynx 65SC02      pending  pending  pending            any boundary
//! ```
//!
//! The first three share sections 3–10 with these overrides. On 6507 retain
//! all 16 bits for arithmetic, PC, stack images and page tests. Present only
//! the low 13 bits on **every** access, including dummies, JAM and reset
//! ($1FFC/$1FFD). No external SYNC, IRQ, NMI or SO. BRK, I and the remaining
//! flags still work. \[1]\[3]\[6]\[9]\[12] (official MOS, consensus high
//! for integration).
//!
//! ### 65SC02 variant (M-LYNX)
//!
//! Reserved for M-LYNX. A board chooses a profile **and** revision at setup.
//! Allow a later Lynx II sub-profile with Rockwell RMB/SMB/BBR/BBS if
//! confirmed. Each reserved byte needs explicit length, cycles, accesses
//! and effects. Leave CMOS decode, RMW dummy reads in place of NMOS dummy
//! writes, D clearing on entry and interrupt timing to that section. Do
//! not inherit NMOS illegal opcodes by default. \[4]\[5]\[16] (interface
//! requirement, no claim of fitted silicon).
//!
//! ## Core bus interface contract
//!
//! **2.** Project requirements \[16]\[17], motivated by the observable transfers
//! in \[2]\[4]\[7]\[9]–\[14]. Once merged this interface and its test
//! vectors are frozen. Changes require M-A26, M-NES and M-LYNX agreement.
//!
//! - Specialize opcode, cycle, hold, interrupt, decimal and unstable-opcode
//!   tables at compile time via type parameter or const generic. No dynamic
//!   dispatch per opcode. All profiles expose the same stop and state model.
//! - Before arbitration expose a stable request identity, logical and pin
//!   addresses, direction, write byte if any, **access kind** from the cycle
//!   table, and **would read now** even while held. Report actual bus data
//!   at transfer. Distinguish opcode (including discarded fetch), operand,
//!   data read/write, dummy read/write, stack push/pull and vector fetch.
//!   Tag RMW read, old-value dummy and result separately, preserving each
//!   direction. Never peek ahead for read data. A dummy can select a VCS
//!   bank or touch NES $2002/$2007/$4015–$4017.
//! - A board may withhold grant **before** the next access takes effect.
//!   Apply the profile's eligibility above. While held advance board time,
//!   accrue zero CPU cycles, retain the proposal and perform no CPU effect.
//!   This permits Lynx 16-byte DRAM page refetch, refresh, display DMA,
//!   sleep or Suzy ownership even before writes. Physical repeated reads
//!   during NMOS waits are separate board events (§10). The board chooses
//!   line sample instants. NES OAM/DMC arbitration, M2 duty, halt alignment
//!   and port clocking belong to `top-core::nes` (M-NES U-1100..1199).
//! - Charge the accepted cycle once. The board returns its duration in board
//!   ticks (constant on VCS and NES, potentially variable on Lynx). A cost
//!   returned at completion accounts for service from grant, excluding prior
//!   holds. Honor already elapsed service and schedule only the remainder.
//!   It cannot retroactively delay an observable effect. If readiness is
//!   unknown, keep an open transaction until the board supplies timing.
//! - Stop mid-instruction and save at any boundary including a hold. At an
//!   exclusive cut T, events at T are pending. A posted retry spends nothing.
//!   At grant g reissue the same request and install its receipt immediately,
//!   charging one start unit per ADR-0013 §5. For `g < T` preserve that receipt
//!   until consumed. Synchronize an open-ready update at its due edge, then
//!   perform only outstanding samples, effects and finish phases. A debugger
//!   stop, load or reissue must never repeat an applied write or read-to-clear.
//! - Persist profile identity, registers, opcode and phase, all live address,
//!   data, carry, poll/edge and vector latches, JAM, pending hold and its
//!   cause, request identity, grant, ready marker, timing, sampled byte and
//!   completion progress across chip and board. Split and restore before
//!   grant, after grant, after sample and after effect. Compare ordered bus
//!   events, ticks, state hash and next stop against uninterrupted execution.
//!
//! ## 3. Opcode index
//!
//! High nibble at left, low nibble across. Each entry gives the operation
//! and mode. The suffix selects the cycle row in §4 or §5, **including**
//! the fetch. A bare mnemonic uses implied mode except for the named special
//! rows. Length is one plus the O count, with BRK also consuming padding.
//! `A` denotes accumulator, `#` immediate, `r` relative, `z` zero page,
//! `a` absolute, appended x/y indexed, `i` (zp,X), `j` (zp),Y and `p` (abs).
//! JAM never retires. \[2] (official documented subset), \[4]\[5]\[8]\[9]
//! (consensus high for decode, unstable semantics in §8).
//!
//! ```text
//!      0     1     2     3     4     5     6     7     8     9     A     B     C     D     E     F
//! 0   BRK   ORAi  JAM   SLOi  NOPz  ORAz  ASLz  SLOz  PHP   ORA#  ASLA  ANC#  NOPa  ORAa  ASLa  SLOa
//! 1   BPLr  ORAj  JAM   SLOj  NOPzx ORAzx ASLzx SLOzx CLC   ORAay NOP   SLOay NOPax ORAax ASLax SLOax
//! 2   JSRa  ANDi  JAM   RLAi  BITz  ANDz  ROLz  RLAz  PLP   AND#  ROLA  ANC#  BITa  ANDa  ROLa  RLAa
//! 3   BMIr  ANDj  JAM   RLAj  NOPzx ANDzx ROLzx RLAzx SEC   ANDay NOP   RLAay NOPax ANDax ROLax RLAax
//! 4   RTI   EORi  JAM   SREi  NOPz  EORz  LSRz  SREz  PHA   EOR#  LSRA  ALR#  JMPa  EORa  LSRa  SREa
//! 5   BVCr  EORj  JAM   SREj  NOPzx EORzx LSRzx SREzx CLI   EORay NOP   SREay NOPax EORax LSRax SREax
//! 6   RTS   ADCi  JAM   RRAi  NOPz  ADCz  RORz  RRAz  PLA   ADC#  RORA  ARR#  JMPp  ADCa  RORa  RRAa
//! 7   BVSr  ADCj  JAM   RRAj  NOPzx ADCzx RORzx RRAzx SEI   ADCay NOP   RRAay NOPax ADCax RORax RRAax
//! 8   NOP#  STAi  NOP#  SAXi  STYz  STAz  STXz  SAXz  DEY   NOP#  TXA   ANE#  STYa  STAa  STXa  SAXa
//! 9   BCCr  STAj  JAM   SHAj  STYzx STAzx STXzy SAXzy TYA   STAay TXS   TASay SHYax STAax SHXay SHAay
//! A   LDY#  LDAi  LDX#  LAXi  LDYz  LDAz  LDXz  LAXz  TAY   LDA#  TAX   LXA#  LDYa  LDAa  LDXa  LAXa
//! B   BCSr  LDAj  JAM   LAXj  LDYzx LDAzx LDXzy LAXzy CLV   LDAay TSX   LASay LDYax LDAax LDXay LAXay
//! C   CPY#  CMPi  NOP#  DCPi  CPYz  CMPz  DECz  DCPz  INY   CMP#  DEX   AXS#  CPYa  CMPa  DECa  DCPa
//! D   BNEr  CMPj  JAM   DCPj  NOPzx CMPzx DECzx DCPzx CLD   CMPay NOP   DCPay NOPax CMPax DECax DCPax
//! E   CPX#  SBCi  NOP#  ISCi  CPXz  SBCz  INCz  ISCz  INX   SBC#  NOP   SBC#  CPXa  SBCa  INCa  ISCa
//! F   BEQr  SBCj  JAM   ISCj  NOPzx SBCzx INCzx ISCzx SED   SBCay NOP   ISCay NOPax SBCax INCax ISCax
//! ```
//!
//! ## 4. Expanding one byte into a bus trace
//!
//! Each space-separated access below consumes one cycle. Every read,
//! including a discard, returns the board byte **at that instant**. F reads
//! the opcode at PC then increments PC. O reads the next operand at PC
//! then increments PC. R(a) reads data, D(a) discards a read. W(a,v) drives
//! v. Pointer reads are data reads. `P(b)` pushes b at K = $0100+S then
//! decrements S. `L` reads the current stack address after a pre-increment.
//! V(a) reads a vector byte. See §5 for pull timing.
//! \[1]\[2] (official), \[4]\[8]\[9]\[10] (consensus high).
//!
//! For the general memory rows append exactly one tail at effective address E.
//!
//! - Read (all other memory operations, including NOP) uses R(E). A memory
//!   NOP discards this data. An immediate uses O alone after F.
//! - Store (STA/STX/STY/SAX/SHA/SHX/SHY/TAS) uses W(E,source) with §8
//!   overrides. No extra read of E beyond the listed prefix.
//! - Memory RMW (ASL/LSR/ROL/ROR/INC/DEC/SLO/SRE/RLA/RRA/DCP/ISC) uses
//!   R(E) → W(E,old) → W(E,new). Both writes strobe even for equal data.
//!   Use the latched byte despite side effects between transfers. Re-decode
//!   every address on the board, including after a bank switch.
//!
//! ```text
//! Mode      Prefix before tail                     E          Read Store RMW
//! implied/A F D(PC)                                no tail      2    -    -
//! #         F O                                    no tail      2    -    -
//! z         F O                                    z            3    3    5
//! zx/zy     F O D(z)                               wrap8(z+I)   4    4    6
//! a         F O O                                  B            4    4    6
//! ax/ay     F O O [D(Q)]                           B+I          4+c  5    7
//! i         F O D(z) R(t) R(wrap8(t+1))            B            6    6    8
//! j         F O R(z) R(wrap8(z+1)) [D(Q)]          B+Y          5+c  6    8
//! ```
//!
//! Only combinations in §3 exist. z is the single zero-page operand,
//! t = wrap8(z+X), I here is the suffix's index register. B is low then
//! high from O O or the pointer pair. E wraps at 16 bits. Q joins B's
//! high byte to E's low byte. c=1 when E and B differ in page, else 0.
//! Include D(Q) on c=1 for reads and **always** for stores and RMW. Thus
//! an indexed RMW without carry reads the same address twice and modifies
//! the second value. Example LDA $12FF,X with X=1 reads $1200 then $1300.
//! STA at that index reads $1200 then writes $1300. \[2]\[4]\[9]\[10]
//! (consensus high).
//!
//! P bit 5 reads as one in a push. B (bit 4) distinguishes PHP/BRK (one)
//! from IRQ/NMI (zero). Neither is a writable latch. PLP and RTI restore
//! only N,V,D,I,Z,C. \[7]\[8] (consensus high).
//!
//! ## 5. Control, stack and exception cycles
//!
//! Let U be the starting PC, H/L suffixes the high/low bytes of a word,
//! B the word from two operand reads and T the word from the low/high
//! pulls, target or vector reads. `F!` is a discarded opcode fetch without
//! increment, `D+` a dummy PC read with increment.
//! `D(K)-` reads the stack then decrements S. \[2]\[4]\[7]–\[10]
//! (official instruction effects, consensus high for transfers).
//!
//! ```text
//! Operation   Cycles  Transfers in order                                     Result
//! JMPa          3     F O O                                                  PC=B
//! JMPp          5     F O O R(B) R((B & $FF00) | wrap8(B+1))                 PC=T
//! JSRa          6     F O D(K) P((U+2)H) P((U+2)L) O                         PC=B
//! RTS           6     F D(PC) D(K) L L D(T)                                 PC=T+1
//! RTI           6     F D(PC) D(K) L(status) L L                            PC=T
//! PHA/PHP       3     F D(PC) P(A or P with B=1)
//! PLA/PLP       4     F D(PC) D(K) L(A or status)
//! BRK           7     F D+ P((U+2)H) P((U+2)L) P(status,B=1) V(v) V(v+1)    PC=T
//! IRQ/NMI       7     F! D(U) P(UH) P(UL) P(status,B=0) V(v) V(v+1)         PC=T
//! RESET         7     D(U) D(U) D(K)- D(K)- D(K)- V($FFFC) V($FFFD)         PC=T
//! ```
//!
//! For pull sequences the stack dummy uses entry S. Increment S as
//! the dummy completes and again as each nonfinal pull completes. L uses
//! that updated S without a second increment. Net effect is S+1 per byte. JSR
//! reads its target high **after** both pushes, so stack aliases matter.
//! JMP ($12FF) takes the high byte from $1200. \[4]\[8]\[9]\[10] (high).
//!
//! Relative branches start F O (2 cycles). Test N clear/set for BPL/BMI,
//! V clear/set for BVC/BVS, C clear/set for BCC/BCS and Z clear/set for
//! BNE/BEQ. Let W=U+2 and T=W+signed 8-bit displacement. False leaves
//! PC=W. True adds D(W) (3 cycles) and, if pages differ, D(W high joined
//! to T low) (4 cycles), then PC=T. Applies in both directions including
//! 16-bit wrap. Target fetch belongs to the next sequence. \[2]\[4]\[7]
//! (official and consensus high).
//!
//! ## 6. Register and ALU effects
//!
//! Only named destinations and flags change. Byte results wrap. NZ means
//! N from bit 7 and Z from equality to zero. \[2] (official), \[4]\[9]\[10]
//! (consensus high for stable undocumented combinations).
//!
//! - LDA/LDX/LDY and PLA load the named register, updating NZ. STA/STX/STY
//!   drive that register. TAX/TAY/TXA/TYA/TSX/TXS copy first to second,
//!   updating NZ except TXS. INX/INY/DEX/DEY increment/decrement and set NZ.
//!   CLC/SEC, CLI/SEI, CLD/SED clear/set C,I,D respectively. CLV clears V.
//!   NOP has no register effect irrespective of length.
//! - AND/ORA/EOR combine A with the operand by AND/OR/XOR into A, updating
//!   NZ. BIT sets Z from zero intersection with A and copies operand bits
//!   7,6 to N,V. CMP/CPX/CPY test A/X/Y minus operand without storing,
//!   setting NZ on the difference and C on unsigned greater or equal.
//! - INC/DEC add/subtract one in memory, setting NZ. ASL/ROL shift left,
//!   LSR/ROR right, on A or memory. C receives the displaced bit. The new
//!   bit is old C for rotates, zero for shifts. Update NZ on the result.
//! - ADC adds A, operand and C. SBC ($E9 and $EB) subtracts operand and
//!   (1−C) from A. Binary result goes to A with NZ, C on carry/no borrow
//!   and V on signed overflow. Decimal overrides follow in §7.
//! - LAX loads A and X together, LAS loads A,X,S with memory AND old S,
//!   both set NZ. SAX stores A AND X. ANC ($0B/$2B) performs AND then
//!   copies N to C. ALR performs AND then LSR A. AXS/SBX subtracts the
//!   immediate from (A AND X) into X with compare flags, ignoring C and D.
//! - SLO, RLA, SRE, RRA apply ASL, ROL, LSR, ROR to memory then ORA, AND,
//!   EOR, ADC respectively using the new byte. Preserve shift carry into
//!   the second operation. DCP decrements then compares A, ISC increments
//!   then subtracts with SBC. The second operation supplies final NZ.
//!   RRA and ISC obey §7. No second bus read for the ALU operation.
//!
//! ## 7. Decimal mode, including invalid digits
//!
//! On MOS use decimal arithmetic iff D=1. Ricoh still sets, stacks, pulls
//! and clears D, but always selects binary arithmetic, including ARR, RRA
//! and ISC. No timing change. \[2] (official valid BCD), \[6]\[8]\[10]\[15]
//! (consensus high for NMOS flags and invalid inputs, Ricoh die analysis).
//!
//! Use wide signed intermediates. Split A and operand M into upper and
//! lower **digits** (0..15). For ADC let l be the sum of low digits and
//! carry-in, h the upper sum plus **one** if l≥10. For each of l,h add
//! six if ≥10 then retain its low four bits. Join corrected h:l into A.
//! C is h≥10 before correction. Z uses the low byte of the unadjusted
//! **binary** sum. N uses bit 3 of h before upper correction. V is set
//! when original A and M signs agree and that N differs from A's sign.
//!
//! For SBC subtract lower digits with borrow-in 1−C. Subtract upper digits
//! with a borrow of one iff the lower difference was negative. Subtract
//! six independently from each negative difference and join their low
//! four bits. C,N,V,Z all come from ordinary binary SBC. Never normalize
//! invalid input digits first. \[6]\[8]\[10] (high).
//!
//! ```text
//! A  op M   C-in    A'   N V Z C    D=1, MOS
//! 79 +  00    1     80   1 1 0 0
//! 89 +  76    1     66   0 0 1 1
//! 2F +  4F    0     74   0 0 0 0
//! BA -  1B    0     98   1 0 0 1
//! 00 -  00    0     99   1 0 0 0
//! ```
//!
//! ARR ($6B) forms m=A AND immediate, then rotates m right through C into
//! r. NZ refer to r, V to XOR of r bits 6 and 5. Binary A=r and C=r bit 6.
//! In decimal mode adjust each digit of r separately by adding six modulo
//! 16 when the **corresponding digit of m plus its own low bit** exceeds
//! five. C reports upper adjustment. Keep the pre-adjustment NZV.
//! \[4]\[8]\[10]\[11] (consensus high).
//!
//! ## 8. Unstable operations and JAM
//!
//! These deterministic profile choices may vary on real parts.
//! \[8] contains generated cases. Static source comparison
//! uses normal execution, no debugger traps, random register overrides or
//! developer timing options. No emulator or transistor simulation was run.
//!
//! - ANE/XAA ($8B) loads A with `(A | k) & X & immediate`. LXA ($AB)
//!   loads A and X with `(A | k) & immediate`. Both set NZ. Use k=$EE for
//!   both on all three profiles, also across holds. Of all 256 masks this
//!   alone fits all 10,000 rows per opcode per set \[8]. Stella agrees.
//!   `Gopher2600` uses zero for LXA, MAME effectively uses zero for ANE and
//!   $FF for LXA, `Mesen2` effectively uses $FF for LXA. The Ricoh contract
//!   follows `nes6502` here. `AccuracyCoin` deliberately tolerates differing
//!   masks. \[9]–\[11]\[13]\[14] (high for corpus, medium for hardware,
//!   U-1400). For LAS follow Stella, `Gopher2600` and `Mesen2` (§6), despite
//!   MAME forcing X=$FF and ORing $51 into A.
//! - For SHA/AHX ($93/$9F) and TAS/SHS ($9B) let G=A AND X. TAS also
//!   sets S=G at the final write. For SHX ($9E) G=X and SHY ($9C) G=Y.
//!   No flags change. Use §4's B,E,Q, with H=wrap8(high(B)+1).
//!   In all cases D(Q) precedes the write.
//! - **Plain NMOS and Ricoh** drive G AND H. Write to E on no carry.
//!   On carry replace E's high byte with G AND H, keeping E's low byte.
//!   This matches all 50,000 last writes per set \[8] and MAME \[9]
//!   (consensus high for vectors, medium for silicon). For Ricoh, if DMA
//!   held that specific D(Q), drive G unmasked while retaining the same
//!   address rule. Earlier holds or merely expensive cycles do not qualify.
//!   This follows `Mesen2` \[13] (single-source, medium). `AccuracyCoin`
//!   tests loss of masking and distinguishes multiple SHA/TAS high-byte
//!   outcomes, including dependence on X alone \[14]. SST has no stalls.
//!   Keep plain NMOS masking through RDY pending U-1401/U-1402.
//! - **6507** writes to E and drives `G & wrap8(high(E)+1)` even on carry,
//!   then applies the package address mask. RDY changes neither formula.
//!   Follow Stella \[10] (`single-source (Stella)`, medium, corroborated by
//!   `Gopher2600` \[11], differs from MAME and SST, U-1401). Example SHX
//!   $12FF,Y with Y=1, X=$0F reads $1200 then writes $04 to $1300.
//!   Plain NMOS and Ricoh write $03 to $0300. Ricoh with DMA on the dummy
//!   drives $0F at $0300. See §11 for the narrow comparison exception.
//! - **JAM/KIL** has no finite cycle count. F, D(PC), D($FFFF),
//!   D($FFFE), D($FFFE), then D($FFFF) indefinitely. Preserve PC=U+1
//!   for observation. No retirement, polling or new opcode, even after
//!   IRQ/NMI. Reset escapes. Keep the board running. \[8]\[9]\[18]
//!   (consensus high for halt and bus pattern, PC convention from SST).
//!   Stella's invalid-instruction error, `Gopher2600`'s idle loop and
//!   `Mesen2`'s repeated opcode are host treatments of the halt. Use the
//!   bus oracle for visible reads \[10]\[11]\[13]\[16].
//!
//! ## 9. Interrupt recognition, reset and cold state
//!
//! 1. Sample active-low IRQ level and NMI falling edge during φ2. Their
//!    detector outputs are available the following φ1. NMI stays pending
//!    until taken, needs a high sample before another fall, and wins over
//!    IRQ. IRQ is level sensitive and needs I clear. A winning NMI does
//!    not queue a losing IRQ. \[1]\[7]\[13] (consensus high).
//! 2. Normally use the **penultimate** cycle's line sample for the final
//!    cycle's decision, including any page penalty. A hit substitutes the
//!    §5 sequence for the next instruction. CLI, SEI and PLP poll with old
//!    I, so CLI can let one instruction through and SEI can still admit
//!    IRQ. RTI restored P on cycle 4, so the cycle 5 sample uses restored I.
//!    Test both directions of each I change. \[7]\[13] (high).
//! 3. Branches always use cycle 1, never cycle 2. A taken same-page
//!    branch adds no poll. A crossing branch also uses cycle 3 before
//!    fixing the high byte. Keep a hit at either point even if IRQ rises
//!    again. An edge too late for the last poll waits through the target
//!    instruction. Test pulses at each of cycles 1–4. \[7]\[18] (high).
//! 4. Select v after cycle 4. Normally v=$FFFE for IRQ/BRK and $FFFA for
//!    NMI. A pending NMI through cycle 4 of IRQ or BRK hijacks **both**
//!    vector reads without changing return PC or stacked B. Consume that
//!    edge once. A later edge cannot split the vector. A preaccepted IRQ
//!    over a fetched BRK discards the fetch (B=0), whereas IRQ during a
//!    committed BRK cannot redirect its vector. Push old I, set I on
//!    vector low, leave D alone. No ordinary poll during entry. Run at
//!    least one handler instruction before servicing a later edge. Test
//!    NMI on cycles 4 and 5 for both frames. \[1]\[7]\[13] (high).
//! 5. Accepted reset overrides JAM and interrupt dispatch. Use §5's seven
//!    reads, S decreases by three, I becomes one, A/X/Y and C/Z/D/V/N
//!    survive warm reset. Discard pending interrupt decisions. This is
//!    the entry trace, excluding any time spent holding RES asserted.
//!    Stella initializes state and reads the vector directly. For reset
//!    bus traffic follow `Visual6502` and MAME \[7]\[9]\[10]\[18] (high).
//! 6. Do not rely on cold A/X/Y, pre-reset S or PC, or C/Z/D/V/N on
//!    generic MOS or VCS. The session supplies undefined inputs from its
//!    recorded seed **before** the sequence, including the first dummy
//!    address. S=$00 then yields $FD. Power cycles the VCS, Game Reset
//!    is a console input. \[10]\[16] (project policy). For Ricoh use
//!    A=X=Y=S=0 and C=Z=D=V=N=0 before cold entry as the NES-CPU-07
//!    RP2A03G baseline \[7] (hw-measured for that board, medium when
//!    extended to other revisions). Pre-vector PC remains unspecified.
//!
//! ## 10. RDY timing and dedicated test matrix
//!
//! For a legal transition during φ1, sample RDY in that cycle's φ2.
//! Low on a read prevents advancement into the next phase of execution.
//! Keep that address, direction and kind pending through every low sample.
//! The **first high sample** completes the pending read with that cycle's
//! data. Advance once. A low pulse confined to writes has no delayed
//! effect. If it persists, every consecutive write completes, then the
//! first read holds. \[1] (official), \[4]\[10]\[12] (consensus high).
//!
//! Do not advance the microsequence or take interrupts while stopped.
//! Continue observing pin changes. Retain a pending NMI edge, sample live
//! IRQ on resumed polling, preserve decisions already taken (medium,
//! U-1403). On a plain bus the held read remains driven. Board logic owns
//! physical strobes on wait clocks, including Ricoh DMA repeats \[12].
//! For VCS WSYNC use Stella's wait before the next read, without additional
//! device callbacks during the wait. `Gopher2600` checks between instructions,
//! MAME adjusts remaining time at WSYNC. Test the finer read boundary even
//! within an instruction. \[9]–\[11] (single-source (Stella), medium, U-1403).
//!
//! The following are synthetic acceptance vectors derived from §§2–9 and
//! \[1]\[10]\[12]\[17]. Cycle numbers start at F=1. For each read listed,
//! hold separately for 1, 2 and 7 clocks, then release. Vary returned data
//! on each attempt. Compare with the unstalled trace using only release
//! data for the CPU. Assert constant pending identity, zero CPU progress
//! during each wait, exact elapsed board ticks and one completion. Repeat
//! with stop/save/load in every held phase and on release.
//!
//! ```text
//! Probe                                  Expected boundary or invariant
//! LDA #imm, NOP                          hold 1 or 2, no extra PC increment
//! LDA $12FF,X X=1                        4 holds $1200, 5 holds $1300
//! STA $12FF,X X=1                        4 may hold, 5 writes despite low
//! INC $02 (WSYNC), old=$7F               3 read, 4 writes $7F, 5 writes $80
//!   WSYNC asserted by write 4            next F held if still low after 5
//!   release before next F                no deferred hold or lost write
//! ASL $1200,X X=0                        4 dummy, 5 data, 6/7 both write
//! PHA / PLA with S=$00                   push 3 wraps S, pull 3/4 hold separately
//! JSR with RDY low from 4                4 and 5 push, 6 holds target high
//! BRK with RDY low from 3                3–5 push, 6 holds vector low
//! RTI / RTS                              hold 2–6 singly, no repeated S change
//! BNE false / true same / true crossing  hold 1–2 / 1–3 / 1–4, retain poll sites
//! BNE at $12FD, offset +2, Z=0           3 reads $12FF, 4 reads $1201, next F $1301
//! RESET / JAM                            hold each read, resume same sequence
//! SHX example §8                         DMA on 3 vs 4, check address AND data
//! Lynx synthetic write, hold 2 ticks     no early strobe, cost 5 gives 7 ticks
//! ```
//!
//! Also pulse low for exactly each individual write, then span the entire
//! write train and two read attempts. Verify no duplicate push or RMW,
//! no stall in the first case, exactly two wait clocks in the second.
//! Inject NMI and a short IRQ during a held read. Use a held opcode fetch
//! of a two-cycle NOP with I clear. A pulse gone before release must not
//! qualify as a live IRQ. A latched NMI must vector after that instruction.
//! For 6507 ensure both lines have no effect. \[1]\[7]\[12]\[17] (test contract).
//!
//! ## 11. `SingleStepTests` harness and additional oracles
//!
//! Harness contract \[8]\[15]–\[17]. JSON, serde and test memory belong in
//! `crates/top-vectors`, never this crate. Pin both sets in one
//! `corpus/singlestep/m6502.sha256`. Include source URL and commit in
//! comment lines and SHA-256, two spaces and relative path per file,
//! `6502/v1/00.json` through `ff.json` and likewise `nes6502/v1`. Verify
//! digests before running, reserve another path prefix for CMOS.
//!
//! - Use `6502` for full NMOS and the 6507 execution profile, `nes6502` for
//!   both Ricoh profiles. Supply flat 64 KiB sparse RAM on **logical**
//!   addresses to isolate the CPU. Separately test physical 6507 aliases
//!   (e.g. $1FFF and $FFFF), vectors and absent pins with board decode on.
//! - Start at the supplied PC and registers with lines inactive, RDY high.
//!   Load only initial RAM. Reject missing read data. Writes may introduce
//!   final-only cells. Compare every address, byte and direction in order,
//!   cycle count, final PC/S/A/X/Y, six live P bits and all specified final
//!   RAM. Check stacked P exactly. Detect extra transfers and writes even
//!   to ignored addresses. Stop before next F. For JAM compare the finite
//!   trace as a prefix (11 reads for $02), then require persistent halt
//!   and reset recovery separately. SST has no access kinds or pin changes.
//!   Supplement with §§4–5 and §§8–10 traces.
//! - One `<profile>.exceptions.tsv` per profile in that directory. Follow
//!   `m68000.exceptions.tsv` and `z80.exceptions.tsv` with comments starting
//!   `#` and `selector<TAB>reason` rows. Unknown, stale or broader matches
//!   fail. No $8B/$AB waiver. Plain and Ricoh need no unstable-store waiver.
//!   The planned `6507.exceptions.tsv` rows below replace **only** a
//!   differing final write pair and its RAM consequence on page carry.
//!   Reconstruct expected RAM by applying the §8 write to the initial
//!   image, preserving any untouched value. Require both the original SST
//!   pair and the replacement to satisfy §8. Count hits per pinned file,
//!   never skip an instruction or mask a bad dummy read.
//!
//! ```text
//! selector             reason (tab separator on disk)
//! 93-cross-final       U-1401 Stella SHA (zp),Y, 4880 differing pairs
//! 9b-cross-final       U-1401 Stella TAS abs,Y, 4907
//! 9c-cross-final       U-1401 Stella SHY abs,X, 4829
//! 9e-cross-final       U-1401 Stella SHX abs,Y, 4796
//! 9f-cross-final       U-1401 Stella SHA abs,Y, 4875
//! ```
//!
//! Klaus Dormann suite \[15] (single-source, high as regression tests).
//! For full NMOS in flat RAM, functional image SHA-1
//! `55c9ab5b137c8ced3c666bfdb55c8285782baad9` loads at zero, starts at
//! $0400 and succeeds in the $3469 self-loop. Other traps or timeout fail.
//! Bruce Clark's decimal test in that suite ships as source, SHA-1
//! `cce00e7892ff03ec0c3ecd3c2129436770c4372f` (unmodified file, **not**
//! a binary digest). Start at $0200, stop at DONE before its CMOS stop
//! byte and require ERROR ($000B) zero. Select CPU type 0, allow invalid
//! digits and test both carry inputs. Defaults check A and C only. Also
//! enable N,V,Z checks in a separately identified build and record its
//! image digest. Neither decimal-enabled oracle is a Ricoh pass criterion.
//!
//! # Known unknowns
//!
//! - U-1400 — ANE/LXA masks by die and bus history. Use $EE.
//! - U-1401 — 6507 high-byte corruption on crossing stores. Use Stella.
//! - U-1402 — Ricoh SHA/TAS variation and DMA overlap. Use §8.
//! - U-1403 — held-read strobes and pending edges. Use §10.
//!
//! # References
//!
//! 1. MOS Technology, [MCS6500 Hardware Manual, Jan 1976](https://bitsavers.trailing-edge.com/components/mosTechnology/6500-10A_MCS6500hwMan_Jan76.pdf),
//!    §§1.3.1–3, 1.4.1.2.8–10 and 1.4.2, pp. 37–44.
//! 2. MOS Technology, [MCS6500 Programming Manual, Jan 1976](https://bitsavers.trailing-edge.com/components/mosTechnology/6500-50A_MCS6500pgmManJan76.pdf),
//!    chapters 5–6 and appendices A–F, especially E.6–9 (PDF pp. 240–243).
//! 3. MOS Technology, [1982 Data Catalog](https://bitsavers.trailing-edge.com/components/mosTechnology/_dataBooks/1982_MOS_Technology_Data_Catalog.pdf#page=34),
//!    MPS 6500 pin diagrams, PDF pp. 33–34.
//! 4. John West and Marko Mäkelä, [NMOS 65xx instruction notes](https://www.nesdev.org/6502_cpu.txt),
//!    `64doc` rev 1.8, `6502_cpu.txt:61–114,269–355,524–535,560–807,843–1310`.
//! 5. NESdev, [CPU unofficial opcodes, Arrangement](https://www.nesdev.org/w/index.php?oldid=23975).
//! 6. NESdev, [CPU clock](https://www.nesdev.org/w/index.php?oldid=24046)
//!    and `Visual6502`, [decimal tests and RP2A03G die](https://www.nesdev.org/w/index.php?oldid=19143).
//! 7. NESdev, [CPU interrupts](https://www.nesdev.org/w/index.php?oldid=21632),
//!    [power-up measurements](https://www.nesdev.org/w/index.php?oldid=22091)
//!    and Michael Steil, [Visual6502 reset trace](https://www.pagetable.com/?p=410).
//! 8. [SingleStepTests 65x02](https://github.com/SingleStepTests/65x02/tree/2f6980a2d95757486c7bee24355c360e40e2a224),
//!    `README.md:7–20`, `6502/README.md:7–39`, `nes6502/README.md:3–41`.
//!    Both sets `v1/{02,8b,93,9b,9c,9e,9f,ab}.json` (10,000 cases each),
//!    NMOS `v1/{00,20,28,40,60,69,6b,e9}.json` (examples).
//! 9. [MAME](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a),
//!    `src/devices/cpu/m6502/` files `m6507.cpp:7–25`, `m6502.cpp:164–314`,
//!    `om6502.lst:322–353,747–760,1187–1207,1439–1452,1931–2000,2208–2246,2286–2295`.
//!    `src/mame/atari/a2600.cpp:264–269,606–610,639–643`, `src/mame/atari/tia.cpp:976–984`,
//!    `src/devices/bus/vcs/rom.cpp:120–133`.
//! 10. [Stella](https://github.com/stella-emu/stella/tree/d3b63f664e7a9ea77f19bd7d568ac2fef88d0137),
//!     under `src/emucore/` see `M6502.cxx:67–115,151–199,364–372`,
//!     `M6502.m4:64–310,398–490,531–544,625–630,680–704,745–751,882–937,949–973,2179–2210`,
//!     `tia/TIA.cxx:288,629–631,1634–1642`.
//! 11. [Gopher2600](https://github.com/JetSetIlly/Gopher2600/tree/ad4c8d52bc797dff10d2a2c8e95a0de679235fa2),
//!     `hardware/cpu/cpu.go:99–106,151–154,599–618,1489–1497,1520–1607,1693–1747`,
//!     `hardware/tia/tia.go:195–199,293–299`.
//! 12. NESdev, [DMA, halt and repeated reads](https://www.nesdev.org/w/index.php?oldid=23450).
//! 13. [Mesen2](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2),
//!     `Core/NES/NesCpu.cpp:33–35,178–238,294–320,327–361,571–580`,
//!     `Core/NES/NesCpu.h:432–448,693–700,716–800`.
//! 14. `100thCoin`, [AccuracyCoin](https://github.com/100thCoin/AccuracyCoin/tree/1de8bbccff1487e16a247c1f03627b515823df7d),
//!     `README.md:167–181,813–816`, `AccuracyCoin.asm:5590–5624,5668–5672,5882–5904,6167–6274,6411–6474`.
//!     Image SHA-1 `25d15a6ad784ae4b7ea398f0f2a15d321fc015a0`, author's
//!     expectations only, no hardware run claimed.
//! 15. Klaus Dormann, [functional tests](https://github.com/Klaus2m5/6502_65C02_functional_tests/tree/7954e2dbb49c469ea286070bf46cdd71aeb29e4b),
//!     `bin_files/6502_functional_test.lst:739–740,13376–13377` and Bruce
//!     Clark, `6502_decimal_test.a65:1–37,41–70,104–121,258–307`.
//! 16. `TopEmu`, [M-A26 D1–3, D9–10 and R-6502](https://plans.paulo.dev/p/m-a26-atari-2600-bb8cffbe),
//!     [M-NES #353](https://github.com/Tower-of-Power/topemu/issues/353),
//!     R-6502 shared interface requirements and M-LYNX amendment.
//! 17. `TopEmu`, `docs/adr/0013-debugger-stop-and-replay.md:94–111,215–241,299–316`
//!     and `corpus/singlestep/{m68000,z80}.exceptions.tsv:1–6`.
//! 18. `Visual6502`, [timing states, branches and forever instructions](https://www.nesdev.org/w/index.php?oldid=19269),
//!     Michael Steil, [perfect6502](https://github.com/mist64/perfect6502/tree/09fc542877a84318291aa42dab143a3e2c3db974),
//!     `README.md:1–12`, `perfect6502.c:134–195`, `netlist_6502.h:157–159`.
//!     Netlist and half-cycle model for resolving future disputes.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
