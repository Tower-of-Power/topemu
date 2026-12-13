<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — MD/SVP: SSP1601 and cartridge gate array

- System / chip — `md` / Sega Virtua Processor (SVP), Samsung SSP1601 core
  and cartridge interface.
- Status — draft, S45 / E2.10 (prior discussion).
- Research — Codex, 2026-11-30. Review — opus-5.5 (R45), 2026-11-30,
  review record.
  Implementation — unassigned, separate
  [clean-room stage](../../process/CLEAN-ROOM.md).
- Scope — M2, including the sole official SVP title, *Virtua Racing*.
  Owner decision Q6, N §1.

## Claims, citations and confidence

References below use the keys in this table. A confidence label in a table
heading or paragraph applies to its rows or statements unless overridden.
Implementation citations describe the named model. Agreement among PicoDrive,
MAME's SVP board and Genesis Plus GX often traces to the same research and does
not count as independent corroboration on its own.

| Key | Reference |
| --- | --- |
| S | [Samsung SSP1601 DSP Core Datasheet](https://notaz.gp2x.de/docs/SSP1601.pdf), pp. 1–5, `official`. |
| T | Tasco Deluxe, *SVP Reference Guide* and *SVP Register Guide*, **final revision 2008-02-06**, reverse-engineered from US *Virtua Racing* code, `single-source`. [notaz's SVP page](https://notaz.gp2x.de/svp.php) links these final guides at their original host, which is offline. Archived copies: [register guide](http://web.archive.org/web/20090402221740/http://www.sharemation.com:80/TascoDLX/SVP%20Register%20Guide%202008.02.06.txt), [reference guide](http://web.archive.org/web/20090402221733/http://www.sharemation.com:80/TascoDLX/SVP%20Reference%20Guide%202008.02.06.txt). RG refers to the register guide, with final-revision section numbers. T2007 is the superseded [2007-02-11 register guide](http://web.archive.org/web/20080209112856/http://www.sharemation.com:80/TascoDLX/SVP%20Register%20Guide%202007.02.11.txt), cited only for history. |
| N | [notaz, SVP documentation](https://notaz.gp2x.de/docs/svpdoc.txt), rev. 2014, `single-source` unless independently corroborated. |
| HT | [svpdev timing experiments](https://github.com/jdesiloniz/svpdev/wiki/Timings), `hw-measured` for the reported scope and throughput experiments. |
| HE | [svpdev external-register experiments](https://github.com/jdesiloniz/svpdev/wiki/External-registers-behaviour), `hw-measured` for stated experiments. |
| HF | [svpdev flag experiments](https://github.com/jdesiloniz/svpdev/wiki/Condition-flags), `hw-measured` for tested cases. |
| HB, HI | [svpdev internal-ROM behaviour](https://github.com/jdesiloniz/svpdev/wiki/Internal-ROM) and [interrupt experiments](https://github.com/jdesiloniz/svpdev/wiki/Interrupts). HB's final vector list, boot analysis and HI's observations are `hw-measured`. |
| HP | [svpdev board wiring](https://github.com/jdesiloniz/svpdev/wiki/Virtua-Racing-catridge-pinouts-and-layout) and [die analysis](https://github.com/jdesiloniz/svpdev/wiki/SVP-decap-and-details), `hw-measured` for observed wiring and die, `single-source` for inferred function. The pin table shows the SVP driving cartridge /DTACK (pin 28 to B20) and receiving A1–A23, /AS, /ASEL, /CE0, /CAS0, /LWR, /VRES, HSYNC and an inverted, delayed 68000 clock (B19). No /UWR input is listed. |
| AS | ref: svpdev@043ea7211d2dc416eaf6d826b448f06802f8158a:`tools/ssp16asm/src/assembler/instructions.rs`:275–975 (encoders) and 992–1915 (encoding tests), and `tools/ssp16asm/src/asm/operators.rs`:111–149. Assembler evidence, `single-source`. |
| A | ref: ares@1875ec6ec4942e162b1ac84ed482dc8d960ed69f. DSP files under `ares/component/processor/ssp1601/`, board `ares/md/cartridge/board/svp.cpp`. |
| P | ref: PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60. DSP and board files under `pico/carthw/svp/`, selection `pico/carthw.cfg`. |
| M | ref: MAME@812ca3447c89fea656da0767368123609b712b0d. DSP and disassembler `src/devices/cpu/ssp1601/ssp1601.cpp` and `ssp1601d.cpp`, board `src/devices/bus/megadrive/svp.cpp`. |
| G | ref: Genesis Plus GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0. DSP and board files under `core/cart_hw/svp/`, detection in `core/cart_hw/md_cart.c`, DMA in `core/vdp_ctrl.c`. |
| J | ref: jgenesis@c00da91eaf406d7bef8775a498646b2e2db51d6c. Board `backend/genesis-components/src/svp.rs`, decoder `backend/genesis-components/src/svp/ssp1601.rs`. |
| F | ref: MegaDrive_MiSTer@1b3f21f4dc958a3e133c40e1828ba531b87a56f9. `rtl/SVP/SSP160x.vhd` and `rtl/SVP/SVP.vhd`. FPGA model, `single-source` where it differs. |
| SM | [SpritesMind SVP research](https://gendev.spritesmind.net/forum/viewtopic.php?t=2570) (game command protocol and DRAM handshake words) and [notaz's SVP /DTACK discussion](https://gendev.spritesmind.net/forum/viewtopic.php?p=35460) (routing /DTACK through a 32X adapter makes *Virtua Racing* run), `single-source`. The DMA latency remark in the second thread only cites N, so it is not independent evidence. |

## Behaviour

### Address units and cartridge composition

An SSP address counts 16-bit words. Host addresses count bytes, high byte at
the even address. The program port uses a 16-bit address. The gate-array
external port uses a separate 21-bit word address. Internal data RAM has two
independent 256-word banks. IRAM is a separate 1,024-word program store.
The cartridge has 128 KiB shared DRAM and 2 MiB game ROM in the retail
profile. S pp. 1–3 `official` for DSP resources, N §§1–3 and HP
`hw-measured` for cartridge capacities.

Select the SVP cartridge board from media configuration. For a loose image,
the `SV` header marker is an available autodetection convention (G
`md_cart.c`:469–476, `single-source` for loader policy). A physical SVP
board exists before that header is checked. Emulated board selection and the
DSP boot check are independent operations. HB boot analysis `hw-measured`.
See [detection divergences](#divergences).

### Programmer's model

`LD destination, source` reads the source, including side effects, before
writing the destination. Registers other than A and P use a 16-bit transfer
unless the pointer table gives a narrower width. LD has no implicit ALU flag
update. An explicit ST write sets writable status fields. N §§2.1–2.4 and A
`instructions.cpp`:22–101, `registers.cpp`:1–46, F `SSP160x.vhd`:437–479
(`consensus` for normal transfers).

| Selector | Register | Access and state | Evidence |
| --- | --- | --- | --- |
| 0 | `-` | Reads `$FFFF`, discards writes. An external-port register transfer with `-` identifies a blind access. `LD -,-` is NOP. | T RG A.01, N §§2.1.1, 2.2, 2.4.2, A `registers.cpp`:1–25, F `SSP160x.vhd`:725–734, `consensus` |
| 1, 2 | X, Y | 16-bit read/write multiplier operands, interpreted as signed for the product. | 16 × 16 multiplier: S p. 1 `official` (S does not state signedness). Signed operands: N §§2.1.2–3, 2.1.8, A `registers.cpp`:44–46, `consensus` |
| 3 | A (AH) | 32-bit accumulator. Ordinary reads/writes select bits 31:16. Preserve bits 15:0 on ordinary writes. `LD A,P` copies all 32 bits. ALU source A supplies all 32 bits. | N §§2.1.4, 2.4.1–2, T RG A.03, A `instructions.cpp`:22–31,173–178, F `SSP160x.vhd`:358–368,448–456, `consensus` |
| 4 | ST | Status and control, below. | S p. 1 `official`, HF |
| 5 | STACK | Six 16-bit frames. Write pushes, read pops, CALL pushes the following PC on success, RET pops into PC. | S pp. 1–2 `official`, N §§2.1.6, 2.4.3 |
| 6 | PC | 16-bit word address. Fetch advances PC modulo 65,536. A write redirects execution. Ordinary PC read returns the advanced PC in A and M, `consensus` as a model, silicon validation open. | N §2.1.7, A `memory.cpp`:1–3 and `registers.cpp`:8–10, M `ssp1601.cpp`:278–288 |
| 7 | P | Signed X × signed Y, modulo 2³², with a one-bit left shift when MACS = 0. ALU and LD A,P consume 32 bits, ordinary reads consume its high word. Treat writes as discarded in the documented model. | S p. 1 `official` for multiplier, HF for shift effect `hw-measured`, N §2.1.8 and A `registers.cpp`:8–18,23–46 for transfer widths/write behaviour `single-source` |
| 8–E | EXT0–6 | Board-defined 16-bit ports. See [gate array](#gate-array-ports-and-programmable-access). | S pp. 1–3 `official` for EXT bus, N §2.2 and HE for SVP |
| F | AL / EXT7 | A[15:0] read/write. A read also strobes EXT7. Blind read is used to terminate/reset PMC sequencing, with a possible custom displacement side effect. | N §§2.2.8, A `registers.cpp`:18,40 and board 287–291, T RG X.03, `consensus` for AL transfer/read strobe, custom displacement `single-source` |

For valid stack depths, the top is the most recently pushed live frame.
The ares and MAME models begin at depth zero, wrap a push at depth six to
slot zero and wrap an empty pop to slot five. Hardware overflow/underflow
and reset retention are open (ISA edges below). A `registers.cpp`:1–10,
23–31, M `ssp1601.cpp`:258–276, `single-source` as hardware evidence.

| ST bit(s) | Name | Behaviour and confidence |
| --- | --- | --- |
| 2:0 | RPL | For modulo pointer updates, use a window of 2^RPL words within each bank. Zero selects plain 8-bit wrap. N §§2.1.5, 2.3, T RG B.02 (worked wrap examples), A `memory.cpp`:9–25, F `SSP160x.vhd`:620–659, `consensus`. HF's text conflicts: it says RPL `011` adds or subtracts 8, a step of 2^RPL, not a window. HF gives no test for this. Retail code runs correctly under the window model, so keep it and record HF's reading in [U-0190](../../unknowns/U-0190-md-svp-isa-edge-cases.md). |
| 4:3 | RB | HF reports an extension of r3/r7 short addressing to 16 selectable words. Its example (modifier 2, RB 3, offset binary 1100) does not establish a consistent bit permutation. The modifier-only table below applies at RB = 0. The mapping at nonzero RB remains `unknown` (ISA edges). N §2.1.5, HF, A `memory.cpp`:9–12,28–34. |
| 5, 6 | ST5 / ST6 | User outputs, also UP0/UP1. They drive board port selection. T RG A.04/A.08/A.09 and F `SVP.vhd`:313–339,375–377 give a per-pair split: ST5 for EXT0/EXT1, ST6 for EXT2/EXT3. A/P/M use either bit for all four. HE found ST6 alone did not switch "the" tested registers to external memory, without naming them. Retail software only writes `$0020` or `$0060`. S pp. 1,3 `official` for the pins, HE `hw-measured` where tested, mapping `single-source`. See [gate array](#gate-array-ports-and-programmable-access) and [U-0192](../../unknowns/U-0192-md-svp-ext-port-matrix-pm-cursor.md). |
| 7 | IE | Global interrupt enable, written by ST or MOD F. ST read reports zero in the hardware experiment. Accepted interrupt clears IE. HF, HI `hw-measured`. |
| 8 | OP | Overflow protection. With OP set, the overflowing add HF reports does not change the visible high word, and OV still sets. HF's example starts at `$7FFF`, the saturation value, so it cannot tell saturation from a suppressed update. HF says the operation "won't have effect". The two readings differ in AL: suppression keeps the old low word, saturation to `$7FFFFFFF` (A) sets it to `$FFFF`. Saturation versus suppression, negative overflow, and coverage by opcode all need measurement ([U-0191](../../unknowns/U-0191-md-svp-flag-condition-truth-tables.md)). HF `hw-measured` for the observed high word and OV only. |
| 9 | MACS | Zero selects doubling of signed product when consumed, one selects unshifted product. HF `hw-measured` for observed result use. |
| 10, 11 | USR0, USR1 | Input pins, also GPI0/1. USR0 readback alternated low/high in the experiment. USR1 was never observed high. Cause, initial phase and relation to conditional sampling are open. S p. 3 `official` for pins, HF `hw-measured` for observations. |
| 12 | L | Carry-related arithmetic flag. HF reports carry on upper-word addition across `$FFFF`. Edge equations, subtraction polarity and opcode coverage remain open. HF `hw-measured` for example. |
| 13 | Z | Set if the 32-bit result is zero. N §2.1.5, A `algorithms.cpp`:16–88 and F `SSP160x.vhd`:410–420, `consensus`. |
| 14 | OV | Signed overflow flag, including the tested protected add. HF `hw-measured`. |
| 15 | N | Result bit 31. N §2.1.5, HF and A `algorithms.cpp`:16–88, `consensus`. |

#### Data RAM and pointer operands

r0–r3 select RAM0, r4–r7 select RAM1. r0–r2 and r4–r6 store 8-bit offsets.
Direct loads to those pointers discard the high byte, and reads zero-extend.
r3 and r7 are short-address selectors under indirection, even in models that
let direct loads write them. Direct r3/r7 access is open (J returns zero
and discards writes, A permits storage). S p. 1 `official` for bank split,
N §2.3, J `ssp1601.rs`:612–642,666–708 and A `instructions.cpp`:81–101
for access and divergence.

| Modifier `mm` | r0–r2 / r4–r6, first indirection | r3 / r7, with RB = 0 |
| --- | --- | --- |
| 0 | Use current offset without change | Bank offset 0 |
| 1 | Use current offset, then +1 modulo 256 (`+!`) | Bank offset 1 |
| 2 | Use current offset, then −1 with RPL wrap (`-`) | Bank offset 2 |
| 3 | Use current offset, then +1 with RPL wrap (`+`) | Bank offset 3 |

With nonzero RPL, only the low RPL bits change, so pointer `$A7` with
RPL = 3 and `+` becomes `$A0` after the access. N §§2.3–2.4, J
`ssp1601.rs`:921–972, F `SSP160x.vhd`:620–659 (`consensus` for read
and normal short forms). A `memory.cpp`:28–39 uses plain wrap for stores,
while J/F use RPL for stores (`unknown` on silicon for that case).

The `mm` values are normative here, not the mnemonics. N and the svpdev
assembler write `mm` = 1 as `+!` (not affected by RPL) and `mm` = 3 as `+`
(RPL modulo). T's reference guide encodes `mm` = 1 as `++` and `mm` = 3 as
`+!`, which T describes as the modulo increment. T also calls r3/r7 "data
pointers" `dp`. So `+!` means opposite operations in N and T (T reference
guide, addressing-mode key).

`((ri))` first selects an internal data RAM cell, then reads one word
through the program port at the 16-bit address in that cell. Increment the
cell itself modulo 65,536. Use modifier 0 for ordinary pointers. For r3/r7
the modifier selects the cell as above. Nonzero modifiers for ordinary
pointers are unresolved: J applies the first-indirect update as well, A
returns zero, and N §2.3 suggests the combinations are invalid.
A `memory.cpp`:41–53, J `ssp1601.rs`:627–642, HT pipeline trace.
`Consensus` for the common forms, `unknown` for the other forms.

### Instruction encoding, effects and cost

Each row specifies the high byte of a 16-bit first word and the low-byte
fields. All numbers in encoding columns are hexadecimal unless written as
bit fields. Field `j` is bit 8 unless noted, and selects RAM bank. `pp`
selects the pointer within that bank. `d`/`s` are register selectors
above, `a` is a direct RAM offset, `i` is immediate and `0` denotes
the canonical zero bit or nibble. Other values in fixed fields and
unallocated encodings have no established silicon meaning. Decode them as
unresolved rather than inventing aliases or an illegal-instruction vector.
N §2.4, AS and A `instructions.cpp`:17–231 (`consensus` for canonical
shared forms, ISA edges for the rest).

Costs below are issue/fetch slots for homogeneous program storage, before
external-port contention. **H** means a class actually measured in HT's
ROM experiments or specified by S. **E** means model-based, with
`single-source` confidence for exact cycle counts. A 3-slot program-data
read includes the extra fetch described in [clocking](#clocking-and-bus-ordering).
P `ssp16.c`:1060–1244 and M `ssp1601.cpp`:599–779 are the count
oracles for E. Measured and inferred timings can differ when fetches cross
program regions or the destination is PC or EXT.

| High byte(s) | Low byte | Operation | Words | Slots |
| --- | --- | --- | ---: | --- |
| 00 | `dddd ssss` | LD d,s. `0000` is NOP, `0065` is RET. | 1 | 1 E, PC case below |
| 02–03 | `dddd mmpp` | LD d,(ri). | 1 | 1 E |
| 04–05 | `ssss mmpp` | LD (ri),s. | 1 | 1 E |
| 06–07 | `aaaaaaaa` | LD AH,RAMj[a]. | 1 | 1 E |
| 08 | `dddd 0000` | LDI d,next word. | 2 | 2 E |
| 0A–0B | `dddd mmpp` | LD d,((ri)). | 1 | 3 H for AH and external program-data read |
| 0C–0D | `0000 mmpp` | LDI (ri),next word. | 2 | 2 H |
| 0E–0F | `aaaaaaaa` | LD RAMj[a],AH. | 1 | 1 H |
| 12–13 | `dddd 00pp` | LD d,ri, zero-extended. | 1 | 1 E |
| 14–15 | `ssss 00pp` | LD ri,s, low byte only. | 1 | 1 E |
| 18–1F | `iiiiiiii` | LDI ri,imm8. Bits 10:8 select r0–r7. | 1 | 1 H |
| 37 | `nnqq mmpp` | MPYS, RAM1 pointer number 4+q, RAM0 pointer number p, modifiers `nn` and `mm`. | 1 | 1 E |
| 48–49 | `cccc 0000` | CALL cond,next word. On true, push PC after extension and replace PC with target. | 2 | 2 E, both paths |
| 4A | `dddd 0000` | LD d,program[AH]. AH itself supplies the word address. | 1 | 3 E |
| 4C–4D | `cccc 0000` | BRA cond,next word. Consume target word on either path. | 2 | 2 H, both paths |
| 90–91 | `cccc 0ooo` | MOD cond,op. On false, no accumulator or flag change. | 1 | 1 H for tested MOD |
| 94 | `0000 oooo` | MOD F,op, unconditional flag action below. AS, HF for tested actions. | 1 | 1 E |
| 97 | `nnqq mmpp` | MPYA, same operands as MPYS. | 1 | 1 H |
| B7 | `nnqq mmpp` | MLD, same operands as MPYS. | 1 | 1 E |

P and M count a PC write through LD as one slot extra, including RET
(M `ssp1601.cpp`:278–288, P `ssp16.c`:434–444,1060–1072). A assigns no
separate cost to writing PC (A `registers.cpp`:23–41). A decodes no
`MOD F` form: high bytes `94`/`95` fall through as no-ops in A
(`instructions.cpp`:17–231), so A is not an oracle for MOD F. Subopcodes
`36`, `96` and `B6` (the high byte with bit 8 cleared) have an
unverified MAC meaning. Coarse decoders accept them, J and AS use only the
bit-8-set forms. N §2.4.4, M `ssp1601d.cpp`:227–230,274–282,
J `ssp1601.rs`:200–226, AS 933–971 (`unknown`, ISA edges).

**ALU encoding.** Choose operation base from `20` SUB, `60` CMP,
`80` ADD, `A0` AND, `C0` OR, `E0` EOR. Add the high-byte offset
below. Result is A op source, with CMP using A − source for flags and
preserving A. A and P register operands use all 32 bits. All other
operands, including AL and zero-extended imm8, occupy bits 31:16 with
zero low bits. Arithmetic wraps at 32 bits for OP = 0. N §2.4.1, A
`instructions.cpp`:172–226 and F `SSP160x.vhd`:358–400
(`consensus`). Use the result for N/Z. No full hardware flag matrix is
known for L/OV, OP or MAC overflow.

| High-byte addition | Low byte | Source | Words | Slots |
| --- | --- | --- | ---: | --- |
| 00 | `0000 ssss` | Register s. | 1 | 1 E |
| 02 + j | `0000 mmpp` | RAMj selected by (ri). | 1 | 1 H for measured pointer ALU form |
| 06 + j | `aaaaaaaa` | RAMj[a]. | 1 | 1 E |
| 08 | `00000000` | Next program word. | 2 | 2 E |
| 0A + j | `0000 mmpp` | Program word via ((ri)). | 1 | 3 H for external program-data read |
| 12 + j | `000000pp` | Zero-extended pointer register. | 1 | 1 E |
| 18 | `iiiiiiii` | Zero-extended immediate byte. | 1 | 1 E |

**MAC order.** MPYA and MPYS combine the incoming accumulator with the
product from the **previous** X and Y values. MLD clears A and sets Z
and clears N. All three then load X from the selected RAM0 word and Y
from RAM1, applying both pointer modifiers once. The next instruction sees
the new product. Pipelined multiply is `official` (S p. 1). This ordering
and N/Z behaviour are `consensus` (N §2.4.4, A `instructions.cpp`:140–169,
F `SSP160x.vhd`:393–421,469–472). A also clears L and OV for MLD, F
clears them for all MAC forms. Silicon flag coverage is open.

**Conditions.** For CALL, BRA and MOD, bit 8 is expected value F and
bits 7:4 form the selector. Source HF (`hw-measured` for tested
conditions), N §2.4 and M `ssp1601d.cpp`:38–44,63–75.

| Selector | Meaning |
| --- | --- |
| 0 | Always for F=0. F=1 unresolved (HF tentatively always, A uses never, F model uses always). |
| 1 | Reserved, no taken action in test. |
| 2, 3 | USR0 or USR1 (ST bits 10, 11, the input pins) equals F. A instead tests ST bits 5/6, which it names USR0/USR1 (`ssp1601.cpp`:11–12, `algorithms.cpp`:1–13). Do not carry over A's naming. |
| 4, 5, 6, 7 | L, Z, OV or N equals F, respectively. |
| 8, 9, A | MAME disassembler names DIOF, GPI2, GPI3. Any SSP1601 action is `unknown`. |
| B–F | No verified meaning. |

| MOD operation | Effect when condition passes |
| --- | --- |
| 0, 1 | ROR, ROL in MAME disassembler. Carry participation, count and effect `unknown`. |
| 2 | Arithmetic right shift A by one, sign copied into bit 31. |
| 3 | Left shift A by one, zero into bit 0. |
| 4, 5 | INC, DEC in MAME disassembler. Increment scale and flag effects `unknown`. |
| 6 | Negate A. With wrapping arithmetic, `$80000000` maps to itself. |
| 7 | Absolute value of signed A. Same minimum-integer case as NEG. |

For 2, 3, 6 and 7, update N/Z from A. N §2.4.1, A `algorithms.cpp`:66–88
and F `SSP160x.vhd`:381–392,410–420 (`consensus` for the wrapping
result). M `ssp1601d.cpp`:46–55 gives the other names
(`single-source`). MOD F low nibble `2/3` clears/sets L, `4/5`
clears/sets IE, `8/9` clears/sets OP, and `E/F` clears/sets all
three. `0,1,6,7,A–D` have no established meaning. HF `hw-measured`
for tested actions, AS 1392–1437 for encodings.

### Gate array ports and programmable access

The SSP1601 exposes a 16-bit EXT bus with a 3-bit port selector, direction
and strobe, plus the two ST output pins. Each programmable port has
independent read and write configuration. A blind access selects the
configuration for its direction. UP0 = ST5 and UP1 = ST6.

**Baseline pin map.** ST5 puts EXT0/EXT1 into memory mode and ST6 puts
EXT2/EXT3 into memory mode. EXT4 is always in memory mode. This is T's
final register guide (RG A.04, A.08–A.09) and also F's decode
(`SVP.vhd`:313–339,375–377), so two separately derived sources agree.
Both stay `single-source` evidence (T read retail code, F is a model).
A/P/M accept either bit for all four ports. Under retail use (`$0020`
or `$0060`, per HE) the two models behave the same. HE's untested
sentence that UP0 enables EXT2 conflicts with the baseline. The full
selector truth table is open: [U-0192](../../unknowns/U-0192-md-svp-ext-port-matrix-pm-cursor.md).
S pp. 1–3 (`official`) for the bus, T RG A.08–A.10 and X.01–X.03,
N §2.2, HE and F `SVP.vhd`:313–412.

| Port / selector | Memory mode | Other mode or limitation | Evidence |
| --- | --- | --- | --- |
| EXT0 / 8, PM0 | Baseline ST5 (T RG A.08–A.09, F 313–321,375–377). A/P/M select PM with either ST5 or ST6 set. | In mailbox mode read status then clear bit 1. A/P model a DSP raw status write as replacing the latch, and F ignores it. T RG A.08.1 calls the raw write an external *control* register and suggests, unconfirmed, that bits 12:10 are per-interrupt enables. The boot routine writes exactly those header bits there ([boot](#program-space-reset-and-interrupts)). | N §2.2.1, T RG A.08.1, A board 237–245,296–302, F 313–321. HE has no further EXT0 data. `Single-source` for raw PM0 writes, `unknown` for their bits ([U-0196](../../unknowns/U-0196-md-svp-reset-interrupts.md)). |
| EXT1 / 9, PM1 | Baseline ST5 (T, F). HE states UP0 enables reads and writes as the prior understanding, not as a listed test. | With both UP bits clear, reads still work as PM, writes do not update external memory. Non-PM write function open. | HE `hw-measured` for the both-clear cases only. T RG A.09, F 322–327. A board 247–251,304–308 instead uses a raw fallback latch, M returns zero and drops writes (M board 223–238). |
| EXT2 / A, PM2 | Baseline ST6 (T RG A.09, F 328–333). HE's sentence that UP0 enables it is framed as the prior understanding and is not among its listed tests; it conflicts with T and F. | With both clear, read values were variable and writes did not update external memory. | HE `hw-measured` for the both-clear cases only. A board 254–259,310–315 uses either bit and a fallback latch. Pin selection `unknown` ([U-0192](../../unknowns/U-0192-md-svp-ext-port-matrix-pm-cursor.md)). |
| EXT3 / B, PM3 or XST | Baseline ST6 (T RG A.08–A.09, F 334–339). A/P/M select PM with either pin set. | With the selecting pin clear, use XST and mailbox status. | N §2.2.4, A board 261–266,318–323, F 211–218,334–339, `single-source` for the mode alternatives. |
| EXT4 / C, PM4 | Independent of ST5/ST6. | Used for both directions, including boot header reads and IRAM writes. | N §2.2.5, HB, A board 171–195,199–232, `consensus`. |
| EXT5 / D | External-memory writes work with UP0 set. | No working programmable read observed. The boot routine reads EXT5. A/P/M omit meaningful effects. | HE `hw-measured`, HB, A board 237–344, P `ssp16.c`:748–780, M board 365–375. |
| EXT6 / E, PMC | Programs direction-specific descriptors and exposes the last active address. | Two half-word phases, below. | N §2.2.7, T RG X.01–03, HE. |
| EXT7 / F, AL | Normal AL value with the EXT strobe. | A blind read ends the PMC sequence. A, P and M reset the PMC phase on *any* AL read, blind or not. Custom displacement is a separate lead. | N §2.2.8, A board 287–291, P `ssp16.c`:731–737, M board 314–318, T RG X.02–X.03, F 231–234,409–412. |

#### PMC sequence

The documented programming sequence starts in address phase. Write the low
16 bits of the **word** address to PMC, then the mode word. A blind PM
read (`LD -,PMx`) arms/selects that port's read descriptor with these
values. A blind PM write (`LD PMx,-`) does the same for writes, without
storing the constant in external memory. PMC then accepts a new address
and mode. An ordinary PM access uses its selected descriptor and advances
that descriptor, then publishes the updated descriptor back through PMC.
T RG X.01–02, N §§2.2.7–8, A board 171–234,333–344
(`consensus` for the normal programming sequence). HB's boot routine
uses this order for both PM4 descriptors (`hw-measured` as recovered code).

T RG X.02 also describes partial reprogramming. Write a new address, then
blind-read PMC to advance the latch. The next assignment then uses the new
address with the previously assigned mode, and the reverse order changes
only the mode. No model implements this. It is a `single-source` lead
for [U-0192](../../unknowns/U-0192-md-svp-ext-port-matrix-pm-cursor.md).

PMC reads toggle the address/mode phase too. An address-phase read returns
the address latch, then enters mode phase. The next read reports a
nibble permutation of the same low address and restores address phase.
Use a blind AL read to terminate the pair without using it to reprogram a
port. With identical address bytes, both bytes have high and low nibbles
swapped on the second read. With unequal bytes, A/P/M implement
`(address << 4) | ((address >> 4) & 15)` truncated to 16 bits
(`$1234 → $2343`), J rotates left four (`$2341`), and F swaps
nibbles independently in each byte (`$2143`). T RG X.02 calls the
mode-phase value "apparently a 4-bit rotation" of the written word, which
matches J. A and M arm descriptor programming after the second PMC read
or write and consume it on the next PM access even without a blind
operand. P consumes the armed state on a non-blind access too, but does
not program the descriptor then (P `ssp16.c`:475–499). F uses blind
strobes and prefetches the first configured read. Whether incomplete or repeated
pairs, ordinary AL reads or mixed transfers have these same effects is open.
N §§2.2.7–8, T RG X.01–03, A board 171–180,199–208,275–290,333–344,
P `ssp16.c`:697–741, M board 284–317, J `svp.rs`:172–208,
F `SVP.vhd`:224–234,345–348,374–412 (`single-source` per model,
`unknown` for disputed cases).

#### Mode word and external decode

| Mode field | Meaning | Evidence |
| --- | --- | --- |
| 15 | Direction. 0 increments, 1 decrements. | N §2.2.7, HE `hw-measured` in tested DRAM modes. |
| 14 | Raster step. Positive uses +1 at even word offsets, +31 at odd. Negative uses −31 at even, −1 at odd. Start at the current address. Example with decrement `$0099 → $0098 → $0079`. | A board 218–225, M board 149–155 and T RG X.03 `single-source` for positive with related provenance, HE `hw-measured` for negative. N's text gives +32 at odd and T RG X.03 has inconsistent parity prose; its cell layout implies +31. A/P/M apply raster only to DRAM writes whose mode matches exactly, with no direction or step bits. F ignores the direction bit in raster mode, which HE's negative case contradicts. Raster reads (T: "or similarly to read") have no model. |
| 13:11 | Ordinary step selector `0–6` gives `0,1,2,4,8,16,32` words. | T RG X.02.2, N §2.2.7, A board 155–161, F `SVP.vhd`:108–137, `consensus`. |
| 13:11 = 7 | P/A/M use 128 words. T describes programmable displacement, set after assigning the port by writing the displacement to PMC, then performing a blind AL read. F uses this programmable displacement. | T RG X.03, N §2.2.7, M board 93–101, F `SVP.vhd`:108–137,409–412. `Unknown` on silicon beyond the observed game usage. |
| 10 | Overwrite mode. For each source nibble, zero preserves the destination nibble, nonzero replaces it. Example `$A1BC` written with `$2030` produces `$213C`. HE found no overwrite effect on reads. | T RG X.02.2, HE, A board 164–169,211–225, F `SVP.vhd`:141–155. `Consensus` write merge, `hw-measured` for the tested read. |
| 9:5 | Significance unknown. Individually setting these bits made tested reprogramming attempts preserve the old descriptor. | HE `hw-measured` for observed failure. |
| 4:0 | Word address bits 20:16. Bit 4 distinguishes RAM-side addresses from ROM-side addresses in the documented map. | T RG X.02.2, N §§2.2.7,3, F `SVP.vhd`:383–395,419–443, `consensus` for mapped addresses. |

Use the current cursor for the transfer, then step it once for that
direction. With raster bit clear and selector 0 the cursor is stationary.
N describes a 21-bit cursor. F wraps its low 20 bits, preserving the
memory-bus bit. A/P/M update a packed mode/address quantity, allowing
carry into mode bits. Crossing a physical bank/area boundary, and
precedence of raster and a nonzero ordinary step, remain open. Keep
mode and cursor distinct in the state so those boundary cases can be
tested. N §2.2.7, T RG X.02, A board 181–189,211–229,
F `SVP.vhd`:108–137.

| External word address | Access | Evidence |
| --- | --- | --- |
| `$000000–$0FFFFF` | Cartridge ROM read. Canonical mode `$0800–$080F` reads and increments by one. Program overlay has no effect here. Read at `$00FC00` addresses cartridge ROM, while a program read at `$FC00` addresses IROM. ROM writes have no array effect. | N §3, A board 181–185, M board 169–178, HB. `Consensus` for the common ROM mode, HB flags the overlap as an external-read expectation awaiting a direct probe. |
| `$180000–$18FFFF` | Shared DRAM read/write. Canonical base mode `$0018`, plus applicable direction, step, raster and overwrite bits. Low 16 cursor bits select the word. For example, mode `$0818` steps by +1, `$9018` by −2, `$4018` uses ascending raster order, and `$4418` also enables nibble merge. | N §3, HE, A board 186–189,211–225, F `SVP.vhd`:427–434, `consensus` for the base mapping. |
| `$1C8000–$1C83FF` | IRAM through external port. Canonical write base mode `$001C` plus ordinary step such as boot mode `$081C`. Offset is cursor minus `$1C8000`. HB establishes writes. FPGA and J model programmable reads as well, while A/P/M only implement the write case. | HB `hw-measured`, N §3, A board 226–229, M board 157–161,173–190, F `SVP.vhd`:435–441, J `svp.rs`:452–473 and `ssp1601.rs`:881–918. Read details `unknown`. |
| Other | No complete external-port decode available. Probe holes, cursor wrap and the DSP's view of host mirrors independently. | N §3, HE, F `SVP.vhd`:419–443, `unknown`. |

### Program space, reset and interrupts

| Program word address | Source | Access and nominal internal cost |
| --- | --- | --- |
| `$0000–$03FF` | IRAM | Fetch and program-data read. One internal slot per normal program fetch. Written through gate array. |
| `$0400–$FBFF` | Cartridge ROM | Program word n reads cartridge bytes 2n and 2n+1. First mapped byte is `$800`. External fetch cost below. |
| `$FC00–$FFFF` | IROM | 1,024 internal words with boot, vectors, data movement, fixed-point maths and geometry routines. One internal slot per ordinary read is a timing estimate. |

HT, HB and A board 149–153. IRAM and ROM ranges are `hw-measured`.
HT's mixed-workload IROM and IRAM averages agree. A models equal fetch
cost, with exact IROM cycle counts `unknown`. A program address write
means a change to PC. SSP instructions have no documented direct
program-memory store on this board (N §3, HT `single-source`). The
datasheet does call the core's program memory "readable and writable"
and shows the PD bus as bidirectional (S pp. 1, 3, `official` for the core).
No opcode for a program store is known. Treat one as absent and see
[U-0190](../../unknowns/U-0190-md-svp-isa-edge-cases.md).
A separately supplied internal image preserves the hardware program mapping.
The [observed candidate image](../../../corpus/firmware/svp-irom.toml),
whose provenance is unknown, matches the SHA-1 reported in HB and M
board 75–78. Image identity is independent of loader board selection.
Without the image, the emulator can use [HACK-0010](../../hacks/HACK-0010-svp-cartridge-boot.md).

| Event | IROM vector word address | Destination | Source |
| --- | --- | --- | --- |
| RESET | `$FFFC` | `$FC08` | HB final vector list, M board 31–47. |
| INT0 | `$FFFD` | `$03FA` | HB final vector list, HI. Trigger unknown. |
| INT1 | `$FFFE` | `$03FC` | HB final vector list, HI reports synchronization with cartridge HSYNC (B14). |
| INT2 | `$FFFF` | `$03FE` | HB final vector list, HI reports a timing-related source, clock connection conjectural. |

RESET starts the boot routine with interrupts disabled. The routine clears
ST, touches EXT5 and EXT7 and initializes external status and A. It sets up
separate PM4 descriptors for installing three default IRAM handlers and
reading the header. The default IRAM stubs dispatch to a shared IROM
handler that re-enables interrupts and returns. The IRAM stubs can be
replaced by software. HI confirms IE disables on acceptance and needs
software re-enable. HI also reports that the SVP resets itself after a
few seconds of continuous interrupt handling, cause unknown
([U-0196](../../unknowns/U-0196-md-svp-reset-interrupts.md)). Treat regular interrupt entry as saving the return PC
on the stack and vectoring at a boundary (A `instructions.cpp`:5–14 and
HB handler return, `single-source` for precise stack model). RESET is
separate from the IE gate in this model. That is an inference from the
separate RESB pin (S p. 3). A instead routes reset through its interrupt
path with IE forced on at power (`ssp1601.cpp`:30–43, `instructions.cpp`:5–14). Simultaneous priority, precise sampling,
interrupt/SS interaction and entry latency are unknown. HB and HI
`hw-measured` for boot/handler behaviour and tested signalling.

| Cartridge byte address | Boot use, in order |
| --- | --- |
| `$1C8` | Require big-endian `$5356` (ASCII SV). |
| `$1CA` | Require low ten bits equal to 0 or 1. Write `$E000 OR (word AND $1C00)` through raw EXT0. Host visibility of all those bits is open. T RG A.08.1 suggests, unconfirmed, that raw EXT0 write bits 12:10 (mask `$1C00`) enable the three interrupts ([U-0196](../../unknowns/U-0196-md-svp-reset-interrupts.md)). |
| `$1CC` | Read and discard. |
| `$1CE` | Load entry-point PC as a **word** address. Retail software uses `$0400`. |

If either check fails, the DSP remains in the IROM failure loop. On success
the routine clears X, Y, ST, r0, r1, r2, r4 and r5, sets r6 to `$FC`,
and enters at the header address. A is zero from the boot sequence, P follows
X/Y, and PM4's two cursors have advanced independently. These are
post-bootstrap observations for the software-visible entry state. Power-on
values of RAM, stack content and port latches, and preservation on warm
reset, remain unmeasured. HB “Interrupt handling and boot-up process”
(`hw-measured` from the recovered boot behaviour), A board 114–129 and
`ssp1601.cpp`:30–43 for model defaults. N §3's host latch reset values
and A's zero-filled state are alternatives, not a silicon reset trace.

### Retail IROM access traces

Headless Tower of Power traces from base `0f6a5feef330`
(`single-source` emulator evidence) instrumented the program port,
including reset and interrupt vectors, opcode and extension fetches,
speculative fetches and program-data reads. The omission of IROM in the
direct-entry run was deliberate. The probe stopped on any access into
`$FC00–$FFFF` after the first cartridge fetch. External-port reads from
cartridge ROM were outside that program-port trigger.

The [candidate image](../../../corpus/firmware/svp-irom.toml) matches the
hardware study's SHA-1, all four vector destinations, and the reset and
failure path landmarks. With the US cartridge it read the RESET vector at
`$FFFC` at tick 7, fetched 63 words from `$FC08–$FC33` and
`$FC38–$FC4A` at ticks 14–1099, and first fetched from cartridge
word `$0400` at tick 1141. It passed
the header check. The direct-entry run first fetched `$0400` at tick 42.
The hashes and entry trace support identification with the published
hardware recovery. Independent provenance for the file is unknown.

After the attract demo, the input sequence used Start at fields 900,
960, 1040 and 1310 and C at 1100, 1160 and 1230, with each button held
for 12 fields. From field 1800 it held B for throttle and steered left at
field indices 100–127 modulo 210 and right at 160–187 modulo 210.
Headless captures of the beginner race HUD confirmed driving in all four
direct-entry runs. Field numbers start at zero.

| Cartridge | Cartridge SHA-1 | Direct-entry fields | Candidate IROM fields | Post-entry IROM accesses |
| --- | --- | ---: | ---: | ---: |
| US, NTSC | `ff969ae53120cc4e7cb1a8a7e47458f2eb8a2165` | 4,000 | 4,000 | 0 in both |
| Japan, NTSC domestic | `0ad38a3ab1cc99edac72184f8ae420e13df5cac6` | 4,000 | 120 | 0 in both |
| Europe, PAL | `2c3812f8a010571e51269a33a989598787d27c2d` | 4,000 | 120 | 0 in both |
| Europe beta, PAL | `7b20041c3c808125bdd35076932d4ce085286710` | 4,000 | 120 | 0 in both |

The candidate produced the same reset access count and cartridge entry
tick in each run. Each pair matched on every compared field interval,
VID2 digest and AUD1 digest. In the 4,000-field US runs, the instrumented
Linux `top-run` process retired 25,756,805,114 host user instructions
per emulated second with direct entry and 25,756,810,599 with the
candidate image over 66.73349 emulated seconds. These PMU counts
include headless field and audio digest work.

No retail program in the measured paths used the IROM after transfer from
the bootstrap. This result leaves untraced paths and silicon access timing
open. See [U-0197](../../unknowns/U-0197-md-svp-retail-irom-coverage.md).

### Host address map and communication

The following address ranges use 68000 byte addresses. Visible DRAM
shares its backing words with the DSP. Word beats access both byte
lanes, selected bytes map to the usual big-endian lane. A board 56–104
and J `svp.rs`:348–431, N §3. Confidence below distinguishes emulated
lane policy from measured board behaviour.

| Host bytes | Decode | Transfer |
| --- | --- | --- |
| `$000000–$1FFFFF` | Cartridge ROM | Read and instruction fetch. ROM writes leave array unchanged. N §3, A board 56–59,80–85. `Consensus`. |
| `$200000–$2FFFFF` | Hole | N reports residue, which it attributes to the DSP bus. A leaves incoming bus data alone. Exact drive mask and data source `unknown`. |
| `$300000–$31FFFF` | Linear DRAM | Word index = `(byte_address AND $1FFFF) >> 1`. Read/write, lanes merge for byte stores in A and J. N §3, SM, A board 56–85, J `svp.rs`:361–423. `Consensus` for shared words. |
| `$320000–$37FFFF` | Three 128 KiB mirrors | Same mask and backing store. N §3, A board 60–61,80–84, J `svp.rs`:361–423, F `SVP.vhd`:275–291. `Consensus` for decode, silicon lane/strobe timing open. |
| `$380000–$38FFFF` | Hole | Same caveat as the earlier hole in N §3. |
| `$390000–$39FFFF` | Cell arrange 1 | Read alias into first 64 KiB of DRAM, permutation below. `Single-source` (one lineage, see below). |
| `$3A0000–$3AFFFF` | Cell arrange 2 | Second read permutation into same DRAM. `Single-source` (one lineage, see below). |
| `$3B0000–$3FFFFF` | Unused | N §3 and A board 71–73 report `$FFFF` read and discarded writes, `single-source` on actual pull/drive and /DTACK. |
| `$A15000–$A1500F` | Control/status | Cart control decode outside /CE0 and /TIME. The board sees A1–A23 and /AS and drives cartridge /DTACK (HP pin table, `hw-measured` wiring). notaz reports that routing /DTACK through a 32X adapter makes the game run (SM). Word offsets below. N §3, F `SVP.vhd`:240–274. |
| Other | Delegate to MD decode | No SVP-specific responder established. [S28 bus spec at prior discussion](bus.md#external-responder-hooks). |

For either cell window let `w` be the word offset within the window
(`0–$7FFF`). Concatenate the listed **input word-address** bits to form
the 15-bit DRAM word index. Word bit 0 is unchanged, so each pair of
words stays together. Byte reads use the requested byte of the
translated word in G. A/G/P/M provide no translated store. Actual write
acknowledgement and array effect are open. N §3, P `memory.c`:47–62,143–161,
G `svp.c`:26–49,72–77, M board 429–467, A board 63–85.

The A/G/P/M permutation is one lineage: P and M note that it is the
retail memory-test routine's address calculation, rewritten. That makes
it a strong lead, but not independent agreement. F uses a different
selection for reads and writes alike. It takes host bits A16..A2 and
drops A1, so adjacent words alias, and window 1 lands in the upper
64 KiB because A16 = 1 (`SVP.vhd`:275–291). The permutation below is
the baseline (`single-source`). The F divergence is in
[U-0193](../../unknowns/U-0193-md-svp-host-decode-mailbox.md).

| Window | DRAM word bits 14 down to 0 | Check values |
| --- | --- | --- |
| Cell 1 | `w[14:12], w[5:1], w[11:6], w[0]` | `w=$0002 → $0080`, `w=$0040 → $0002`. |
| Cell 2 | `w[14:11], w[4:1], w[10:5], w[0]` | `w=$0002 → $0080`, `w=$0020 → $0002`. |

| Host word (both byte addresses) | Read | Write | Evidence |
| --- | --- | --- | --- |
| `$A15000/01` | XST latch. | Store XST and set PM0 bit 1. | N §3, A board 87–104, P `memory.c`:69–80,124–137. `Consensus` for word alias and normal nonzero commands. F skips setting bit 1 for zero. |
| `$A15002/03` | Same XST. | Same command latch and flag. | As above. |
| `$A15004/05` | Sample status, then clear bit 0. | No established host write effect. | N §§2.2.1,3, A board 87–104, F `SVP.vhd`:263–272, `consensus` for normal word read. |
| `$A15006/07` | Read value and driven lanes `unknown`. | Retail writes `$000A` before DRAM DMA and zero afterwards. J halts on exact `$000A`, F decodes the low nibble, A/P/M omit halt. | N §3, J `svp.rs`:425–435, F `SVP.vhd`:246–255, M board 485–495. [U-0016](../../unknowns/U-0016-md-svp-halt-register-a15006.md). |
| `$A15008/09` | `Unknown`. | N reports a 0, 1, 0 sequence in software and conjectures interrupt. HT conjectures an SS/halt relation at this address. Neither establishes a semantics or a pin source. | N §3, HT “Possible explanation”, HI. |
| `$A1500A/0B`, `$A1500C/0D`, `$A1500E/0F` | `Unknown`. P/M/F return zero, A leaves bus data as-is, J returns `$FFFF`. N lists `$FFFF` as the reset value of `$A15006–$A1500E`. | No demonstrated effect. | N §3, A board 87–105, P `memory.c`:65–102,124–137, M board 470–483, J `svp.rs`:348–383, F `SVP.vhd`:240–274. |

A DSP XST write in mailbox mode sets bit 0 and replaces XST. A DSP
PM0 mailbox read returns pre-clear status and clears bit 1. XST reads
alone preserve both flags. This is a one-word shared mailbox with
directional notification bits, with no queue in the references. Host
and DSP poll these bits and can poll shared DRAM words in normal code.
Avoid applying the status side effects to debugger peeks or to a PM0
external-memory read. N §§2.2.1–4, A board 87–105,237–266,296–323,
P `ssp16.c`:588–607,658–668, J `svp.rs`:348–377, SM
(`consensus` for normal polling and read side effects). Byte control
accesses, same-tick set/clear priority and other PM0 bits need capture.
P uses the word read side effect even for a byte read and bypasses the
SVP handler for byte writes. F models simultaneous DSP set and host clear
as set-wins in this case. Neither settles silicon lane or tie rules
(P `memory.c`:110–122,157–161, F `SVP.vhd`:263–269). HP's pin table lists
/LWR but no /UWR input. If that is complete, the board cannot tell an
upper-byte store from no store, so host byte writes to even DRAM
addresses may not land. This is a `single-source` lead against the
A/J lane merge, tracked in
[U-0193](../../unknowns/U-0193-md-svp-host-decode-mailbox.md).

#### VDP DMA from the cartridge

For external-source DMA, the VDP is main-bus master. Route each source
word through the chosen cartridge responder. The VDP's grant, source
register evolution, length and destination advancement, FIFO and VRAM
slots follow [S28](bus.md#vdp-external-source-dma-and-the-68000)
and VDP DMA (`crates/top-vdp/src/ports.rs`). Put the SVP delay at the external source
response, one **DMA source beat**. This is the same class of effect as
Mega CD Word RAM DMA. It is independent of VDP FIFO delay or a 68000 bus
cycle. N §4 describes the game programming source `+2` bytes for both
ROM and DRAM. SM only repeats N on this point. A models a word latch, G describes the same
observable stream. The isolated first/last-beat hardware trace is
missing (`single-source` for the game observation, `consensus` for
one-beat latency as a model). A board 56–77, G `vdp_ctrl.c`:878–899,
P `svp.c`:95–114.

A streaming reference model is `sample = previous_source_word` and
`next_latch = resolved_word_at_current_source` on each qualified,
completed source beat. With first source S and three beats, the VDP
receives `[initial_latch, data(S), data(S+2)]` and the latch ends holding
`data(S+4)`, assuming no source wrap. A post-transfer flush would add
a spurious beat. Use the word read lanes and effect ordering described
below. Initial latch, persistence across transfers and exact source
qualification remain open. A swaps on any selected cart read when its
DMA-active flag is set. It zeroes the latch only at power, so the latch
persists across transfers. G applies its
approximation across low cartridge area `$000000–$3FFFFF`, skips
the first destination write, and reduces effective length by one.
P rewinds the source by a word for ROM and linear DRAM; this models
retail alignment but fabricates the first word if the previous word
was something else. F also rewinds the DRAM source. These are distinct
oracle predictions. A board 56–77,114–129, G `vdp_ctrl.c`:886–896,
P `svp.c`:95–114, F `SVP.vhd`:275–291 (`single-source` per model).

### Clocking and bus ordering

Keep physical DSP clocks, instruction slots and MD bus beats as distinct
units. On the measured PAL cartridge the clock-circuit node was
45.6 MHz. IRAM throughput approached 43.75 ns per MPYA, consistent with
a DSP machine clock around 22.8–23 MHz. The circuit follows cartridge
VCLK. A plausible nominal model divides the measured node by two and
takes three DSP clocks per VCLK, where VCLK is MD MCLK/7. That gives
DSP clocks at MCLK × 3/7, or one DSP clock per seven reference ticks
in [ADR-0002](../../adr/0002-timebase-and-scheduling.md) (three ticks
per MCLK). A DSP half-period is then 3.5 ticks, off the tick grid. Any
DSP behaviour that needs both clock edges inherits
[U-0122](../../unknowns/U-0122-all-tick-half-period-div7-div15.md). This yields about 22.801 MHz for 53.203424 MHz PAL and
23.011 MHz for 53.693175 MHz NTSC. This ratio, phase and applicability
to all cartridge regions are `single-source` inference; only the cited
PAL measurements and the VCLK-dependent change are `hw-measured`.
HT “SVP clock speed relation to VCLK”, HP clock circuit, S pp. 1,3,5,
M board 382–386.

| Experiment | Observed time or count | Interpretation |
| --- | --- | --- |
| Steady external ROM MPYA, host stopped | 216 ns/instruction | About five DSP clocks per ROM fetch slot at the measured rate, a nominal inference. |
| IRAM MPYA, runs of 3 / 16 / 64 | 53 / 45 / 43.75 ns per instruction | Long runs approach one DSP clock per slot. Transition cost/phase is open. |
| Mixed workload, 250 PAL frames | External ROM 426,864 runs, IRAM and IROM each 626,265 runs | Establishes relative throughput for this routine. No isolated IROM pipeline trace. |
| External BRA | Two slots, irrespective of tested branch taken or falling through | One slot per fetched instruction word in this test. |
| Program-as-data read through ((ri)), external target and executing from ROM | Three slots charged to the read instruction | While the instruction executes, the next opcode is fetched speculatively. The program data read then interrupts fetch, after which the next opcode is fetched again. |
| Same double-indirect read with IRAM data target | External next-opcode fetch still repeats, with a reported ~30 ns intervening gap and ~70 ns address-line burst | Use a distinct internal read cost. Do not scale mixed-region operations by one blanket ROM cycle. |

All observed figures above are HT “Basic instruction cycle timings” and
“Pipelining”, `hw-measured` with the author's manual reading precision.
For the supported timing model, charge the opcode and extension fetches
per actual region. For the measured program-as-data read, the three slots are its opcode
fetch, the discarded speculative fetch and the data read. Account for the
subsequent repeated fetch as the next instruction’s normal opcode fetch. Track fetch source and data source
separately. The five-clock ROM figure is a baseline inferred for the
no-host-contender experiment. Phase, waits for PM bus accesses, ROM
interleave between masters, DRAM refresh, and pipeline penalties on
region changes still require measurements. A board 149–153 charges
four clocks to an external program read and one internally, without
the explicit discarded fetch. P `svp.c`:33,67–87 uses 850 abstract
instruction slots per scanline, and J `svp.rs`:319–345 uses three
instructions per 68000 cycle. Neither throughput model measures
per-transfer latency. HT, HP, A, P, J (`single-source` per model).

For implementation under ADR-0002, schedule DSP instruction and bus
progress on deterministic emulated edges. Keep DSP local program/data
activity independent of main-bus ownership. Post requests for its
external ROM and shared memory through the cartridge; resolve
contention with host and VDP accesses there. In the main-bus responder,
receive requester, address, direction, byte enables, write data,
qualified selection and time. Return readiness or /DTACK and driven
lanes. A host control response can acknowledge outside /CE0; unclaimed
addresses retain the base bus policy. HP and SM support the board's
separate control /DTACK path (`single-source` for the integration
inference), with F `SVP.vhd`:240–302 showing a concrete model.
See [S28 external responder hooks](bus.md#external-responder-hooks).

Commit bytes, mailbox flags, PMC updates and the DMA delayed word at
their transaction effect points, once per completed beat or resolved
DSP port access. Apply ADR-0002's ordering and a traceable tie policy
where silicon order remains open. Do not reapply a read-clear while a
bus beat is waiting. The main bus ownership reservation during DMA
blocks new 68000 beats, while a shared DRAM stall is a cartridge-local
condition. Do not stall all DSP work solely because the VDP owns the
main bus. Preserve in save state the DSP clock phase, pending
requests and bus effects, program pipeline phase, data/program RAM,
registers and stack, mailbox and interrupt state, PM descriptors,
PMC phase and the DMA word latch. This paragraph is project scheduling
contract, with [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md)
and [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md) for unresolved
bus timing. Actual halt behaviour remains [U-0016](../../unknowns/U-0016-md-svp-halt-register-a15006.md).

#### Polling and idle detection (emulator speed hacks, not hardware)

Nothing in this subsection is hardware behaviour, and no hardware
confidence level applies to it. No cited source describes an
idle-detection mechanism in the hardware. The normative path executes every polling instruction and every
bus transaction it makes. PicoDrive and Genesis Plus GX stop their DSP
interpreter when particular retail reads observe an unset flag or zero
data. The first two columns below name
the read and the instruction location, in **DSP program words** (the
P/G source tests use byte offsets, so divide those offsets by two).
Wakeup rules are specific to each emulator. P and G share one lineage.

| Poll | DSP word PC | P interpreter sleep / wake |
| --- | --- | --- |
| Raw PM0 | `$0400`, `$C28F` | Sleep if bit 1 = 0. Host write to either XST alias wakes it. |
| PM4, DRAM host address `$30FE08` | `$042A` | Sleep on zero. Nonzero host write to corresponding DRAM word wakes it. |
| PM4, DRAM host address `$30FE06` | `$2789` | Same zero / nonzero rule for the other word. |

P `ssp16.c`:236,588–599,670–681,1042–1049, P `memory.c`:32–45,124–137,
and G `ssp16.c`:590–606,689–707,1320, G `svp.c`:17–24. P's DRC
also recognizes the configured PM4 DRAM port address in its compiled
read and cuts its run budget on zero (P `compiler.c`:817–843,1899).
J checks loop PCs `$0425` and `$2789`, wakes on either watched
DRAM word being written, and gates entry until the host sets XST
(J `svp.rs`:319–345,386–423). The host-side `$A15004` loop marker
in P is diagnostic logging (P `memory.c`:83–100).

These title-specific shortcuts skip physical bus transactions and may
change the phase of the next read or lose a wakeup. Each one is a speed
hack under the [hack registration policy](../../process/HACKS.md). Adopting
one needs a `HACK-NNNN` ledger entry keyed by content hash, a `HackId`
gate, runtime visibility, a disable switch and a `tech-debt:hack` issue.
The same applies to J's gate on the boot entry PC until the host writes
XST, and to P's ARM build running the DSP only every 16th line
(P `svp.c`:67–78). None of them may appear as default behaviour or in a
test oracle. An optimization proved to preserve all effect times
and externally observable transactions can be compared to the exact
path under the project vision.

## Divergences

| Topic | Readings and disposition |
| --- | --- |
| IROM and reset vectors | T RG A.06 and N §3 leave boot open or model cartridge ROM through `$FFFF`. T's candidate reset source, ROM word `$00E7`, is byte `$1CE`, the header entry word that HB's boot routine loads. P `ssp16.c`:1031–1039, G `svp.c`:80–84 and M `ssp1601.cpp`:573–578 begin at `$0400`, with M's board mapping cart ROM over IROM despite declaring an internal image. A models a separate IROM and contiguous vector words. HB's introductory list gives an inconsistent even-address sequence, which the final vector list and boot analysis supersede. Use the final HB mapping. `Hw-measured` for recovered contents' behaviour, `single-source` for emulator defaults. |
| Board autodetection | G uses `SV` at `$1C8` (`md_cart.c`:469–476), A uses the international title (`mia/medium/mega-drive.cpp`:209–218), P matches the VR title plus a DSP-region signature (`carthw.cfg`:38–49), and M checks the title for loose images or the slot feature for software-list entries (`src/devices/bus/megadrive/md_slot.cpp`:218,797–801). These are loader policies. HB establishes the separate hardware header check. |
| A vs. AL | Resolved. Only the superseded T2007 (A.02/A.10/A.11) puts the words the other way round. T's final RG A.03 agrees with N and the transfer paths in A/F: selector 3 is the high word, F the low word, with a whole-product move. HB's high-word header compares agree too. |
| ST and arithmetic | HF's hardware cases establish MACS, six conditional flag/input selectors and some OP/L/OV behaviour. A uses signed overflow with fixed positive saturation for ADD and fixed negative for SUB, while P and J implement mainly N/Z and F clears L/OV on result updates. Silicon complete equations are open. A `algorithms.cpp`:1–88, P `ssp16.c`:251–354, J `ssp1601.rs`:313–391, F `SSP160x.vhd`:402–434. |
| Memory-port control | Pin selection: T-final and F give ST5 for EXT0/1 and ST6 for EXT2/3. A/P/M use either pin. HE's untested EXT2 wording says UP0. HE's ST6-alone failure (registers unnamed) fits the split model and rules out A/P/M only if the register tested was EXT0 or EXT1. Descriptor sequencing (P requires a blind operand to program, A/M do not), PMC read permutation and custom step differ between P-lineage, J and F. T describes single-half reprogramming that no model implements. [U-0192](../../unknowns/U-0192-md-svp-ext-port-matrix-pm-cursor.md). |
| Host halt / interrupt control | N associates `$A15006` with pre/post-DMA control. J halts on exact `$000A`, F on low nibble A, and A/P/M omit the effect. N and HT disagree on the suspected role of `$A15008`. Neither supplies a pin-level trace, so both controls remain open. |
| DRAM aliases and DMA | A/J/F include linear mirrors, P/G/M primarily map the first window (M returns `$FFFF` for the mirrors). A/G/P/M share one cell read permutation, derived from retail test code, and omit mapped cell writes. F applies a different permutation to reads and writes (A16..A2, dropping A1). J has no cell windows. A's persistent latch, G's destination skip and P/F source rewinds differ on the first beat, transfer boundaries and the handled ranges. See [DMA](#vdp-dma-from-the-cartridge). |
| Timing | HT measures fetch-region and instruction-dependent costs. A's 4/1 costs, M's ~23 MHz and per-op counts, P's scanline budget and J's per-host-cycle budget are model choices. None establishes the exact DSP and host phase relationship. |

## Open questions

- [U-0197](../../unknowns/U-0197-md-svp-retail-irom-coverage.md) tracks
  untraced retail IROM paths and replacement of the compatibility boot.
- [U-0016](../../unknowns/U-0016-md-svp-halt-register-a15006.md) tracks
  `$A15006` stop, resume and readback semantics.
- [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md),
  [U-0102](../../unknowns/U-0102-md-vdp-fifo-and-dma-startup-delay.md),
  [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md) and
  [U-0122](../../unknowns/U-0122-all-tick-half-period-div7-div15.md) cover
  base bus, VDP startup, effect-edge and tick-grid questions. The
  SVP-specific questions below concern the cartridge response.

### SVP unknowns filed by review R45

| Unknown | What to measure | Competing or missing evidence |
| --- | --- | --- |
| [U-0190](../../unknowns/U-0190-md-svp-isa-edge-cases.md) ISA edge cases | Direct r3/r7, RB indexing, RPL window versus HF's step reading, store-side RPL, double-indirect modifiers, PC read/write phase, stack overflow/underflow, P writes, program-memory store, invalid bits and opcodes, optional MAC bit and unimplemented MOD variants. | N §§2.1–2.4, HF, S p. 1, T RG B.02, A `memory.cpp`:1–53 and `registers.cpp`:1–46, M `ssp1601d.cpp`:38–55, J `ssp1601.rs`:612–642,666–708. Use one-instruction, seeded-state probes. |
| [U-0191](../../unknowns/U-0191-md-svp-flag-condition-truth-tables.md) Flag and condition truth tables | Carry/borrow and OV on result boundaries, OP saturation versus suppression (AL readback), MACS interactions, MOD flags, F=1 with condition 0, USR0 phase, unknown condition selectors and ST input write/read masking. | HF and A `algorithms.cpp`:1–88, F `SSP160x.vhd`:402–434. Probe both initial flag states for each operation. |
| [U-0192](../../unknowns/U-0192-md-svp-ext-port-matrix-pm-cursor.md) EXT matrix and PM cursor | All four pin combinations by port and direction (T/F split versus either-pin), EXT5 init/read, non-blind, interrupted and single-half PMC programming, unequal-byte PMC permutation, custom displacement, wrap, invalid bits, raster precedence, raster reads and PM IRAM reads. | T RG A.04/A.08–A.10/X, N §2.2, HE, F `SVP.vhd`:313–479, A board 171–344, P `ssp16.c`:475–499. Alternate unique values per access. |
| [U-0193](../../unknowns/U-0193-md-svp-host-decode-mailbox.md) Host decode and mailbox | Byte lanes and /UWR wiring, holes, unused register offsets, disconnected bits, cell permutation (lineage versus F) and cell stores, PM0 upper bits, zero command behaviour, simultaneous notifications and clear. | N §3, HP, SM and F `SVP.vhd`:240–302 versus A board 56–105 and P `memory.c`:47–62. Capture address, strobes, data and /DTACK. |
| [U-0194](../../unknowns/U-0194-md-svp-clock-shared-access.md) Clock/domain and shared access | PAL/NTSC ratios and phases, program crossing costs, per-mode PM delays, DRAM refresh and arbitration versus CPU/Z80/VDP. | HT and HP; isolated ROM test excludes contending masters. Capture VCLK, ROM strobes, DRAM strobes and host bus timing together. |
| [U-0195](../../unknowns/U-0195-md-svp-dma-source-pipeline.md) DMA source pipeline | Initial and persistent delayed word, ROM versus linear/mirrored/cell DRAM windows, source wrap, one-word transfer, interrupted/back-to-back transfer, host bus residue. | N §4, A board 56–77, G `vdp_ctrl.c`:886–896, P `svp.c`:95–114, F `SVP.vhd`:275–291. Observe actual data at source and VRAM. |
| [U-0196](../../unknowns/U-0196-md-svp-reset-interrupts.md) Reset and interrupts | Cold/warm retention, `$A15008`, INT0/INT2 triggers and INT1 edge, raw EXT0 bits 12:10 as interrupt enables, priority, stack/sampling/timing, the reported self-reset under continuous interrupts, host gating and relation to SS. | HB, HI, N §3, HT, T RG A.08.1, A `instructions.cpp`:5–14. Compare pin capture and distinct IRAM handlers. |

## Test plan

No public, validated **full SVP test ROM** was found in
test-ROM census, notaz's SVP page,
SpritesMind threads above, or the svpdev material reviewed. svpdev
publishes a [basic communications sample](https://github.com/jdesiloniz/svpdev/tree/043ea7211d2dc416eaf6d826b448f06802f8158a/samples/SVP_tests)
and [timing experiment source](https://github.com/jdesiloniz/svpdev/tree/043ea7211d2dc416eaf6d826b448f06802f8158a/samples/SVP_speed_test).
The communications sample's tree also lists a built artifact, which
was neither acquired nor run. These samples are experiment leads. We
need independently authored probes with expected or captured results.

| Test | Synthetic setup and oracle |
| --- | --- |
| DSP single-step | Build vectors across every canonical encoding, condition and modifier. Seed X/Y, A high/low, ST, RAM, stack and PC with distinct values. Include min/max signed inputs, low-word-only zero prevention, multiply pipeline latency, conditional call/RET and PC page crossing. Compare documented cases and ares against GPGX/Pico interpreter and F when practical. Tag model-only checks `single-source` if they disagree or share one lineage. Build a hardware runner that exports small result records via XST or DRAM. |
| Addressing and PM | Exercise both data banks and each initial low-pointer bit pattern for RPL 0–7. Cover every valid direction/step, positive and negative raster transitions, all nibble masks, two different read/write descriptors on the same port, PMC half order and abort, and IROM overlay versus external ROM. Use HE's negative raster and reserved-bit experiments as `hw-measured` expectations. Do not derive timing from emulator matches. |
| Host exchange and decode | Alternate host and DSP writes to XST, poll both flags, read both host aliases and compare word/byte reads and debugger peeks. Use separate asymmetric patterns in linear DRAM and calculate expected addresses for each cell alias. Capture only write/read direction, lane masks, status bits, /DTACK and timestamps on hardware. |
| Program timing and bus contention | Run MPYA and the tested two-/three-slot forms from each legal program region, using a hardware fixture and a deliberately quiet 68000, then add ROM, DRAM and DMA contenders. Use HT's 216 ns ROM baseline, long IRAM rate and repeated opcode fetch as `hw-measured` anchors. Capture enough address bits to classify fetches and bus strobes without collecting program words from protected images. |
| DMA | Fill source with successive unique synthetic words and seed destination sentinels. Test length 1 and 3, with source at S and S+2, then back-to-back transfers, cartridge ROM and both DRAM arrangements. Distinguish actual delayed data from a skipped write and from a source rewind. Assert VDP uses one admitted word per qualified beat and pipeline state survives snapshot/replay. First-word hardware oracle pending. |
| Reset/halt/interrupts | Explicitly enable a synthetic SVP board and vary marker, flags and entry address with a user-supplied IROM or hardware. Exercise RESET and host control before and during DMA, and assign distinct IRAM handlers for each interrupt target. Compare HB's boot path and HI's IE transitions, with hardware capture for unknown effects. |
| Compatibility and determinism | With owner-supplied media referenced by corpus hash, trace only ordered metadata such as PC, transfer addresses, direction, flags, timestamps, and frame hashes. Retail memory-test access patterns and reference emulator traces can identify divergences. Run with polling executed, snapshot around a pending request and repeat with varied emulator timeslice boundaries. Keep oracle data free of game bytes and memory dumps. |

Exodus was checked through the repository tree at
`RogerSanders/Exodus@08f388f77040af28d16d44fdfbddb73252953161` and its
Mega Drive module inventory. No SSP1601 core or SVP cartridge
implementation was found. No evidence was found for a complete Samsung
programming manual in the desk archive (the five-page product sheet is
the available vendor source), a calibrated host-control lane trace, or
a complete per-instruction silicon timing table. The archived project notes
archive search also found no additional primary trace for those gaps.

## Revision history

| Date | Author | Change |
| --- | --- | --- |
| 2026-11-30 | Codex (gpt-6.2-sol), S45 | Initial draft. |
| 2026-11-30 | opus-5.5, review R45 | Verified against cited sources (review). Re-keyed T to its final 2008-02-06 revision, which resolves the A/AL divergence and gives the ST5→EXT0/1, ST6→EXT2/3 pin split. Made the per-pair split the baseline port map and corrected HE `hw-measured` scope for EXT1/EXT2. Restated OP as saturation-versus-suppression. Downgraded cell-arrange permutations to `single-source` and recorded F's different permutation. Added the modifier-mnemonic clash, P's blind-operand rule, the PMC single-half lead, raster-model limits, the datasheet's writable program memory, HP's /DTACK and /LWR wiring, the raw EXT0 interrupt-enable lead and ares' MOD F and condition-pin gaps. Fixed SM, AS and line citations. Reframed idle detection as registered-hack-only. Filed U-0190 to U-0196. |
| 2026-12-06 | Codex, HACK-0010 | Added retail and beta IROM traces, the observed candidate image identity, and the compatibility bootstrap. |
