<!-- SPDX-License-Identifier: MPL-2.0 -->
# Tomy Pyūta Jr. hardware and reuse

- **Date** 2026-12-27
- **Scope** Japanese Pyūta Jr. (TP 2001, 1983), its panel, paired controllers and ROM cartridges. The computers below explain the differences a shared family must preserve. Only the Jr. is a launch target. \[J, H, L]
- **Status** Initial research for family `pyuta`. The [plan](plan.md) proposes the decisions and tickets. No family ADR, reference row or unknown range has been assigned here.

**Provenance.** TI manuals, Tomy packaging and manual scans, board photographs,
published observations and three pinned implementations. This is a source
survey. No firmware or cartridge image was used and no board or emulator was run.

**Confidence** follows [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).
`official` covers the manufacturer's specific claim, `single-source` a named
account or model, and `unknown` an unsettled physical detail. Agreement is
identified by source. Unless explicitly tagged otherwise, implementation
observations are `single-source` per named model. Shared descriptions and models
with uncertain ancestry do not establish `consensus`. None of our proposed
vectors is a `hw-measured` result. Arithmetic inherits the evidence for its
inputs. The implementation choices below are proposals.

## 1. Console and computers

The Jr. boots its own 16 KiB system ROM. A game can use a pair of disc
controllers **and** the twelve keys on the unit. With the slot empty the owner
can still draw pictures and edit sprites. The chip photograph identifies a
TMS9995NL, TMS9918ANL and SN76489AN. The same three parts appear in the
computer descriptions. The important differences for emulation are the ROM
sockets, cartridge decode and how software reads the controls. \[J, P, K, T,
M6] (`single-source` per photographed board, sizes cross-checked against MAME).

| Machine | Firmware and input | Slot and other connections | Evidence |
|---|---|---|---|
| Pyūta, Japan, 1982 | One 32 KiB ROM, Japanese prompts, katakana, G-BASIC, GRAPHIC and a full keyboard. The separate BASIC-1 expansion differs from the Mk II cartridge. | Keyboard and sticks through the computer interface. Cassette and expansion facilities, RF and separate A/V. Original slot needs the Game Adaptor for 32 KiB games. | \[P, T, H, L, M6] `single-source` |
| **Pyūta Jr., Japan, 1983** | One 16 KiB ROM. The photographed version displays 2.2, English menus and a cursor-driven MONITOR. No BASIC or G-BASIC. Separate colour selectors and cursor keys. | Direct 32 KiB cartridge support. One front controller socket, RF output, optional TP 2501 Data Recorder Interface in the cartridge slot. No built-in tape jack or full keyboard. | \[J, L, M6] `official` for the manual p. 15 connections and box claim, otherwise `single-source` |
| Tomy Tutor, US, 1983 | The reference set has 32 KiB of system ROM including English GBASIC, plus 16 KiB of BASIC. Keyboard with 55 keys and space. | BASIC and cartridge compete for the upper window. Cassette, expansion, composite A/V and RF. Game Adaptor required for 32 KiB games. | \[T, H, D, L, M2, M6] `single-source` for the US configuration |
| Pyūta Mk II, Japan, 1984 | Improved keyboard, lowercase and English GBASIC. The documented unit has the Tutor v2.3 first ROM (32 KiB) and no second ROM socket. The BASIC menu entry remains. BASIC-1 comes on a cartridge. | Direct cartridge mapping including 32 KiB games, tape connection and RF only for TV. Selecting BASIC with no BASIC cartridge reportedly restarts the machine. | \[K, H, L] `single-source` |

Two details qualify the MAME introduction \[M1]. The first
Pyūta has **G-BASIC** even without Tutor BASIC. The photographed Mk II lacks
the Tutor's second ROM despite the menu. There is no separate Mk II set in
\[M6]. The US set does not establish a configuration for every regional Tutor.

## 2. Clock tree

The Jr. photo shows a crystal marked 10.738. Use **10,738,635 Hz** as the
nominal input to the CPU and VDP, as in \[M5]. TI specifies that crystal for
the VDP. The Tutor hardware account describes a common source. ePyuTa rounds
the processor rate to 10.7 MHz and the frame rate to 60 Hz. Its PSG rate agrees
with MAME. \[J, T, V §3.6, E2] (`official` chip ratios, `single-source` board
rate, `unknown` initial phase and exact nets).

| Interval | Nominal rate or duration | Ticks on the proposed 161,079,525 Hz grid | Basis |
|---|---:|---:|---|
| Oscillator period | 10,738,635 Hz | 15 | \[M5, V §3.6] |
| TMS9918A dot | 5,369,317.5 Hz | 30 | input ÷ 2 \[V §3.6] |
| PSG input | 3,579,545 Hz | 45 | input ÷ 3 \[M5, F2, V §3.6] |
| TMS9995 CLKOUT | 2,684,658.75 Hz | 60 | input ÷ 4 \[C p. 55] |
| CPU timer step when enabled | 4 CLKOUT | 240 | \[C p. 13] |
| PSG tone counter step | 16 PSG inputs | 720 | \[S p. 2] |
| NTSC line | 342 dots, 171 CLKOUT | 10,260 | \[V table 3-3] |
| NTSC field | 262 lines, 44,802 CLKOUT, about 59.92274 Hz | 2,688,120 | \[V table 3-3] |

The VDP's output named CPUCLK runs at one third of the crystal frequency.
The 9995 has its **own** divider. A line therefore contains 228 PSG input
periods and 171 processor clocks. Instruction throughput further depends on
where the code and workspace live and on READY.

## 3. TMS9995

The following chip rules are `official` for the cited TI data manual \[C].
Addresses are hexadecimal byte addresses unless marked CRU. TI numbers bits
from the most significant end. Masks below use their numeric values.

1. **Workspace.** PC, WP and ST are processor registers. WP is even.
   R0 through R15 are words in memory at WP plus twice the register number.
   A register access can therefore touch the board. A register byte operand
   occupies the high byte. Word accesses clear the low address bit. R11
   receives the BL return address, R12 supplies the CRU base, and R13–R15 in
   the new workspace hold the old WP, PC and ST on a context switch.
   RTWP restores them. \[C pp. 1–2, 5–8, 32, 42–46]
2. **Bus.** An external word needs consecutive even high-byte then odd
   low-byte transfers on the eight data lines. A byte needs only its own
   address. IAQ identifies opcode acquisition. HOLD cannot split a word or
   a CRU bit. TI describes an internal word as one externally visible memory
   cycle, ignoring READY. The read data pins float and write data is
   unspecified. Follow that manual's memory strobes, with no external data
   responder for these addresses. Check MEMEN on the fitted part under Q1.
   \[C pp. 8–12, 29, table 5]
3. **Timing.** Count CLKOUT cycles. The next opcode can be fetched before
   the current result is stored. Preserve that word across a self-modifying
   write. Apply operand address costs per operand and waits per external byte.
   For example, register-to-register word addition takes four clocks entirely
   on chip, five with external code and internal workspace, eight with both
   external, before waits. One wait per external byte makes the latter two
   seven and sixteen. Keep the two unsigned multiply timings in TI table 9
   separate by silicon revision. \[C pp. 47–53, tables 8–11]
4. **READY.** An external memory, CRU or external-instruction cycle can
   extend one CLKOUT at a time while READY is low. External CRU needs at
   least two clocks per bit. Automatic first wait applies only to external
   memory. TI describes READY **high** at reset release as enabling it
   (pp. 13–14, figs. 13–14). MAME uses **low** to enable it and its Tomy
   driver requests no automatic wait \[M2, M7] (`single-source`). Keep TI's
   pin interpretation separate from the proposed zero automatic waits on the
   board. To reproduce that baseline with TI's rule, sample READY low at
   release and let it rise before the first transfer sample. The actual Jr.
   reset strap is `unknown`.
5. **Internal storage.** The 256 bytes are **252** at `$F000–$F0FB` and
   **four** at `$FFFC–$FFFF`. Those four hold the writable NMI vector.
   `$FFFA–$FFFB` is the decrementer. The gap between the two RAM areas is
   external except for that counter. \[C fig. 2, pp. 12–13, 17]
6. **Decrementer.** A word write loads the reload value and live count.
   A read returns the live count. Zero disables counting. With FLAG1 set,
   FLAG0 clear selects every fourth CLKOUT, FLAG0 set selects falling
   INT4/EC edges and takes away level 4. Reaching zero latches level 3 and
   reloads. TI leaves the other byte of a byte write unspecified. MAME
   reports the written byte on both halves \[M7] (`single-source`). Use that
   reproducible result pending a part-specific test. \[C pp. 12–13, 20, 26]
7. **CRU.** There are 32,768 serial bit addresses in a separate space.
   Convert a software base to a pin address by shifting R12 right one.
   TB, SBO and SBZ add a signed eight-bit bit displacement. LDCR sends and
   STCR receives low bit first at increasing addresses, count zero meaning
   16. Counts 1–8 use a byte, 9–16 a word. In software notation successive
   bits differ by two. `$1EE0/$1EE2` select counter mode and enable,
   `$1EE4/$1EE6/$1EE8` read pending levels 1, 3 and 4, and `$1EEA–$1EFE`
   provide eleven user flags. `$1FDA` is the MID flag. Setting it through
   CRU alone does not trap. Internal CRU ignores READY. \[C pp. 20–26, 43–44]

### Interrupts in priority order

Each vector holds WP then PC. The last column gives the minimum ST interrupt
mask for acceptance and the new mask. RESET can interrupt an instruction.
Normally decide between instructions and allow the handler's first instruction
to run before the next interrupt. A pending NMI can follow MID before that
first instruction. RESET clears ST, pending latches, FLAG0, FLAG1 and MID.
\[C pp. 15–20, table 2 and fig. 17] (`official`).

| Source | Vector | Mask before → after |
|---|---|---|
| RESET | `$0000` | any → 0 |
| Macro instruction detection (MID) | `$0008` | any → 1 |
| NMI | `$FFFC` | any → 0 |
| INT1 | `$0004` | ≥1 → 0 |
| Arithmetic overflow, if implemented and enabled | `$0008` | ≥2 → 1 |
| Decrementer | `$000C` | ≥3 → 2 |
| INT4 in timer mode | `$0010` | ≥4 → 3 |

INT1 and INT4 can latch a pulse. Servicing the corresponding level clears
its latch. MID sets its own flag so software can distinguish the shared
vector. TI warns that overflow interrupt generation was inoperative on the
parts covered by this edition. Preserve arithmetic status and start with
overflow trapping disabled, as in \[M7]. The Jr. mask revision is `unknown`.
\[C pp. 5, 15, 18–20, 47]

## 4. Board decode

This is a proposed Jr. bus contract. Each device responds to a byte strobe.
A word at `$E000` visits `$E000` and `$E001`, never `$E002`. Keep memory and
CRU distinct even when a debugger displays the same hexadecimal address.
\[C pp. 9–10, 21, M3, E1]

| CPU memory | Read | Write | Evidence and confidence |
|---|---|---|---|
| `$0000–$3FFF` | Jr. system ROM, including reset vectors | ignored | \[M3, M6, J] `single-source` for extent |
| `$4000–$7FFF` | low half of a 32 KiB cartridge, otherwise empty on Jr. | ROM | \[M2, E1, F1] agree on large carts, empty bus `unknown` |
| `$8000–$BFFF` | standard cartridge or upper half of a 32 KiB cartridge | ROM | \[M2, E1, F1] agree on windows, see §6 |
| `$C000–$DFFF` | unpopulated on base machine | ignored | \[M3, E1, L] `single-source` for Jr. expansion limits |
| `$E000` | buffered VRAM byte | VRAM data | \[M3, E1, V §2.1] |
| `$E002` | VDP status and acknowledgement | VDP control byte | \[M3, E1, V §2.1] |
| `$E100–$E1FF` | `$E110` returns zero in the models | computer ROM selection at `$E108/$E10C` disputed on Jr. | \[M2, E1, F1, D] `unknown` decode, see §6 |
| `$E200` | no PSG read port | SN76489AN data | \[M3, E1, F2, S pp. 3–5] |
| `$E800/$EA00/$EC00/$EE00` | controllers and panel, §5 | no base-console function established | \[M3, M4, E1, F3] |
| `$F000–$F0FB`, `$FFFA–$FFFF` | CPU internal | CPU internal | \[C fig. 2] `official` |
| Other addresses including `$F0FC–$FFF9` | undriven value unresolved | no established target | \[E1, M2, M3] `unknown` |

For shared VDP and PSG addresses the independent checks are the same in
\[M3] and \[E1]. Treat the decode as `single-source` per model until reference
independence is established. Start with `$FF` for holes per ePyuTa. Neither
a host allocation's fill nor a debugger read in MAME measures open bus.
Do not add odd aliases, extra RAM, a printer or a built-in recorder on the
strength of the Tutor map.

### Video

The pictured **TMS9918ANL** produces composite video for the RF modulator.
Choose the 9918A. MAME configures a 9928A, also 262 lines but with component
outputs. ePyuTa selects the 9918A. MiSTer uses an enhanced F18A, so it is a
wiring comparison only. Fit 16 KiB of private VRAM. The CPU reaches it through
the two ports. \[J, M5, E2, F1, V §§1, 3.1, 3.6, R1] (`single-source` board
identification and capacity per source, `official` signal distinction).

1. Send the low byte to `$E002` first. The next byte supplies the high six
   address bits and the read/write choice, or selects a register with
   `$80` plus its index and uses the first byte as the value. Read setup
   starts a prefetch. Data accesses advance the 14-bit address through
   `$3FFF` and back to zero. A status read also cancels a partial pair.
   Let the VDP service VRAM slots. The 2–8 µs graphics access budget is a
   software spacing constraint. It does not establish a board wait generator.
   \[V §§2.1.1–6, table 2-2, R1] (`official`, shared model for early strobes).
2. Graphics I and II and Multicolor use a 256 × 192 active area. Text uses
   40 six-dot columns. Preserve the 32 sprite entries, four per line limit,
   fifth sprite flag and index, and coincidence flag. Status masks are
   `$80` frame, `$40` fifth, `$20` coincidence, `$1F` index.
   \[V §§2.2–2.4, table 3-3] (`official`).
3. Frame pending latches at the end of active display independently of R1
   interrupt enable (`$20`). Both together pull INT low. A status read returns
   the old flags and acknowledges them. CPU interrupt entry alone does not.
   \[V §§2.1.6, 2.3, R1] (`official`). None of \[M5, E2, F1] shows a VDP
   route to INT1, INT4 or a CRU input. MiSTer leaves INT1 inactive and
   reserves INT4 for tape, as the Tutor account does for INT4 \[D]. Model
   status polling and expose the pin to tracing. Leave the CPU connection
   open pending a Jr. continuity test (`unknown`). Never borrow Coleco NMI.
4. **Port timing depends on the bus.** In the current shared chip, a quarter
   dot is one q. The access timestamp is the end of a four-T-state Z80 I/O
   cycle, 18 q after T2 begins. Relative to that timestamp, a VRAM write
   first qualifies for a slot after 10 q and a read after 19 q. The
   overspeed rules and the 9918A's 15 q and 21 q frame-flag read boundaries
   use that convention too. The latter delimit a window in which a read
   can clear a newly set flag without returning it. \[R1] (existing model,
   fitted position, evidence from MSX). A no-wait 9995 byte lasts **8 q**
   in total (§2). Its VDP select, sampling and release offsets are
   `unknown` on Jr. \[C pp. 9–10, Q10]. A plain substitution of the CPU
   cycle end would import Z80 timing into both VRAM and status reads.

### Sound

Write a byte at **`$E200`**. Bit 7 set selects one of eight registers using
bits 6–4 and supplies a low nibble. A continuation supplies six high bits
of a tone period. Each of three square waves toggles after a 10-bit period
of counter steps, giving 3,579,545 / (32 × period) Hz for nonzero periods.
The noise source uses periodic or white feedback and a shift rate from
input ÷ 512, 1024, 2048 or tone 3. Each channel has 2 dB attenuation steps
and code 15 mutes it. Route the mono sum to both host channels. \[S pp. 2–4,
M3, E1, F2, R2] (`official` format and dividers, `single-source` per board
model, host routing proposed).

**READY is a separate question from automatic wait.** TI specifies an
open-collector output that goes low on selection and releases after about
32 PSG inputs \[S pp. 4–5, fig. 1] (`official`). That interval spans about
1,440 grid ticks or 24 CLKOUT periods. It is not a fixed number of extra CPU
waits. MAME and ePyuTa do not feed a PSG wait back to this processor
\[M5, E1, E2]. MiSTer samples READY through a flip-flop on CLKOUT \[F1, F2]
(`single-source`). Prefer this explicit connection provisionally. At the
write strobe deliver the byte once, keep the transfer pending and test the
sampled line at the CPU's READY points. Advance the other clocks meanwhile.
Record the estimated busy interval and synchronizer phase separately. A Jr.
trace must settle the connection, first sample and release edge (`unknown`).

## 5. Controls

Tomy's manual p. 15 depicts a single plug serving two handsets. The panel
is on the console. The paired disc controllers have four direction contacts,
allowing diagonals, plus SL and SR each. There are no separate SEL or PAU
keys in the panel photograph. The two COLOR SELECT switches are independent
of the cursor arrows. \[J, L, T] (`official` layout, `single-source` switch
details). The published **Tutor** connector measurement gives pins 1 and 2
as player selects, 3 and 4 as SL and SR, 5–8 as down, left, up and right,
and 9 unused. Diodes isolate each controller. This is a lead for probing the
Jr., whose connector continuity remains `unknown` \[T, joystick diagram].

**Jr. memory reads**, active high. The table gives a test for each single
closure. Idle is zero and bits 0–1 are unused in these models. Combine
closures with bitwise OR within the selected row.

| Mask | `$E800` player 1 | `$EA00` panel | `$EC00` panel | `$EE00` player 2 |
|---|---|---|---|---|
| `$04` | SL | ENTER | COLOR SELECT left | SL |
| `$08` | SR | PALLET | COLOR SELECT right | SR |
| `$10` | Down | MODE | Cursor left | Down |
| `$20` | Left | MONITOR | Cursor up | Left |
| `$40` | Up | 1 | Cursor down | Up |
| `$80` | Right | 2 | Cursor right | Right |

- **Panel** \[J, M3, M4, E1, F3]. The key legends are visible. All three
  models agree on these two rows. Use the spelling PALLET on the unit.
- **Handsets** \[E1, F3] (`single-source` ePyuTa for electrical masks,
  corroborated by MiSTer, including the SL/SR names in its documentation).
  MAME leaves the outer rows empty \[M4]. This makes it a poor oracle for
  difficulty selection. MiSTer also lets player 1 drive panel keys. Keep
  that host convenience out of the electrical model. A useful test holds
  P1 up, right and SL (`$C4`) and P2 down and SR (`$18`) with both panel
  rows clear. The masks above predict these values.
- **Computer comparison** \[D, G, M3, M4, E1] (`single-source` per model).
  The Tutor's 64 CRU positions are `$EC00–$EC7E` in steps of two, physically
  `$7600–$763F`. Player 1 shares row 4, player 2 row 5. Take `$EC40` or
  `$EC50` and add twice the bit number in the handset byte above, so P1's
  six inputs occupy `$EC44–$EC4E`, P2's `$EC54–$EC5E`. For example P1's
  buttons overlap O and P. MON, RT and MOD use `$EC66/$EC68/$EC6C`.
  Tutor tape input is CRU `$ED00`. MAME changes only the program map for
  the Jr. and retains the computer CRU handler. Whether any external CRU
  aliases actually respond on the Jr. is `unknown`. Do not equate a memory
  read of `$EC00` with a CRU test there.

## 6. Firmware, cartridges and library

### Boot policy

Require a user-supplied 16,384-byte system image for the Jr., including
cartridge boots. Start at the reset vector, with no BASIC substitute,
injected cartridge entry or simulated monitor. Permit the empty slot.
The reference Jr. image has SHA-1
`eebdc5c37d3b532edd5e5ca65eb785269ebd1ac0` and CRC32 `2ca37e62`
\[M6] (`single-source` catalogue identity). A photograph of the 2.2 screen
does not by itself identify that hash. Keep the 32 KiB Pyūta, 32 + 16 KiB
US Tutor and any Mk II firmware in separate profiles. Report missing,
wrong-size and unrecognised firmware distinctly. Identify media by digest
and length. Keep all original bytes, extracted assets and dumps external.

### Cartridge boards

| Board | Visible bytes on Jr. | Test at the boundaries | Confidence |
|---|---|---|---|
| 8 KiB ROM | `$8000–$9FFF`, repeated at `$A000–$BFFF` provisionally | compare `$8000/$A000` and `$9FFF/$BFFF` | `single-source` ePyuTa mirror \[E1]. MAME's 16 KiB window alone proves no alias. |
| 16 KiB ROM | `$8000–$BFFF` | distinguish both halves, leave `$4000` empty | \[M2, E1, F1] agreement on linear layout |
| 32 KiB ROM, sold as 3-D | `$4000–$BFFF`, file offset `$4000` at CPU `$8000` | distinct bytes on either side of `$7FFF/$8000`, unchanged reset ROM | \[M2, E1, F1, L] agreement on linear layout, `single-source` for direct slot support |

**Selection.** On the US Tutor a write at `$E108` restores the internal
ROMs and `$E10C` selects the cartridge. MAME applies these switches to the
Jr. too. ePyuTa requires an extra BASIC ROM for them to act. MiSTer keeps
the cartridge visible for the Jr. regardless of that latch. Prefer the
latter fixed mapping for the Jr. (`single-source` ePyuTa, corroborated by
MiSTer). Compare reads across both writes on physical hardware. The Tutor
account's alternate boot proposal involving `$E100` and `$42` at `$E110` is
unconfirmed. No alternate boot overlay is proposed. Similarly, the reported
Tutor header families `$55`, `$66` and `$AA` describe firmware recognition,
not a safe universal file test. \[D, M2, E1, F1]

**Compatibility.** Tomy advertised shared Pyūta game cartridges (box back,
item 8, \[J], `official`). The manual even supplies a character conversion
table for Japanese games using missing kana. The photographed Jr. runs
*Hyperspace* and uses ENTER for RT. The catalogue reports US 8100/8200
compatibility and names the keyboard-dependent *Car-Azy Racer* as a
counterexample in the 8300 series. MiSTer describes SL/SR for amateur/pro.
MAME's warning about missing A/P keys must be read alongside its empty
controller rows. Test boot, text, difficulty selection and actual control
separately. \[J, L, F3, M1, M4] (`single-source` observations).

**Catalogue baseline.** Counting software entries by image length in \[M8]
gives 32 sets, **24 × 8 KiB, 5 × 16 KiB and 3 × 32 KiB**. This includes
two Mahjong sets and regional variants. The Japanese numbered list goes
from 001E to 026E. The last three are *Rescue Copter*, *Baseball* and
*Battle Fighter*. Treat the list as preserved sets, not a census of unique
games or a pass count. Its introductory list credits \[L], so those lists
form one source. Suggested external probes, all SHA-1 \[M8] (`single-source`):

| Probe | SHA-1 | Reason |
|---|---|---|
| Hyperspace | `4ff240e6d583c67565a4c857a40e05fe4e826a3f` | 8 KiB US game with a published Jr. observation |
| Mr. Do! | `93d1c17c5edd44f27c28cde88a68f609b77feb0c` | 16 KiB Japanese game |
| Battle Fighter | `acb478e71f771854827217dd95472572759cb9d8` | 32 KiB addressing |
| Car-Azy Racer | `1896464c91dd7549b2b3059fde1ff987c13ad11a` | distinguish keyboard dependency from a bad boot |

Keep later hardware separate. The Parallel Computer RAM & ROM design is
reported to provide ROM at `$4000–$5FFF` and `$8000–$BFFF` and only the
`$6000–$7FFF` RAM segment on Jr. The 2M MegaROM banks the upper window.
Neither establishes base RAM, retail bank switching or a generic 24 KiB
image format. Defer these and the TP 2501 until their connector and decode
are specified. \[L, Third-Party Hardware] (`single-source`).

## 7. What TopEmu already has

Source survey at `34fae6dddc09aebd9e27c32ef57a6676b628dbb6`. The reuse
assessment is based on interfaces and layouts, **unverified** by a build.

| Component | Proposed use | Evidence |
|---|---|---|
| `top-vdp` (Rust path `top_vdp::ti`) | Reuse `TiVdp`, `TiPart::Tms9918a`, 15 ticks per input, the raster, VRAM and decoded `PortAccess` operations. Use `peek_status` for inspection and `irq_asserted` for the pin. Qualify port timing separately as described below. | \[R1] |
| `top-psg` | `Psg::power_on`, `PsgConfig` with `Variant::Sn76489A`. Advance in board ticks with `advance_master_ticks`, write once with `write`. Keep the READY deadline on the board. The chip already divides the 45-tick input. | \[R2, R3] |
| `top-audio` and field output | Integrate `output_milli` with `PsgMixer` and the PSG-only route at 48 kHz. Deliver native fields with `SourceId::DiscreteTiVdp`. | \[R3, R4] |
| `top-time`, `top-bus`, `top-state`, `top-core` | Existing `DomainId::Md` rate, one master, one pending transfer, separate memory and CRU decode, exclusive cuts and tracked memory. | \[R3, R4] |

**Shared chip work.** Give the TI port interface an explicit timing
reference for read and write select edges, data sample and release. Keep
the current Z80 convention as the existing callers' default. Derive slot
eligibility, overspeed windows and status sampling in the same time
coordinates. Use the 9995 bus waveforms as provisional inputs until Q10
is measured. Do not shift the whole VDP forward to a future Z80 cycle end
or apply a second delay in the board. Preserve pending edges across cuts.
Prove existing SG-1000, SC-3000 and Coleco results unchanged. Review this
shared interface in the ADR and version any changed persisted layout.
\[C figs. 9–10, R1, R3]

**Three new crates.** `top-tms9995` is a chip with a resumable external
interface. Keep video, media and Tomy constants out of it. A Geneve can use
the same processor at 12 MHz. The TI-99/8 needs an MP9537 variant with the
internal RAM and decrementer absent \[M9] (`single-source`). These are future
reuse cases. `top-pyuta` owns the family profile, decoder, controller wiring,
cartridge and ROM sockets. `top-machine-pyuta` owns the chip instances, bus,
line sampling, event order, output and kernel assembly. Follow the layer split
in \[R3] without a dependency on another family.

**Kernel gaps.** None identified for the base console. The VDP timing work
is at the chip and assembly boundary. A CRU bit is a
processor bus operation. A stretched transfer can retain its effect tick,
sample and completion in the assembly. Prove that a cut can interrupt either
byte of a word, a CRU string and a PSG wait before closing this question.
Existing Coleco code demonstrates the grid, output and transaction lifecycle.
The 9995 protocol needs its own tests \[R3, R4].

### Savestate layout proposal

Choose the tag, instance paths, chunk IDs and epoch in the family ADR.
The following responsibilities leave all new identifiers open. Follow \[R4, R5].

| Owner | State needed at an exclusive cut |
|---|---|
| Shared CPU | WP, PC, ST, opcode and prefetch validity/address, execution phase, operand temporaries, outstanding byte or CRU bit, shift data/count, flags, request latches, decrementer preload/count/prescaler, reset/idle/hold and auto-wait state. Include the 256 RAM bytes once. |
| Shared VDP and sound | Existing `TIVD` v2 scalars and 16 KiB tracked VRAM block, including pending service through the scalar state. Existing `PSG ` v2 covers latch, dividers, levels and noise. |
| Board and slot | Time, in-flight transaction and whether its strobe took effect, sampled pins and deadlines including READY, reset phase, decoder state and any mutable cartridge selection. Static board kind and immutable images belong to identity. |
| Controls and output | Both handsets, panel, queued transitions and order, PCM sample index, integration time and partial area. Retain the state needed to reproduce the next field and sample, never host handles. |

Bind machine identity to model, configuration, behaviour epoch, firmware
digest and ordered media identities, including the empty slot. Validate times,
paths and media before applying a restore. Append the new CPU layout to
`schemas/shared.lock` and family layouts to `schemas/pyuta.lock`. Reuse the
existing video layout registered in `schemas/sms.lock` and sound layout in
`schemas/shared.lock`. Do not move or duplicate them. Add standalone identity
and file round trips under `crates/top-systems/tests/standalone_ids/pyuta.rs`.
Later incompatible changes require an appended version or epoch change.

## 8. Proposed reference rows

For a later decision in [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).
Manufacturer material governs the specific part or board it describes.
Tag reference-dependent expectations `single-source` with the model name.
Use the full pins below.

| Scope | Reference | Then compare with |
|---|---|---|
| Tomy Pyūta Jr. (`pyuutajr`), Pyūta (`pyuuta`) and US Tutor (`tutor`) | MAME \[M1–M8] for firmware sets, memory strobes and catalogue. Use **ePyuTa** \[E1–E2] for the Jr. handsets, 8 KiB alias and fixed cartridge mapping. Use **TomyTutor MiSTer** \[F1–F3] for the provisional PSG READY route. | Compare all three on the disputed rows and gates. Use Tomy material and the photographed Jr. \[J] for physical part, panel and compatibility evidence. Mk II comparison only. |
| TMS9995 | TI data manual \[C], then MAME \[M7] for undocumented behaviour. Use the TI reset polarity pending a silicon test. | Compare architectural outcomes against independent vectors derived from TI examples. Keep shared VDP and PSG contracts \[R1, R2]. |

Use the Jr. firmware identity above, NTSC and stock ROM boards. Disable
MiSTer RAM additions and select the four-sprite limit. Log any convenience
bindings. Compare at observable bus boundaries with the same input sequence.
The FPGA's CPU and enhanced video implementation and ePyuTa's rounded clock
exclude them as cycle goldens. No comparison run is claimed.

## 9. Open hardware questions

All physical answers below are `unknown`. The local labels are for the
[plan](plan.md), pending a range and individual [ledger](../../unknowns/README.md)
entries. Each row gives the impact, interim evidence and a discriminating test.

| Key | Impact and interim evidence | How to settle it |
|---|---|---|
| Q1 | High. Clock phase, internal bus strobes and automatic waits affect bus traces. TI and MAME disagree on reset READY polarity \[C pp. 12–14, 29, M2, M7]. | Record RESET, READY, CLKOUT, IAQ and MEMEN through the first vector reads. Compare MEMEN and byte intervals on ROM and on-chip execution. Test both straps on a socketed CPU rig. |
| Q2 | High. No confirmed Jr. route for VDP INT, NMI or external CRU sense \[M5, E2, F1, D]. | Trace continuity, enable frame IRQ, poll internal request flags and observe INT1/INT4, CRUIN and vector fetches before and after a status read. Keep event mode off. |
| Q3 | High. Sound stall and release phase change the speed of write loops. Only the FPGA models the return path here \[S, F1, F2, M5, E2]. | Capture PSG CE, WE, READY, CPU READY and CLKOUT on consecutive writes at different phases. Compare completion and following fetch. |
| Q4 | High. Pad polarity, SL/SR order, P2, diagonal isolation and CRU aliases \[J, T, M4, E1, F3]. | Read all four memory rows and the computer CRU range at rest and for each switch, both buttons, diagonals and simultaneous players. Repeat with the plug removed. |
| Q5 | High. Slot select, 8 KiB alias, unoccupied sockets, odd port aliases and undriven values \[M2, M3, E1, F1, D]. | Use addressed patterns in synthetic boards, sweep boundaries before and after both select writes, vary prior bus data and observe chip selects including odd addresses. |
| Q6 | Medium. Overflow trap availability, decrementer byte writes and interrupt coincidences depend on silicon \[C pp. 13–20, M7]. | Identify the part revision. On a test rig vary both byte lanes, FLAG0/1 and competing requests. Record count, vector and saved ST. |
| Q7 | Medium. Exact firmware revisions, power-on RAM, controller-dependent prompts and Japanese text \[J, L, M1, M6]. | Hash authorised images locally, compare repeated cold starts and record menu, input and gameplay outcomes by hash and board revision. |
| Q8 | Medium for expansions. TP 2501 tape signaling, RAM cartridge selects and MegaROM latch \[J, L, D]. | Trace each identified peripheral separately. Check slot lines, accessible ranges and tape interrupt gating before adding a profile. |
| Q9 | Low. RF audio gain, filtering and colour transfer \[J, S, V §3.6]. | Measure level steps and test colours before modulation and at the receiver. Keep presentation choices separate from chip state. |
| Q10 | High. Jr. VDP select and CPU sampling offsets can change lost writes, read-ahead and frame polling. The current model uses a Z80 time reference \[C figs. 9–10, V §2.1, R1]. | Sweep adjacent accesses and status reads across frame start. Capture CLKOUT, DBIN, WE, VDP read/write selects, INT and data. Align CPU sample and VRAM service separately, including a wait. |

## References

### Manufacturer sources and preservation

- \[C] Texas Instruments, [TMS9995 16-Bit Microcomputer Data Manual](https://ftp.whtech.com/datasheets%20and%20manuals/Datasheets%20-%20TI/TMS9995.pdf), 64-page scan at WHTech. Printed pp. 1–2, 5–26, 28–30, 31–53 and 55. Printed p. 1 is PDF page 5.
- \[V] Texas Instruments, [TMS9918A/TMS9928A/TMS9929A Video Display Processors Data Manual](https://peacockmedia.software/tms/TMS9918datasheet.pdf), 1982, §§2.1–2.4, 3.1 and 3.6, especially pp. 2-4, 2-5, 2-11 and 3-8.
- \[S] Texas Instruments, [SN76489AN Digital Complex Sound Generator](https://map.grauw.nl/resources/sound/texas_instruments_sn76489an.pdf), PDF pp. 2–5, tables 1–4, data transfer fig. 1 and pin 4.
- \[J] Tomy, [Jr. manual, §3 p. 15](https://www.floodgap.com/retrobits/tomy/pyuuta/pyujrmancomp.gif) and [box back](https://www.floodgap.com/retrobits/tomy/pyuuta/pyujr-boxback.jpg), preserved by Cameron Kaiser. His [Jr. survey](https://www.floodgap.com/retrobits/tomy/pyuuta/pyuutajr.html) includes [panel](https://www.floodgap.com/retrobits/tomy/pyuuta/pyujr-portrait.jpg), [motherboard](https://www.floodgap.com/retrobits/tomy/pyuuta/pyujr-mainboard.jpg), rear ports, manual table and screenshots from a composite-modified Jr.
- \[H] Kaiser, [History of the Pyuuta](https://www.floodgap.com/retrobits/tomy/pyuuta/history.html), model chronology, and [General Information](https://www.floodgap.com/retrobits/tomy/general.html), features, keyboard and US launch.
- \[P] Kaiser, [The Original Pyuuta](https://www.floodgap.com/retrobits/tomy/pyuuta/pyuuta1.html), motherboard, expansion and G-BASIC screens.
- \[K] Kaiser, [The Tomy Pyuuta Mk II](https://www.floodgap.com/retrobits/tomy/pyuuta/pyuuta2.html), opened unit, BASIC-1, cassette manual page and ROM capacity correction.
- \[T] Kaiser, [Tutor Hardware and Schematics](https://www.floodgap.com/retrobits/tomy/hardware.html), RAM, CPU, VDP, ROMs, custom logic, ports and [Jens-Eike Hartwig's controller pinout](https://www.floodgap.com/retrobits/tomy/tomyjport.gif). The hardware account describes the US Tutor. No Jr. schematic was available in these sources.
- \[D] Kaiser, [9918/9995 Memory Maps](https://www.floodgap.com/retrobits/tomy/mmap.html), “What the 9995 sees”. MAME credits this account. Count it once.
- \[G] Kaiser, [GBASIC keywords](https://www.floodgap.com/retrobits/tomy/gbkeyw.html), KEY, button values and keyboard overlaps.
- \[L] Kaiser, [Tomy Tutor Cartridge, Software and Peripherals Catalogue](https://www.floodgap.com/retrobits/tomy/carts.html), TP 2001/2501, Joy Controllers, Game Adaptor, Third-Party Hardware, Japanese 3-D and US 8100/8200/8300 sections.

### Pinned comparisons

All M references use [MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`](https://github.com/mamedev/mame/tree/43299ee947b34307404b8c726a19cefd1357d1ad).
M1–M6 refer to [`src/mame/tomy/tutor.cpp`](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/tomy/tutor.cpp).

- \[M1] `tutor.cpp:4–24,69–77,162–167` family descriptions, provenance and controller caveat.
- \[M2] `tutor.cpp:251–290,320–393` initial windows, reset, select and high reads.
- \[M3] `tutor.cpp:292–317,395–454,560–610` CRU, cassette and both decoders.
- \[M4] `tutor.cpp:612–629,662–749` computer overlaps and Jr. rows.
- \[M5] `tutor.cpp:751–792` clocks, devices, cartridge list and map inheritance.
- \[M6] `tutor.cpp:798–820` system ROM identities and set names.
- \[M7] [`src/devices/cpu/tms9900/tms9995.cpp`](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/cpu/tms9900/tms9995.cpp)`:69–84,182,1361–1377,1678–1684,1940–1965,2346` prefetch limits, wait sense, timer, byte writes and overflow.
- \[M8] [`hash/tutor.xml:6–38,82–493`](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/hash/tutor.xml) list provenance and set sizes. Probe hashes at lines 221, 335, 131 and 156 respectively.
- \[M9] `src/mame/ti/ti99_8.cpp:20–24,686–688`, `src/devices/cpu/tms9900/tms9995.h:58,82–83,407–415` and `src/mame/ti/geneve.cpp:45–54,1203–1207`, CPU variants.

E references use Toshiya Takeda's ePyuTa in [Common Source Code Project at `2f350e59869ad52293c768e08dd1e6137001486b`](https://github.com/Artanejp/common_source_project-fm7/tree/2f350e59869ad52293c768e08dd1e6137001486b/source/src/vm/pyuta).

- \[E1] `source/src/vm/pyuta/memory.cpp:33–86,88–122,133–192,199–298,300–316` ROM windows, MMIO, CRU, tape and image geometry.
- \[E2] `source/src/vm/pyuta/pyuta.cpp:44–79,142–148`, `source/src/vm/pyuta/pyuta.h:16–23` and `doc/VMs/pyuta.txt:1–32` machine scope, clocks, chip connections and VRAM.

F references use [TomyTutor MiSTer at `62907aa50eaa16a780187bd58c7c49b4ae6f6b70`](https://github.com/MiSTer-devel/TomyTutor_MiSTer/tree/62907aa50eaa16a780187bd58c7c49b4ae6f6b70).

- \[F1] `rtl/tutor.sv:80–97,123–181,221–252,263–270` display, READY, interrupts, ROM selection and RAM options. `TomyTutor.sv:550–574,635–643` machine and cartridge identification.
- \[F2] `rtl/tutor.sv:650–700` PSG bus and clock. `rtl/sn76489/sn76489_latch_ctrl.vhd:87–116,134–136` handshake.
- \[F3] `rtl/tutor.sv:640–647,707–713,861–874`, `TomyTutor.sv:229–248` and `Readme.md:5–41,57–63` input wiring, settings and limitations.

### TopEmu at the revision in §7

- \[R1] `crates/top-vdp/src/lib.rs:1408`, `crates/top-vdp/src/ti.rs:9–30,85–110,237–321,425–447,478–688,794–795,842–846`.
- \[R2] `crates/top-psg/src/lib.rs:198–200,215–232,254–265,351–356,607–625,783–814,865–889,1158–1188,1230–1231`.
- \[R3] [ADR-0045](../../adr/0045-colecovision-family.md) §§1–4, `crates/top-coleco/src/timing.rs:78–105`, `crates/top-machine-coleco/src/lib.rs:6–59`, `crates/top-machine-coleco/src/board.rs:54–95,250–261,492–541`, `crates/top-audio/src/psg.rs:32–152`.
- \[R4] `crates/top-machine-coleco/src/run.rs:112–162,346–398,463–531,623–644`, `crates/top-machine-coleco/src/state.rs:51–93,140–169,293–341,434–500`, `crates/top-machine-coleco/src/output.rs:24–39,128–155`.
- \[R5] [State format](../../specs/STATE-FILE-FORMAT.md) §5, `schemas/shared.lock:8`, `schemas/sms.lock:12–15`, `crates/top-systems/tests/standalone_ids/coleco.rs:24–67`, `crates/top-host-api/src/debug/family.rs:2–20` and [CONTRIBUTING.md](../../../CONTRIBUTING.md).
