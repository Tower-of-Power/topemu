<!-- SPDX-License-Identifier: MPL-2.0 -->
# Midway Zeus and Zeus II

**Arcade · 2026-12-29 · [Implementation plan](plan.md)**

Start with the A-21113 *Mortal Kombat 4* cabinet. Its System Test exposes
the PIC, retained storage, clock, two wave banks, fast RAM, display
interrupt, graphics and sound separately [M pp. 18,41]. A useful first
experiment is to fill one pair of pixels through the wave port, draw
through the other port and scan the pair out. That checks the DSP address
unit, write strobes, RGB and depth layout and page selection before a
single textured model is needed.

## 1. Evidence and board selection

[Confidence policy](../../process/CLEAN-ROOM.md). **T** is `official` for
TI silicon. **M, I, E, L, G** are `official` for the specified Midway cabinets,
with **PDF page numbers**, counting the cover. Other letters with decimal
line numbers identify [pinned sources](#references), all **single-source
(MAME)**, including observations in their board notes. Each label governs
the associated paragraph, list or table. Calculations inherit their inputs.
A model observation can seed a labelled test. It cannot certify hardware.
**Proposed** denotes an engineering choice. **Unknown** links to a measurement
question in [§9](#9-known-unknowns). No board, game or reference emulator
was run. No graphics behaviour below qualifies as independently measured.

Unless specified, addresses, register indices, masks and opcodes are hex.
Bit numbers, dimensions, sizes with units and counts are decimal. A C32
address advances one logical **word**. A region offset advances one **byte**.
A wave block is **eight bytes**. Mixing these units changes even the reset
vector and makes plausible pictures with incorrect readback.

| Cabinet | Board selection and evidence | First differentiating test |
|---|---|---|
| Mortal Kombat 4, versions 3.0, 2.1, 1.0 | Zeus 1, common program/data aperture, six buttons each [M pp. 13,41,45,54, B 1413–1452,1540–1604,2016–2018] | Two-player switch test, then display interrupt and background |
| Invasion: The Abductors, 5.0, 4.0, 3.0 | **Zeus 1** plus two guns. Same graphics ports, RAM and sound configuration [I pp. 5,30,33, B 855–875,1454–1461,1605–1673,2020–2022] | Gun interrupt against actual beam coordinates |
| Cruis'n Exotica, 2.4 through early 1.0 builds | **Zeus II**, A-22536 in the 27-inch manual, banked ROM, steering, pedals and link [E pp. 4–5,10,75, B 897–903,1510–1520,1717–1934,2024–2030] | Select a bank, then sweep ADC and keypad |
| The Grid, 1.2, 1.1, 1.01 | **Zeus II**, same bank aperture and link, 49-way stick, trackball and keypad [G pp. 4–7,23, B 905–909,1350–1403,1522–1530,1935–2008,2032–2034] | Separate relative movement from held stick position |

**B 1413–1530, D 36–74,2454–2464,2594–2602, K 100–126,721–723.**
Both Zeus generations pair a TMS320C32 with **ROM-based stereo DCS2,
ADSP-2104**. Seattle's RAM-based ADSP-2115 is another DCS2 configuration.
Killer Instinct 1 and 2 have **mono DCS, ADSP-2105**, and do have an IDE
disk. The reusable parts are the ADSP family and DCS interfaces. Neither
the KI disk nor the Seattle RAM population follows from reuse. See §6.

## 2. C32 and board buses

### Decode and reset

**T pp. 4-7–4-8,4-13,10-5–10-6,10-39,11-14–11-23, B 82–104,238–248,
645–685,855–909.** The following is the logical map. Enforce TI internal
decode before external strobes. The board model covers a subset of the
on-chip peripherals. Gaps in external decode read high in B.

| Word range | Zeus 1 | Zeus II |
|---|---|---|
| 000000–03FFFF | 1 MiB RAM after bootstrap | Same |
| 400000–41FFFF | 512 KiB RAM | Extends to 43FFFF, 1 MiB total here |
| 808000–8097FF | C32 peripheral space, registers below | Same |
| 810000–82FFFF | C32 IOSTRB range, no board target established | Same |
| 87FE00–87FFFF | Two internal blocks, 256 words each | Same |
| 880000–8803FF | Zeus registers, paired indices | Only 880000–88007F, native 32-bit |
| 8A0000–8A00CF, 8C0000–8C0001 | — | IEEE 1394 link, then Grid trackball |
| 8D0000–8D0009 | Board control | Also bank select, driving keypad select extends to 8D000A |
| 900000–91FFFF | — | 128 KiB useful low-byte ZPRAM, also at 920000–93FFFF |
| 990000–99000F | I/O ASIC | Same |
| 9B0000–9B0007 | — | Grid keypad or driving outputs, fitted subsets in §7 |
| 9C0000–9C000F | Invasion uses first word only | Driving analog interface |
| 9D0000–9D000F | — | System, wait and link controls |
| 9E0000 | Possible watchdog write | Same uncertainty |
| 9F0000–9F7FFF, 9F8000 | 32 KiB low-byte CMOS, write arm | M48T35 RAM/clock, write arm |
| A00000–BFFFFF | First 8 MiB of linear ROM | Fixed 8 MiB aperture |
| C00000–FFFFFF | Next 16 MiB of linear ROM | 16 MiB bank window |

**T pp. 4-8,10-5–10-13,10-39, B 238–248,463–562,645–685.** STRB0
covers the low 8M words and 880000–8FFFFF. STRB1 starts at 900000.
Distinguish physical width, data width and program fetch width. Integer
loads of narrow data sign-extend or zero-fill as programmed. Narrow
floating loads align at the high end. Preserve byte enables, RDY waits
and each subaccess. At full width with zero waits a STRB read takes one
H1 cycle, a write two and a read immediately following a write two.
The local control at 8D0001 is a further wait-state lead [U-6343].

**T pp. 7-21–7-25,11-14–11-23, B 238–248, C 612–625.** Processor mode
takes a PC from word zero. In boot mode the interrupt pins select memory
at 001000, 810000 or 900000, handshaking variants or serial loading.
B instead preloads 262,144 low words from the start of the fixed region
and doubles word zero before reset. This describes a comparison image.
It leaves the strap, overlay, copy agent, vector units and reset duration
unexplained [U-6340]. Keep immutable region bytes distinct from RAM.
Test synthetic external-vector and loader paths separately.

**B 82–99,238–248,463–562.** Relative to 8D0000, +0 appears to drive an indicator,
+2 enables retained writes, +3 bit 0 reports watchdog reset, +5 bits 1:0
select a Zeus II bank and +6 reports revision (A0 in the reset model).
+7 and +8 are candidates for wait/ROM configuration, +9 for trackball
reset. Three 16 MiB banks are configured at startup, initially bank 0.
Selection 3, unpopulated sockets and warm reset aliasing need U-6370.

### CPU state and instruction contract

**T pp. 3-2–3-17,4-19–4-23,6-1–6-30,8-1–8-16,13-20–13-31.**
Use 24-bit PC and effective addresses. R0–R7 each retain all 40 bits.
Integer operations, including shifts, address the low 32 and leave the
exponent intact. AR0–AR7 feed two address units. DP supplies the high
eight direct-address bits. IR0/IR1 index, BK defines circular extent,
SP grows upward with preincrement push and postdecrement pop. Include
ST, IE, IF, IOF, RS, RE and RC. Separate fetch, decode, read and execute,
including conflicts and outstanding writes. Cache two 32-word segments
with 19-bit tags, individual present bits and replacement state. Honour
freeze, enable and clear. Fetch timing can change without changing data.

**T pp. 13-2–13-31,13-35–13-37, individual opcode pages in §13.6,
Appendix A table A-1.** Decoder coverage below uses mnemonic families.
Appendix A and the individual operand diagrams define legal bit patterns.
The implementation must test those masks, operand restrictions, flags and
latencies for each form. A mnemonic alone does not determine the bus cycles.

| Form | Operations to cover |
|---|---|
| Integer, carry and divide step | ABSI, ADDC, ADDI, MPYI, NEGB, NEGI, SUBB, SUBC, SUBI, SUBRB, SUBRI, CMPI |
| Logical and shifts | AND, ANDN, OR, XOR, NOT, TSTB, ASH, LSH, ROL, ROLC, ROR, RORC |
| Floating and conversion | ABSF, ADDF, CMPF, FIX, FLOAT, MPYF, NEGF, NORM, RND, SUBF, SUBRF |
| Transfer and stack | LDE, LDM, LDF, LDI, conditional LDF/LDI, STF, STI, PUSH, PUSHF, POP, POPF. LDP assembles as immediate LDI of the address high byte |
| Three-operand suffix 3 | ADDC, ADDF, ADDI, AND, ANDN, ASH, CMPF, CMPI, LSH, MPYF, MPYI, OR, SUBB, SUBF, SUBI, TSTB, XOR |
| Flow | BR, BRD, Bcond, BcondD, DBcond, DBcondD, CALL, CALLcond, RETScond, RETIcond, TRAPcond, RPTB, RPTS |
| System | NOP, IACK, IDLE, IDLE2, LOPOWER, MAXSPEED, interlocked LDFI/LDII/STFI/STII/SIGI. SWI is reserved for emulator intervention |
| Parallel with STF | ABSF, ADDF3, FLOAT, LDF, MPYF3, NEGF, STF, SUBF3 |
| Parallel with STI | ABSI, ADDI3, AND3, ASH3, FIX, LDI, LSH3, MPYI3, NEGI, NOT, OR3, STI, SUBI3, XOR3 |
| Other parallel | Two LDF or two LDI. MPYF3 with ADDF3 or SUBF3, MPYI3 with ADDI3 or SUBI3 |

**T pp. 6-4–6-28,13-20–13-31,13-41–13-43, §13.6 MPYI.**

1. General operands use bits 22:21 for register, direct, indirect or
   immediate, 20:16 for the register field and 15:0 for the operand.
   Decode signed, unsigned and short floating immediates per operation.
   Indirect modes include indexed access with or without update, pre/post
   modification, BK wrapping and bit-reversed carry. Treat the modification
   field and AR selector separately from the eight-bit displacement.
2. With binary prefix 001, bit 21 makes source 1 (15:8) indirect and
   bit 22 does the same for source 2 (7:0). A clear bit selects a register.
   Restricted displacements are zero, one or an index. Both
   addresses see old state. If both modify one AR, source 1 wins. In the
   parallel multiply/add format the corresponding winner is source 3.
   Read sources before writeback, including a parallel store of the old
   result register. In the binary 10 multiply/add group, bits 25:24 route
   sources, 23 selects R0/R1 for multiply and 22 selects R2/R3 for the
   other ALU. Bits 21:19 and 18:16 name register inputs. The bottom two
   bytes supply sources 3 and 4. Revision 2.0 allows a binary 111 prefix
   in either byte to select a five-bit register [U-6344]. Model one
   instruction with two effects.
3. MPYI multiplies signed low 24-bit operands. Test the upper 16 product
   bits against sign extension of the low 32 for overflow. Apply OVM only
   where specified. ST bits 0–6 are C,V,Z,N,UF,LV,LUF. Preserve sticky
   flags and per-op unaffected bits. Arithmetic flag writes generally
   require R0–R7 destinations, with compares and bit tests independent.
4. Conditional encodings 00–0A select always, C, C or Z, neither,
   clear C, Z, clear Z, N, N or Z, neither N nor Z, clear N. 0B is unused.
   0C–13 test clear/set pairs for V, UF, LV and LUF. 14 tests Z or UF.
   Do not substitute a host signed comparison for an ST test.

**T pp. 7-2–7-10,7-26–7-41,7-49–7-52,13-27,13-81–13-89,13-97–13-100,13-211–13-214,
O 5557–5650, C 950–1027.** Number the branch word P.

- Use the individual opcode diagrams. Bits 31:26 are binary 011010
  for Bcond, 011011 for DBcond and 011100 for CALLcond. The prose on
  p. 13-27 reverses bit 26 for B and DB. Bit 25 selects relative (1)
  or register (0), bits 24:22 select AR for DB, bit 21 selects delay
  for B and DB and bits 20:16 give the condition. A taken CALLcond
  pushes P+1 and uses P+1 for relative addressing. TI lists five cycles
  for CALLcond, four for absolute CALL.
- Standard taken branches refill the pipeline (four cycles before stalls).
  BR/BRD use an absolute 24-bit target. For relative Bcond/DBcond add
  signed 16-bit displacement to P+1, or **P+3** for delayed forms.
  Register targets use the selected register. DB decrements the low
  24 bits of AR even on a failed condition, preserves its top byte and
  also requires a nonnegative signed result.
- BRD, BcondD and DBcondD issue in one cycle. Latch condition and target,
  execute P+1 through P+3, then redirect if taken. Defer interrupts through
  all three even when untaken. Stalls extend time without consuming slots.
  Branch, call, return, trap, idle and repeat in those slots violate TI's
  restrictions. Expose undefined sequences to diagnostics.
- RPTB costs four cycles, sets RM and takes RS=P+1, inclusive RE from
  unsigned immediate 24, RC preloaded. Use the opcode sheet and O here.
  T p. 7-5 also describes relative/register forms absent from the encoding
  on p. 13-211. At RE decrement RC modulo 32 bits. Loop when the result
  is signed nonnegative, otherwise clear RM. RC=0 executes once,
  RC=80000000 gives 2³¹+1 passes. RE below RS leaves RM set without
  normal looping. The block is interruptible. Preserve its context across
  an ISR. TI excludes standard control changes at its end and delayed
  branches in its last four positions.
- RPTS costs four setup cycles, loads RC from its source (immediate
  unsigned), sets RM and S and loads both RS and RE with P+1. Reuse
  the next instruction word for count+1 ordinary iterations without another
  fetch or interrupt service between iterations. Data accesses still happen.
  Save the held instruction. IDLE waits for interrupt, IDLE2 stops internal
  clocks until external wake, LOPOWER divides full speed by 16 and
  MAXSPEED restores it.
- ST.13 enables interrupt service. ST.14 selects level (0) or edge (1)
  for INT0–3. Preserve pending flags independently of masks and account
  for pipeline latency on IE/ST changes. On acceptance push the return PC,
  clear GIE and fetch a handler address. RETI restores PC and enables GIE.
  IF bits 31:16 shifted left eight give the vector base, with offsets
  1–4 external, 5–6 serial TX/RX, 9/A timers, B/C DMA and 20–3B traps
  0–27 [T pp. 3-13–3-15]. Reset remains at zero.

### Deterministic TI arithmetic

**T pp. 3-3,5-4–5-13,10-5–10-6.** Read the sign separately from the
signed two's-complement exponent E. Let F be the unsigned k-bit stored
fraction. For a normalized value the omitted bit is the complement of the
sign. The **signed** significand in units of 2⁻ᵏ is 2ᵏ + F for sign 0 and
F − 2ᵏ⁺¹ for sign 1. Multiply by 2^(E−k). This gives [1,2) and
[−2,−1) before scaling. The most negative exponent denotes zero, with
zero sign and fraction in the canonical encoding. No exponent bias,
subnormals, infinities or NaNs.

| Use | E | Sign | k | Canonical zero |
|---|---|---|---:|---|
| Short immediate | 15:12 | 11 | 11 | 8000 |
| C32 external 16-bit float | 15:8 | 7 | 7 | 8000 |
| Single in a word | 31:24 | 23 | 23 | 80000000 |
| Extended in Rn | 39:32 | 31 | 31 | 8000000000 |

**T pp. 5-6–5-7,5-12–5-13,10-6.** Use the external format diagram
and load alignment for the seven fraction bits. The range example on
p. 5-7 uses a power of −8 despite the eight-bit field including the sign.
Sign-extend short immediate exponents, handle short zero specially and
zero-pad low mantissa bits on expansion. A single store drops the low
eight register bits. Storing and reloading can lose information.

**T pp. 5-26–5-43,13-204–13-205. Proposed integer contract for
`top-tms320c3x`.**

- Keep raw register bits. Use wider signed integers for explicit leading
  bits, carries, exponent sums and normalization. Align the smaller addend
  by arithmetic right shift, add or subtract at extended precision, then
  renormalize until sign and next bit differ. Handle cancellation before
  leading-bit counting. Underflow produces zero, overflow the appropriate
  signed endpoint. Apply the instruction's flags separately. NORM takes
  an unnormalized input without inserting the normal implied bit.
- MPYF first narrows **both** sources to single, even registers. Include
  the implied bits, form the full signed product (allow 50 bits), normalize
  with up to two right shifts, adjust exponent and retain extended precision.
  A parallel add sees its own inputs. No fused multiply-add.
- RND adds half a single unit at the input exponent, 2^(E−24), then
  normalizes and narrows, ties toward positive infinity. Preserve Z and C.
  A zero source sets UF. FIX floors via sign-preserving shift and saturates
  out-of-range values. FLOAT normalizes the signed integer. Use explicit
  shift bounds and wrap rules, with no host floating environment.
- Derived witnesses in single hex are 00000000 = +1, 00400000 = +1.5,
  00800000 = −2, 00C00000 = −1.5, FF800000 = −1. FIX(−1.5) gives −2.
  Extended 0000000080 stores as 00000000 but rounds to single 00000001.
  Squaring −2 must produce 02000000. Check both raw result and ST.

### On-chip transfers and time

**T pp. 4-13,12-2–12-9,12-49–12-67.** All addresses below are words.

| Function | Decode |
|---|---|
| DMA0, DMA1 | Bases 808000 and 808010, offsets +0 control, +4 source, +6 destination, +8 count |
| Timer 0, 1 | Bases 808020 and 808030, +0 control, +4 current count, +8 period |
| Serial | 808040 global, +2/+3 TX/RX pins, +4/+5/+6 clock control/count/period, +8 TX, +C RX |
| External strobes | 808060 IOSTRB, 808064 STRB0, 808068 STRB1 |

**T pp. 12-49–12-65.** Each DMA channel has 24-bit source, destination
and unsigned count. Integer transfers proceed through a temporary word.
Control bits 1:0 select cancel after current access, pause after access,
pause after whole transfer or run/resume. Status 3:2 distinguishes held
between words, held with data, reserved and busy. Bits 4/5 increment or
decrement source after read, 6/7 destination after write. Equal controls
hold the corresponding address. Bits 8 and 9 require separate enabled
events for read and write respectively. Decrement at write initiation,
stop at zero if bit 10 is set and signal terminal count if bit 11 is set
after write completion. Distinguish a count wrapping through zero from
arming a stopped zero count [U-6341].

Independent resources can progress together. For contention, bits 13:12
00 favour CPU and 11 favour DMA. **TI conflicts with itself.** Table 12-6
uses 10 for rotation and channel 0 bit 14 set for round robin. Table 12-8
and §§12.3.5–6 use 01 for rotation and bit 14 clear for round robin.
Use the detailed arbitration sections for provisional comparisons, CPU
first on a fresh alternating conflict, channel 0 first after reset, rotate
per access. Keep the conflict and zero-count start visible [U-6341].

**T pp. 12-4–12-8, B 645–685,1416,1466.** Nominal CLKIN 60 MHz gives
30 MHz H1, internal timer 15 MHz. Control bit 9 selects H1/2 when set,
otherwise synchronized TCLK. B's external 10 MHz is an assumption [U-6342].
Bit 7 clear holds divider and count. Bit 6 requests restart on release.
Match a 32-bit increment against period, reset on equality. A below-count
period may require wrap. Peripheral writes win a coincident update. Bit 8
chooses a one-H1 pulse or toggling clock, bit 10 inverts and 11 reports
status. When counter and period are both zero, pulse status stays set or
clock mode cycles in two H1 periods. Do not divide by zero.

## 3. Zeus 1 graphics

### Host ports and storage

**V 53–57,87–144,237–266,329–409,420–430,510–738.** Offsets from
880000. A pair of successive indices refers to one register. In narrow
mode odd writes stage the high half, even writes update the low half
and trigger effects. In wide mode write a full word at the even index.
An odd wide access is suspect. Test order and repeated triggers.
Bit 17 of 80 selects wide traffic.

| Offset | Visible function or provisional decode |
|---|---|
| 00, 04, 06 | Low RGB555 constant and texture fields, UV scaling/depth control, upper texture descriptor |
| 08, 0A, 0C, 0E | Four screen points, signed X low and Y high |
| 4E, 52, 5C, 60 | Source/destination factors, staging copy into B2, blend control, bit 0 draw request. Solid rectangle path observed with 80 low 24 = 22FCFF |
| 70, 72, 74, 7E | XYZ translation from low halves shifted 16, depth offset from high half of 7E |
| 80, 84 | Access mode and FIFO-empty interrupt enable bit 25, render row from 84 low bits |
| B0, B2, B4, B6 | Two data words, expanded block address, access controls |
| C0–CA even, CC | CRT controls and display base, independent of render row |
| E0 | Append a 32-bit command word on commit |
| F0, F2, F4, F6 | Horizontal and vertical position, blanking in F4 bit 11, status polled with mask 9. Other constant status bits and readiness times remain provisional |

**V 639–697.** B6 bit 31 selects bank 1, bit 16 causes a B4 write to
fetch both data words, bit 17 increments after write. Bits 20–23 gate
successive 16-bit lanes. Bit 25 selects the triggering data word (clear
B0, set B2). B4 low nine bits select a block column, high half a row.
The reference increments the raw address. Check column overflow,
contention and partial access before asserting physical wrap [U-6354].

**V 53–57,87–144,201–223,329–335,1067–1075,1182–1215.**

- Bank 0 has 512 × 2048 blocks (8 MiB) for models, tables and textures.
  Compact model and palette pointers have the row starting at bit 12
  instead of 16. The texture descriptor joins bits 31:26 above 15:0
  to form a row address. Align down to an even row, scale by the byte
  pitch (512 shifted right by bits 24:22), then resolve to a block.
- Bits 17:16 select layout 1 or 2, bit 21 selects eight rather than four
  bits per index. Each block contains two rows of four bytes in layout 1
  or four rows of two bytes in layout 2. Thus the respective 4-bit tiles
  span 8×2 and 4×4 texels, the 8-bit tiles 4×2 and 2×4. Even X uses the
  low nibble. A tile row advances pitch times tile height. Test with
  distinct indices in each nibble and on both sides of every tile edge.
- Bank 1 has 512 × 512 blocks (2 MiB). Each pair holds two consecutive
  RGB555 pixels then their two 16-bit depth words. A render line advances
  2,048 bytes, with 512 pixel positions addressed within it. Active rows
  0–255 and 256–511 can serve as two pages. Software selects each base
  independently. CC uses the expanded address.
  Preserve untouched lanes and pages, including when display and render alias.

### Commands and lists

**V 442–495,733–953,967–1050.** The top byte dispatches a host packet.
Lengths count **32-bit words including the header**. Grouping by length
is a hypothesis about the wire protocol. Retain the partial packet.

| FIFO opcode | Words | Evidence |
|---|---:|---|
| 00, 01 | 2, all-zero header consumes 1 | Low 24 select pointer destination, next word supplies value. 008000/018000 name object data and 00C040 palette |
| 13, 67 | 1, 3 respectively | Draw with current object and register texture state, or supply explicit object pointer and texture descriptor |
| 17, 18 | 1, 2 | Target bits 22:16. Immediate low half or following full word |
| 1A, 1B | 1 | Synchronization candidates. Completion edge unproven |
| 1C, 1E | 8 or 13 | Matrix and translation. Low half 7FFF selects the longer form |
| 23, 2E | 2 | Signed light Z in header low half, X/Y in low/high halves of second word |
| 25, 28, 30 | 4 or 10, possible 2 | Direct primitive or clear candidate. Mask 808000 in header predicts long form. An early program uses a different 25 length [U-6351] |
| 2D, 70 | 1 observed | Effect unresolved [U-6351] |

**V 797–880,967–1050.** In the eight-word transform, words 2–4 hold
the first two signed components of each row low then high. The third
column comes from word 0 low and word 1 high then low. The last three
words are full translation components. In the 13-word form two packed
3×3 matrices are multiplied before translation, dropping 16 low product-sum
bits. The compact pointer's high byte encodes the block count minus one.
Model commands use their own framing. Two-word records terminate (08),
set a pointer including possible chaining (0C), or write registers (17
half, 19 full). Opcodes 25/28/30 here consume **14** words. An end marker,
a depleted block budget and a replaced pointer are separate events.

**Unknown [U-6350], [U-6351].** V allows immediate empty interrupt on
INT2 and emulates a short clear by filling the clip rectangle. No
instruction format for a Zeus 1 control store follows from the pointer
uploads. Do not turn a software revision, guessed clear or unconditional
ready bit into silicon behaviour.

### From vertex to pixel

**V 1062–1235,1237–1262,1271–1485,1494–1501.** Use this sequence for comparison.

1. The long quad has face normal in the low three header bytes, control
   in word 1, then four two-word vertices. Each has signed X/Y halves,
   signed low Z and unsigned U/V bytes above Z. The direct ten-word
   form starts vertices at word 1 and puts control at word 9.
2. Form wide signed matrix dot products plus translation. V adds 2¹⁴
   before discarding 15 fractional bits at their original scale.
   Rotate the signed face normal, reject a nonnegative dot with the first
   transformed point. Clip edges at Z=512 before division, carrying UV
   and intensity to intersections. Project by 512/Z about (200.5,128.5).
   The reference adjusts boundary coverage and includes both ends of
   axis-aligned solid rectangles. Exact subpixel and clipping rules need
   U-6353.
3. Words 10–13 could contain per-vertex signed 10-bit normals. V leaves
   their lighting inactive and starts intensity at FFFF. It interpolates
   an intensity channel, insufficient evidence for the Gouraud equation,
   light space, clamping or fog law [U-6352]. Distinguish face culling,
   lighting, vertex colour interpolation and distance fade in tests.
4. Interpolate Z and scaled UV across spans. Register 04 bits 5:4 and
   7:6 reduce U and V fractional shifts from eight independently.
   Control bit 24 selects texture setup, low 16 add to V, bits 19:18
   both set select solid, bit 16 enables index-zero transparency.
   Compare the high part of interpolated Z plus 7E offset, capped at
   7FFF. When 04 bit 11 is clear, accept nonnegative depth **≤** stored
   depth. Bit 9 independently enables depth writes. The screen-space
   solid operation also writes fixed depth 7FFF.
5. For a texture, sample four indices. The reference rejects a keyed
   nearest sample, ties toward lower coordinates, and substitutes that
   nearest index for other keyed taps before palette expansion and
   bilinear RGB filtering. Verify keyed edges and equal-Z writes together.
6. 4E low two bytes supply source and destination weights. V recognizes
   replace, intensity modulation, scaled source, additive, weighted sum
   and multiplicative modes by whole 5C values. In one additive mode
   scale source by its byte over 256, then add destination. Another also
   weights destination by twice its byte over 256. Clamp each channel to
   255 before keeping its upper five bits. Translucency, destination
   fetch, fog and Z effects need independent tests [U-6352], [U-6353].

## 4. Zeus II graphics delta

**B 877–895,1463–1507, Z 85–159,223–244,294–355,435–982,
H 153–192,244–335.** Retain DSP word addressing but replace the graphics
decoder. Every index now holds a full word. Wave 0 doubles to 1024 × 2048
blocks (16 MiB). The second store is represented as 1,048,576 colour
positions and the same number of depth positions. The reference keeps
each in a 32-bit host element. That allocation does not establish physical
SDRAM capacity. Z describes SGRAM operations on the frame side and B
mentions PSRAM configuration. Part type, row cycles, refresh and physical
packing are open [U-6373].

| Offset | Function |
|---|---|
| 00, 01, 07 | FIFO empty/full candidates bits 5/7, blank bit 2 and activity candidates mask 000C0070 in 01, ID-like read at 07. Z returns empty and suppresses most activity |
| 08, 10 | Command ingress, display enable/configuration bit 5 in 10 |
| 18, 19, 20 | FIFO and model counters in Z, indirect render write with index in top byte and 24-bit payload |
| 30–39 | CRT timing and display address, current line at 54 high |
| 40, 41, 48, 49, 4E | Wave operation, expanded address, data pair, trigger/step |
| 50, 51, 57, 58–5B, 5E | Frame operation, pair address, enables, data, trigger/packing/step |
| 60–63, 66, 68 | Translation group, coordinate and UV exponents |
| 6A–6C, 6F, 76–79 | Projection offsets and scale, possible light table control, clip/range candidates including near Z at 78 |

**Z 563–889,995–1046,1051–1195, H 252–335.** The low nibble of
4E/5E chooses the port write that triggers a transaction. Bit 6 advances
the address. Wave carries after 1024 columns, frame after 512 pairs.
Use bits 19:16 of 40/50 as the following provisional transfers.

- Wave operation 2 reads to 48/49 and 9 writes the pair. Operation 4
  expands RGB555 palette entries, 5 transfers control-store or table
  data. For these loads the low half plus one counts blocks, the top byte
  doubled gives the destination index. Test overlapping loads before
  consuming any geometry. Treat the light-table interpretation as tentative.
- Frame operation 1 can set fill state. 5E bit 5 distinguishes 24-bit
  colour plus 24-bit Z from 32-bit colour plus 16-bit Z. Operation 2 reads
  back a pair, 8 clears groups of 16 pixels and 9 repeats pair writes
  (low-half count plus one). Test 57 bits 0,2,4 as separate enables.
  The two formats select different second-colour lanes. Do not equate
  fill-state packing with direct readback or infer a completed write to
  both depth lanes [U-6373].
- Indirect indices 01/02 bound raster X/Y, 03/04 displace the render
  window, 05 selects a texture block, 06 constant colour, 09 palette
  source with 08 load control. 0C/0D hold candidate source/destination
  weights, 14/15 depth mode and floor, 40 pixel arithmetic. Keep these
  separate from direct registers of the same numbers.

### FIFO and uploaded programs

**Z 1201–1425,1428–1559, H 244–250.** Decode the top byte in the
current stream. Numbers in parentheses are total FIFO words.

| Operation | Comparison interpretation |
|---|---|
| 00/05 (2) | Register write, index bits 22:16. 00 targeting zero consumes one word |
| 07 (13), 08 (14) | Nine matrix entries then XYZ translation, 08 inserts an extra scalar ahead of the matrix |
| 10/15/16 (4) | Replace translation |
| 14/1C (3 or 4), 1B (4), 1D (2) | Fade/light group and possible depth bias, framing depends on mode |
| 17/23/24 (2) | Expanded model address in second word, inclusive last block index in low half of header |
| 25/31/32 (1) | Renderer drain candidates |
| 2D (2), 38 (variable), B7 (2) | Frame setup, mode-dependent data, interpolation factor |

**Z 622–744,1428–1559,1644–1755.** A list normally advances two words
per record. 21/22 change texture and scale, 31 waits, 35/36 write registers.
38 can describe a quad, a mesh vertex or a frame transfer. A7/AF replace
one of two retained triangle vertices. The eight-word mesh hypothesis adds
a B7-scaled delta to XYZ, uses 8.8 UV and emits on header bit 21. Other
programs consume 10, 12 or 14 words, with a large block-transfer case.
Z infers lengths and bias from title and upload location. **Unknown
[U-6371].** Recover the effect of the uploaded words. Moving identical
content and changing content in place are complementary tests. A location
lookup cannot substitute for a decoder.

### Geometry and raster

**Z 1568–1718,1758–1870,1879–2054, H 244–250,407–453.** Matrix
and translation packets here use TI single values. Z treats some direct
projection/clip registers as IEEE values. Preserve raw words and test
each port separately [U-6372]. The quad interpretation packs signed
16-bit XYZ by pairs and four 10-bit UV pairs across words 1,4,5.
For the comparison, scale coordinates by 2^(reg66−142) and UV by
2^(reg68−157), add texture high half to V. Apply matrix and translation,
clip at 78, project using a power of two from 6C and offsets 6A/6B,
then test winding. Z uses different denominator biases on the two games.
Treat bias, fade, lighting and fog as unverified. Interpolate U/Z, V/Z
and reciprocal Z to recover perspective-correct coordinates.

**Z 1816–1867,1926–2048, H 407–453.** Texture bits 3:2 select widths
32,64,128,256. Low two bits 0 give packed 4-bit indices with halved
byte pitch, 1 gives 8-bit 4×2 tiles, 2 selects 2×2 direct RGB555 or,
with bit 7, index/alpha byte pairs. Type 3 remains unresolved. Bits
11:10 both set select solid. The indexed comparison rejects a keyed tap
among four. Embedded alpha filters the weights as well as colours and
combines with the previous pixel at complementary weights out of 256.
Zero alpha suppresses the write. Register blend factors can reach 256.
Direct-colour depth writes and bypasses require U-6372.

**Z 1790–1797,1825–1837,1926–1951.** Test 12.12 depth against stored
depth with equality passing. Render index 14 bit 5 disables testing,
bit 12 suppresses Z writes, bits 11:10 can request far depth FFFFFF.
Otherwise Z applies a signed 24-bit floor from 15 then clips below zero.
Compare both ports after every operation. This differs from a fixed
Zeus 1 depth layout.

## 5. Display and interrupt timing

**M p. 52, I p. 5, E p. 10, G p. 4, B 259–293,1413–1427,1463–1479,
BH 130, H 27.** Midway specifies low resolution (MK4 says 16 kHz)
and medium resolution respectively. Derived from the 66,666,700 Hz
reference and **startup** totals:

| Generation | Dot clock | Total and initial visible | Horizontal | Field rate |
|---|---|---|---:|---:|
| Zeus 1 | reference / 8 | 529×278, 400×256 | 15.753 kHz | 56.665 Hz |
| Zeus II | reference / 4 | 666×438, 512×400 | 25.025 kHz | 57.135 Hz |

These give the 15/25 kHz classes. Treat 400×254 and 512×384 as **capture
hypotheses**. Neither an active-game crop nor a service screen proves
total lines or a fixed refresh. Save programmed values, pending changes
and beam position [U-6355], [U-6374].

**V 329–375,510–556,699–736, B 259–293.** C6 high and CA high give
total dots and lines. The reference takes C6 low through total minus three
inclusive horizontally and rows zero through C8 low. C8 high schedules
vertical sync independently of blanking. Finish the preceding scan segment
before a CC change. A line-256 comparison in software makes premature
INT0 observable. B emits a two-input-clock pulse. Actual pulse width,
latch edge and out-of-range behaviour need measurement.

**Z 48–78,223–244,294–351,435–471,525–560, H 252–269.** For Zeus II
compare horizontal extent 34 low minus 33 high and vertical extent 35
low plus one. Totals come from 34 high and 37 low. 32 supplies horizontal
sync candidates. 35 high and 36 low delimit vertical sync. 38 moves
scanout. 39 high contains line-length information, low bytes possible
FIFO thresholds. Z doubles dimensions when its 12-bit length field is
at least 256 and quadruples rate in that mode. Its programmed dot rate
before scaling is 1.5 times the reference divided by one plus 31 bits
23:16. Separate the programmed and startup cases. The modeled INT2
delay of 20 µs following FIFO writes is explicitly uncertain [U-6374].

## 6. DCS and DCS2

**D 12–75,273–290,349–386,755–858,2454–2482,2549–2603,
K 100,221–226,475–497,721–723, B 1429–1452,1480–1499.**
Separate the native serial stream, the host bridge and cabinet audio.

| Population | PM and external memory | Host contract |
|---|---|---|
| KI 1/2, ADSP-2105, 10 MHz | 1K internal program words and 2K shared external words with aliases. DM 2000–2FFF bank, 3000–33FF selector, 3400–37FF latch | Host stages data then strobes bit 1 rising, reset via bit 0, input-empty indication. DSP read auto-acknowledges. Mono |
| Zeus 1/II, ADSP-2104, 16 MHz | 512 internal program words, external SRAM and SDRC ROM paging | I/O ASIC, explicit acknowledgements, two serial channels |
| Seattle comparison, ADSP-2115, 16 MHz | 1K internal program words, separate boot storage and 2 MiB data RAM | DCS2 latch family. Qualify RAM transfers separately |

**D 349–386,476–524,543–599,797–858,954–1044, A 343–352.** On
DCS2 reset clear paging controls, interrupts, autobuffer activity and
both full flags. Boot from low bytes of successive 16-bit words in a
4096-word page. A group of four bytes supplies the first three in
most-significant-first order for one 24-bit PM instruction. Byte 3
of the stream gives an eight-instruction group count minus one.
Validate bounds against the fitted PM. The ROM configuration uses the
extended page selector, the RAM configuration its boot ROM selector.
Distinguish a software reboot from resetting the entire sound board.

**D 174–240,349–386,954–1044,1054–1171,1456–1669,1866–1949.**
DM words are 16 bits.

| DM words | Function |
|---|---|
| 0400 | Read command. Write acknowledges it and releases IRQ2 |
| 0401–0403 | Write reply, read/write output control, read status (bit 7 command full, 6 reply empty, 5:3 FIFO) |
| 0404–0407 | FIFO input view, host feed on Zeus remains unconfirmed |
| 0480–0483 | SDRC mapping, RAM control, page selector and mode-dependent control/status |
| 0800–37FF | External data SRAM windows under SDRC control. External PM can span 0800–3FFF |
| 3800–39FF | Internal data RAM in the comparison |
| 3FE0–3FFF | Control registers including SPORT, timer at 3FFB–3FFD and system at 3FFF |

**D 222–240,954–1034,1103–1136.** 0480 bit 11 enables SRAM,
bit 12 changes the lower windows (0800 disappears and 1800 selects
alternate storage, 2800 remains). With bit 5 set the low two bits
select a data ROM window at 0000, 3000, 3400 or disabled. Use 1024
words at zero or with bit 4 set, otherwise 4096. 0482 low 13 bits
select the ROM page. The RAM variant uses a different 11-bit data
page and 0481 mapping. Preserve overlays and physical aliases. The
reference's modulo addressing is no proof of unused page wiring [U-6360].

**J 660–678,760–822,905–941,1055–1082,1189–1220, D 1456–1658.**
At host base 990000, +8 bit 0 low resets the DSP and bit 2 low requests
FIFO reset. Write +9 to fill the command latch and assert DSP IRQ2.
Read +A for command empty (7), reply full (6), FIFO empty/half/full
(3/4/5) and return control high byte. DSP writes 0401 to post a reply.
Read +B for data, write +B to acknowledge. A read alone need not release
either side. Poll both flags while stopped between read and ACK. Preserve
overrun and coincident reset questions [U-6360].

**D 201–217,1693–1789,1866–1949,1960–2094.** Sound DMA here means
SPORT1 autobuffering. System bit 11 and 3FEF bit 1 enable transmission.
3FEF bits 11:9 select I and L and bits 8:7 select M within the same
address generator. Advance signed 16-bit DM samples with the modifier,
wrap by the circular length and test IRQ1 on wrap. With 3FF2 bit 14 set,
serial clock is DSP clock divided by twice (3FF1 + 1). Divide again by
16 and channel count for frame rate. At 16 MHz stereo, divider 7 gives
31,250 frames/s. External 31,250 and buffer alignment in D remain leads.
Keep sample phase, pending serial bits, timer and DAG state across cuts.

**B 1430–1435,1480–1486, M pp. 45,51–52, I p. 5, E p. 10, G p. 4.**
B routes serial channels to opposite speaker indices. MK4's service text
describes mono with separate amplifiers and its JAMMA chart shows one
speaker pair. The Invasion conversion specifies mono. Exotica specifies
stereo, Grid two upper channels and a lower woofer. Preserve two native
channels to the board boundary and verify each harness before claiming
a mix or a third DSP channel [U-6361].

## 7. Cabinet, security and retained state

### Midway I/O ASIC

**J 660–678,735–822,841–859,1009–1099,1134–1165,1189–1244,
B 1437–1461,1490–1530.** At 990000 the standard register order is
linear here. MK4 begins enabled in the reference. Before enable, port
zero has a ready/identity indication instead of switch data. The reference
observes an enabling write to that port. Preserve this phase [U-6362].

| Index | Purpose |
|---|---|
| 0–3 | DIP pair, system switches, two groups of panel inputs |
| 4–7 | UART control, transmit, receive/status and coin indication |
| 8–B | DCS control, command, status and reply/ACK (§6) |
| C/D | PIC request and data/ready response |
| E/F | Interrupt causes and enables. Control bit 0 gates enabled causes, including UART and latch transitions. The Zeus CPU route remains unconfirmed |

**M pp. 13,17–18,41,45,54, B 957–1056.** MK4 has two eight-way
sticks. On the JAMMA component side, pins 16/17 take coin/start,
18–21 up/down/left/right, 22–24 high punch/block/high kick. P2 uses
T/U, V–Y and Z/a/b. Low punch, low kick and run need the additional
harness. Keep off-connector inputs distinct from unused JAMMA positions.

**B 1012–1056.** Use active-low panel closures. In port 2 each player
takes a byte, P1 low. Directions are bits 0–3 in the order above,
high punch/block/high kick 4–6. Port 3 has low punch/low kick/run in
0–2 for P1 and 4–6 for P2. In port 1, coin 1/2 use 0/1, starts 2/5,
slam 3, test 4, service credit 6, coin 3/4 bits 7/8, volume down/up
11/12, door 13 and bill 15. Test is distinct from a credited service input.

**M p. 17 (printed 1-12), B 957–1010.** On physical SW1 switches
1/2 control fatalities/blood. On SW2 switch 1 selects DIP pricing
when off and CMOS when on, 2–4 choose tariff including free play,
5–6 country, 8 test. B associates the pricing bank with the low byte
and violence options with bits 8/9. Its defaults expose both options
while the manual marks both off. Verify physical polarity in switch
test [U-6364]. Store raw closures separately from decoded options.

**M pp. 18,41, I pp. 30,33,47, G p. 23, B 1454–1461,1522–1530,
1540–1551,1612–1615,1725–1729,1941–1945, J 418–629,1092–1094,
1222–1235.** PIC16C57 inventory and a working electrical connection
are different evidence. The comparison uses a serial service model.
C transfers a low nibble with bit 4 as strobe. D returns a byte and
ready indication at bit 8. Observable requests include advancing a
buffered byte (0), identity (1), clock read/write (3/4), and byte-addressed
retained writes/reads (5/6). The comparison buffers 16 identity bytes,
uses low nibble first for addresses and writes, and exchanges seven BCD
clock fields in seconds, minutes, hours, weekday, day, month, year order.
It models both elapsed-time and poll-count expiry. Neither host local
time nor manufactured identity data belongs in Exact [U-6362], [U-6383].

**B 238–248,302–358,463–562,855–895, R 50–55,119–131,286–351,
384–397.** Arm a single 9F window write via 9F8000 while board control
+2 is enabled. The comparison consumes the arm even on a failed attempt.
Reads return the useful byte with upper bits high. Zeus II ZPRAM uses
the level enable alone. Keep each store and the PIC's 256-byte logical
space distinct. In the M48T35, 7FF8 is control, then BCD seconds through
year at 7FF9–7FFF. Control bit 6 freezes the read view, bit 7 permits
setting time, seconds bit 7 stops the oscillator. Test second rollover
during a frozen read and release of a staged write. The relationship
between this clock and the PIC service is unknown [U-6383].

**I p. 39, B 477–480,530–533,864,890.** The cabinet audits watchdog
resets. The reference ignores writes at 9E0000. Neither timeout nor
domains reset can be deduced from that handler [U-6363].

### Other panels, expansion and link

- **Invasion [I pp. 5,28–30, B 767–844,870–875,1090–1098,1142–1157].**
  At 9C0000 bits 0/1 appear to enable pending gun causes on INT3,
  2/3 clear them and falling edges arm new beam windows. Read trigger
  bits 8/9 and active-low detector bits 12/13 separately. The comparison
  revisits successive lines and treats horizontal extremes as offscreen.
  Check mirror DIP, darkness, reload and persistence with U-6365.
- **Exotica [E pp. 10,24, L p. 2, B 578–623,702–719,743–757,
  897–903,1192–1213,1242–1286].** 9C0000–0F exposes repeating groups
  of four channels, unused, second pedal, first pedal, steering. Writes
  precede conversion reads. Use wheel centre and calibrated extremes.
  8D000A selects keypad rows reported on port 3. 9B0004–07 addresses
  lamps, digit data and selection. Keep gear contacts, seat and feedback
  polarity switches and output commands separate [U-6381].
- **Grid [G pp. 4–7, B 695–699,721–733,905–909,1356–1396].**
  Port 3 combines two seven-position axis codes (Y high). Port 2 has
  trigger, fire and action. Trackball Y then X appear at 8C0000/1.
  9B0000–04 selects keypad nibbles by pairs of offsets. Test simultaneous
  stick, ball and keypad without converting ball motion to position
  [U-6382].
- **Link [E pp. 4,10,24, L pp. 1–3, G pp. 4–7, B 369–448,627–637,
  883–891,1501–1507, F 60–99,132–175,181–270].** Midway's amendment
  supersedes the Exotica Ethernet instructions. Connect the factory
  FireWire cable between neighbours and power-cycle after enabling.
  Qualify up to four driving cabinets with master present and distinct
  IDs. Grid documents up to six. B pairs TSB12LV01A with IBM21S851.
  At 8A0000 the model dispatches offsets 00/04/08 version/node/control,
  0C write-one-clear causes, 10 mask, 14 cycle timer, 1C FIFO control,
  24 PHY, 30/34/3C transmit and receive status. Preserve these as
  **mapped offsets**, verify lane spacing before generalizing the chip
  bus. 9D0001 bit 9 gates the link cause onto INT3. A ready indication
  cannot establish peer traffic, bus reset sequence or arbitration [U-6380].
- **Disk question [E pp. 8,47,75, G pp. 3,23, B 369–448,877–895,
  1717–1746,1935–1958].** 9D0000 carries version and candidate graphics
  and I/O resets. +3/+4/+5 suggest wait, IDE and PSRAM configuration.
  The manuals include hard-drive handling cautions. The maps and set
  inventories instead show fixed and banked ROM with no ATA task file
  or required disk for these sets. Treat HDD attachment as unverified
  [U-6375]. Request no CHD for the documented populations.

## 8. Behaviour and quirks

1. **Zero is unusual.** All-zero single bits mean +1. Preserve the
   exponent even across integer edits of Rn [T pp. 3-3,5-8].
2. **The two short formats disagree.** External 0180 represents −4,
   whereas an immediate 0180 has exponent zero and positive sign
   [T pp. 5-5–5-7,10-6].
3. **Delay slots consume instructions.** Even an untaken delayed branch
   inhibits interrupt service for the three successors [T p. 7-9].
4. **Halfword order matters.** Staging E1 before E0 can change a whole
   FIFO word. Reversing them may issue stale high bits [V 510–530,733–736].
5. **Command context matters.** 17 is a register write in Zeus 1 FIFO
   and a model call in Zeus II FIFO. A list has its own decoder
   [V 773–786,1008–1042, Z 1343–1351,1485–1542].
6. **A flip changes the read source.** Keep colour, depth and both
   bases. A presentation swap alone cannot reproduce a B4 read or
   partial scanout [V 329–335,649–697, Z 550–558, H 252–323].
7. **Blanking and sync are separate.** A blank flag and INT0 need not
   change together [B 259–287, V 368–373, Z 48–71,315–332].
8. **ACK is directional.** The DSP consumes a command and the host
   consumes a reply independently [D 1474–1658, J 1072–1082,1210–1220].
9. **One write arm is consumable.** A second write can fail with the
   board enable still set. ZPRAM has a different rule [B 302–358].
10. **Cabinet switches can require cold start.** Exotica link enable
    needs a power cycle even if switch test sees the new bit [L p. 3].

## 9. Known unknowns

Each entry records the evidence, a discriminating measurement and the
interim boundary. The remaining numbers in the [range](../../unknowns/RANGES.md)
are free within their component.

- [U-6340](../../unknowns/U-6340-zeus-reset.md) — C32 reset mapping
- [U-6341](../../unknowns/U-6341-zeus-dma.md) — C32 DMA priority and terminal count
- [U-6342](../../unknowns/U-6342-zeus-tclk.md) — External timer inputs
- [U-6343](../../unknowns/U-6343-zeus-waits.md) — C32 external bus timing
- [U-6344](../../unknowns/U-6344-zeus-silicon.md) — C32 silicon revision
- [U-6350](../../unknowns/U-6350-zeus-fifo.md) — Zeus 1 FIFO and INT2
- [U-6351](../../unknowns/U-6351-zeus-framing.md) — Zeus 1 command modes
- [U-6352](../../unknowns/U-6352-zeus-light.md) — Zeus 1 lighting and fog
- [U-6353](../../unknowns/U-6353-zeus-coverage.md) — Zeus 1 edge and blend rules
- [U-6354](../../unknowns/U-6354-zeus-wave.md) — Zeus 1 wave addressing
- [U-6355](../../unknowns/U-6355-zeus-scan.md) — Zeus 1 scanout and sync
- [U-6360](../../unknowns/U-6360-zeus-sdrc.md) — DCS2 mapping and latch edges
- [U-6361](../../unknowns/U-6361-zeus-audio.md) — DCS2 SPORT and cabinet routing
- [U-6362](../../unknowns/U-6362-zeus-pic.md) — PIC and I/O ASIC handshake
- [U-6363](../../unknowns/U-6363-zeus-watchdog.md) — Watchdog and reset causes
- [U-6364](../../unknowns/U-6364-zeus-dips.md) — MK4 physical switch polarity
- [U-6365](../../unknowns/U-6365-zeus-guns.md) — Invasion optical detection
- [U-6370](../../unknowns/U-6370-zeus-banks.md) — Zeus II ROM decode
- [U-6371](../../unknowns/U-6371-zeus-microcode.md) — Zeus II uploaded programs
- [U-6372](../../unknowns/U-6372-zeus-raster.md) — Zeus II projection and pixels
- [U-6373](../../unknowns/U-6373-zeus-memory.md) — Zeus II synchronous graphics memory
- [U-6374](../../unknowns/U-6374-zeus-timing.md) — Zeus II CRT and FIFO timing
- [U-6375](../../unknowns/U-6375-zeus-ide.md) — Zeus II auxiliary storage
- [U-6380](../../unknowns/U-6380-zeus-link.md) — Zeus II IEEE 1394 transactions
- [U-6381](../../unknowns/U-6381-zeus-driving.md) — Exotica ADC and feedback
- [U-6382](../../unknowns/U-6382-zeus-trackball.md) — Grid relative inputs
- [U-6383](../../unknowns/U-6383-zeus-rtc.md) — Timekeeper and PIC time

## References

**Official manuals.** T uses printed chapter-page numbers. Cabinet
references use PDF indices so the unnumbered plates and amendment can
be located. The linked copies contain the manufacturers' own publications.

- T — Texas Instruments, [TMS320C3x User’s Guide, SPRU031F, March 2004](https://www.ti.com/lit/pdf/spru031f).
  Especially chapters 3–8, 10–13 and Appendix A. Use the C32-specific
  figures and opcode sheets where the family summaries differ.
- M — Midway, [Mortal Kombat 4, dedicated 25-inch, 16-40061-101 final, September 1997](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Mortal_Kombat_4_25in_Dedicated_(16-40061-101_Final_Sep_1997).pdf).
- I — Midway, [Invasion: The Abductors, conversion kit, 16-44068-101](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Invasion_The_Abductors_(44068-101_Oct_1999).pdf).
- E — Midway, [Cruis'n Exotica, 27-inch, 16-40072-101, January 2000](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Cruisn%20Exotica%2027in.pdf).
- L — Midway, [Cruis'n Exotica, linking amendment 16-11091 and notice 16-11137, January–February 2000](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Cruisn%20Exotica%20Linking%20Amendment.pdf).
- G — Midway, [The Grid, 25-inch, 16-40091-101, October 2000](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/The%20Grid%2025in.pdf).

**Single-source comparison.** MAME contributors, revision
`163c0f30944484b8689670514e2d4e06ffbf1f40`. Paths relative to `src/`.
Line ranges below identify the surveyed areas. The inline labels narrow
each claim to its supporting passages. Shared sources count as one voice.

- B — [mame/williams/midzeus.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/williams/midzeus.cpp)
  `midzeus.cpp:82–104,238–448,463–909,957–1403,1413–1530,1540–2034`.
- BH — [mame/williams/midzeus.h](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/williams/midzeus.h)
  `midzeus.h:130`.
- V — [mame/williams/midzeus_v.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/williams/midzeus_v.cpp)
  `midzeus_v.cpp:53–223,237–266,329–495,510–1050,1062–1501`.
- Z — [devices/video/zeus2.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/video/zeus2.cpp)
  `zeus2.cpp:48–159,223–355,435–1195,1201–1559,1568–2054`.
- H — [devices/video/zeus2.h](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/video/zeus2.h)
  `zeus2.h:27,153–192,244–335,407–453`.
- C — [devices/cpu/tms320c3x/tms320c3x.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/tms320c3x/tms320c3x.cpp)
  `tms320c3x.cpp:457,612–625,950–1027`.
- O — [devices/cpu/tms320c3x/320c3x_ops.ipp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/tms320c3x/320c3x_ops.ipp)
  `320c3x_ops.ipp:5557–5650`.
- D — [mame/shared/dcs.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/shared/dcs.cpp)
  `dcs.cpp:12–75,174–240,273–290,349–386,476–599,755–858,954–1171,1456–1789,1866–2094,2454–2482,2549–2603`.
- A — [devices/cpu/adsp2100/adsp2100.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/adsp2100/adsp2100.cpp)
  `adsp2100.cpp:343–352`.
- K — [mame/rare/kinst.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/rare/kinst.cpp)
  `kinst.cpp:100–126,221–226,475–497,721–723`.
- J — [mame/williams/midwayic.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/williams/midwayic.cpp)
  `midwayic.cpp:418–629,660–859,905–941,1009–1244`.
- R — [devices/machine/timekpr.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/machine/timekpr.cpp)
  `timekpr.cpp:50–55,119–131,286–351,384–397`.
- F — [devices/machine/tsb12lv01a.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/machine/tsb12lv01a.cpp)
  `tsb12lv01a.cpp:60–99,132–175,181–270`.

[U-6340]: ../../unknowns/U-6340-zeus-reset.md
[U-6341]: ../../unknowns/U-6341-zeus-dma.md
[U-6342]: ../../unknowns/U-6342-zeus-tclk.md
[U-6343]: ../../unknowns/U-6343-zeus-waits.md
[U-6344]: ../../unknowns/U-6344-zeus-silicon.md
[U-6350]: ../../unknowns/U-6350-zeus-fifo.md
[U-6351]: ../../unknowns/U-6351-zeus-framing.md
[U-6352]: ../../unknowns/U-6352-zeus-light.md
[U-6353]: ../../unknowns/U-6353-zeus-coverage.md
[U-6354]: ../../unknowns/U-6354-zeus-wave.md
[U-6355]: ../../unknowns/U-6355-zeus-scan.md
[U-6360]: ../../unknowns/U-6360-zeus-sdrc.md
[U-6361]: ../../unknowns/U-6361-zeus-audio.md
[U-6362]: ../../unknowns/U-6362-zeus-pic.md
[U-6363]: ../../unknowns/U-6363-zeus-watchdog.md
[U-6364]: ../../unknowns/U-6364-zeus-dips.md
[U-6365]: ../../unknowns/U-6365-zeus-guns.md
[U-6370]: ../../unknowns/U-6370-zeus-banks.md
[U-6371]: ../../unknowns/U-6371-zeus-microcode.md
[U-6372]: ../../unknowns/U-6372-zeus-raster.md
[U-6373]: ../../unknowns/U-6373-zeus-memory.md
[U-6374]: ../../unknowns/U-6374-zeus-timing.md
[U-6375]: ../../unknowns/U-6375-zeus-ide.md
[U-6380]: ../../unknowns/U-6380-zeus-link.md
[U-6381]: ../../unknowns/U-6381-zeus-driving.md
[U-6382]: ../../unknowns/U-6382-zeus-trackball.md
[U-6383]: ../../unknowns/U-6383-zeus-rtc.md
