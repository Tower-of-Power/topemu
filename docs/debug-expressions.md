<!-- SPDX-License-Identifier: MPL-2.0 -->
# MD debugger expressions

A watch returns a 64-bit integer or a positioned `Unavailable` diagnostic.
A condition uses the same expression. Zero is false and any other integer is true.

| Expression | Meaning |
|---|---|
| `line == 112 && value == $8F02` | Match the delivered port word on raw V-counter line 112. |
| `source == 2 && address == $7F00 && value == $5A5A` | Match a Z80 port write by its logical address and chip-delivered word. |
| `m68k.Z && s16(m68k.D0) < 0` | Test the zero flag and the signed low word of D0. |
| `peek16be(m68k, m68k:score) > 999` | Read a big-endian score word at a linked 68000 symbol. |
| `peek16le(z80, z80.HL) == $1234` | Read a little-endian word through the Z80 mapping. |

## Syntax and arithmetic

Use decimal (`112`), hexadecimal (`$8F02`, `0x8f02`) or binary (`0b1010`).
The literal must fit in 64 bits. All arithmetic uses signed two's-complement
64-bit integers. A literal with bit 63 set represents a negative number.
Register values and successful peeks enter as zero-extended integers.

```text
expression = prefix { binary-operator prefix }
prefix     = primary | ("+" | "-" | "~" | "!") prefix
primary    = literal | field | register | qualified-symbol | "(" expression ")"
           | cast "(" expression ")" | peek "(" space "," expression ")"
cast       = "u8" | "u16" | "u32" | "s8" | "s16" | "s32"
peek       = "peek8" | "peek16be" | "peek16le" | "peek32be" | "peek32le"
space      = "m68k" | "z80"
```

The table orders operators from highest to lowest precedence. Binary operators
at the same level group left. Prefix operators group right. ASCII whitespace
may separate tokens.

| Operators at one level | Result |
|---|---|
| `+x` `-x` `~x` `!x` | Identity, negation, bitwise inversion, logical negation |
| `*` `/` `%` | Product, quotient, remainder |
| `+` `-` | Sum, difference |
| `<<` `>>` | Left shift, arithmetic right shift |
| `<` `<=` `>` `>=` | Signed ordering |
| `==` `!=` | Equality |
| `&` | Bitwise AND |
| `^` | Bitwise XOR |
| `\|` | Bitwise OR |
| `&&` | Logical AND |
| `\|\|` | Logical OR |

Arithmetic wraps modulo 2⁶⁴, including negation and the minimum integer divided
by −1. Division truncates toward zero. The remainder has the dividend's sign.
Division or remainder by zero returns `Unavailable(DivisionByZero)`.
Shifts use the low six bits of the count, so `1 << 64` is 1 and `1 << -1`
sets bit 63. Right shift copies the sign bit. Casts truncate first and then
zero-extend (`u`) or sign-extend (`s`) back to 64 bits.

Comparisons and logical operators produce 0 or 1. Operands evaluate left to
right. The first unavailable operand propagates through every evaluated
operator. `0 && expression` and `1 || expression` skip the right operand
entirely, including its peek cost and errors.

Here F means zero, T means nonzero and U means `Unavailable`. Each cell gives
the results of AND and OR, in that order. An unavailable left operand ends
evaluation immediately.

| Left operand | Right F | Right T | Right U |
|---|---|---|---|
| F | F / F | F / T | F / U |
| T | F / T | T / T | U / T |
| U | U / U | U / U | U / U |

## Conditional breakpoints and marks

In the MD debugger, choose **Conditional rule**, select a CPU and PC or an
event kind, and enter an optional expression. The host API also accepts a
source and claim filter for events. For example, select VDP data writes, enter
`line == 3 && value == $5A5A`, choose Stop and enable Once. To stop at a
line boundary, select raster line starts and use `line == 112`.

A true condition increments the match count. Every N applies the action on
matches N, 2N, 3N and so on. Once disables the rule after its first action.
Mark records the hit and continues. Stop records it and returns control.
A false condition leaves the counters unchanged. An unavailable operand
records a separate **Unavailable** hit with the diagnostic, source, tick,
occurrence and expression byte offset. It disables that rule and lets
execution continue. Re-arm starts fresh with a new rule ID.

Both PC and event conditions use captured operands. A port write can use its
issuing CPU's register sample and the word delivered to the chip. Line context
becomes available at a captured raster anchor. An uncaptured register,
historical memory view or anchor reports `Unavailable`. The 128-entry hit
log and each rule's last result are available independently of viewer capture.
Loads, user rewinds and resets start a fresh hit history for installed rules.
Speculative execution does not evaluate them.

## Names and observation time

| Name | Value and availability |
|---|---|
| `source`, `kind`, `phase`, `target` | Event schema IDs. Target is the receiver, for example $0100 for the VDP on a CPU port write. |
| `tick`, `field`, `line_tick` | Absolute MD tick, epoch-local field ID, and elapsed ticks since the selected line anchor. Each retains all 64 bits. |
| `line` or `vdp.V`, `h` or `vdp.H`, `parity` | Raw V and H counters and odd-field bit. The line anchor supplies V and parity where applicable. H requires a sample at the event itself. |
| `cpu`, `pc` | Source CPU ID (1 for 68000, 2 for Z80) and captured instruction-start address. A device event has neither. At a stop, these refer to the selected CPU and its debugger instruction location. |
| `address`, `resolved_address` | CPU logical address and decoded route of an access. Device transitions can carry a causing beat without having an address of their own. |
| `value`, `raw_value`, `lanes`, `status` | Chip-delivered port write, raw CPU write data, bus strobes (upper bit 1, lower bit 0), and captured access status. |
| `destination_address` | VDP data write's pre-increment command address. |
| `bank`, `instruction_bank` | Captured Z80 access bank at routing and bank at instruction start, respectively. |

Event and phase IDs are listed in the observation schema.

Qualify registers with a lowercase CPU or device prefix. Register names after
the dot accept either case.

- `m68k.D0`–`D7`, `m68k.A0`–`A7`, `m68k.PC`, `m68k.SR`.
  A7 selects the active stack pointer. The individual SR bits are `X`, `N`,
  `Z`, `V`, `C`, `S` and `T`, each qualified with `m68k.`.
- `z80.AF`, `BC`, `DE`, `HL` and their component bytes support the
  alternate set with a trailing apostrophe, as in `z80.AF'` or `z80.H'`.
  Other names are `IX`, `IY`, `SP`, `PC`, `I`, `R`, `IFF1`, `IFF2` and `IM`,
  each qualified with `z80.`.
- `vdp.R0`–`vdp.R23` read a sampled register file. A captured raster sample
  alone supplies R0, R1 and R12.

A qualified register reads the source CPU's register sample at the event
phase. Its PC can differ from the instruction-start field `pc`. Registers from
a different CPU return `WrongCpu`. A known incompatible CPU or device selector
rejects the register when the expression is compiled.

Use `m68k:name` or `z80:name` for a symbol. Compilation resolves the name using
the selected CPU's symbol table and freezes the address. Inside a peek's address
expression, symbols belong to that peek's space. Unknown and ambiguous names
produce compile errors.

The opt-in `Expression::compile_scoped` API resolves `sym:name` or a bare
label against the qualified index, optionally filtered by an exact
[window and occurrence](adr/0086-debug-location-history.md). Use `sym:`
for names that collide with fields or registers. Compilation freezes the
address and a single guard for the expression. Ambiguity across windows
is an error even at equal PCs. Mixed windows, devices and scoped labels
inside peeks are unsupported. `evaluate_scoped` checks the CPU source and
the mapping captured at the observation before evaluating any branch.
Missing evidence, a bank switch or another installation refuses evaluation.
Ordinary `compile_for` and flat symbol tables retain their existing syntax.

## Memory and limits

A peek takes an explicit logical space and byte address. For words and longs,
`be` reads the most significant byte first and `le` reads the least significant
byte first. The whole range must fit in the space (24 bits for 68000, 16 bits
for Z80). A read crossing its upper boundary is unavailable. The Z80 view
includes the bank mapping at the sampled phase.

Only fully driven storage bytes are eligible. Device ports, including VDP
data/status, controller I/O and read-triggered cartridge windows, are refused.
One refused, missing or partially driven byte makes the entire peek unavailable.
A stopped watch uses the current cut. Event peeks require an ordered storage
view for that phase and mapping. Missing historical operands report
`NotCaptured`.

Compilation accepts up to 4,096 source bytes, 128 expression nodes and 32
levels of parser recursion or expression-tree depth. Evaluation visits each
reached node once and can peek at most 32 bytes in total. The next peek that
would exceed the budget fails before reading a byte. Syntax and evaluation
diagnostics identify the offending token by its zero-based UTF-8 byte offset.

## Event viewer

Open **Debug → Event viewer** to capture Mega Drive events. The map uses master
ticks since the captured line anchor. Rows without an anchor remain in the
list. Choose a field or follow the latest one. The category checkboxes affect
the map and list. The expression filters the list using the recorded operands.

Click a mark or a list row to keep its details as the machine runs. The listing
decodes the captured issuing bytes. A missing instruction or bank is labelled
unavailable. Choose **Stop** or **Mark**, edit the prefilled condition and click
**Create rule**. Closing the window ends capture. Installed rules keep their
own lifetime.

## Neo Geo PC and access conditions

AES, MVS and Neo Geo CD accept a condition on a single 68000 or Z80 PC
and on post-cycle CPU memory reads and writes, including memory-mapped
ports. A PC rule samples both CPUs and devices before decode, even when
the previous instruction commits on the same edge. An access rule samples
them immediately after the transfer's effect, before the next bus effect.
For example, a write to `$3C0002` sees the **advanced** VRAM address.
The CPU registers reflect that phase of the scheduler. A false condition
creates no hit or resume key and leaves the guest running.

Names are ASCII case-insensitive. Use decimal, `0x`, `$` or `0b` literals,
parentheses, `!`, comparisons, `&`, `^`, `|`, `&&` and `||` with the precedence
above. For example, write `(m68k.d0 & $ff) == 3 && q1`. The limits are 4096
source bytes, 128 nodes and depth 32. Invalid input reports a zero-based byte
offset. Peeks, symbols, instruction fetch watches with conditions, Z80 I/O
port watches and DMA watches are unavailable. A name from another board
or trigger is rejected at installation, even in a short-circuited branch.

| Name | Value on all three boards |
|---|---|
| `m68k.d0`–`d7`, `m68k.a0`–`a7`, `m68k.sr`, `m68k.usp`, `m68k.ssp` | 68000 registers. A7 selects the active stack. |
| `m68k.pc`, `z80.pc` | 24-bit 68000 debug PC and 16-bit Z80 PC |
| `z80.a`, `f`, `b`, `c`, `d`, `e`, `h`, `l`, `af`, `bc`, `de`, `hl`, `ix`, `iy`, `sp`, `i`, `r` | Z80 registers. Prefix each name with `z80.` |
| `lspc.vram_addr`, `lspc.vram_mod` | Raw 16-bit VRAM word address and modulo |
| `lspc.line`, `lspc.scanline` | Physical beam line, including blanking, starting at zero |
| `lspc.auto_anim_counter`, `lspc.auto_anim_speed` | Animation count (0–7) and divider reload (0–255). Aliases are `lspc.animation` and `lspc.animation_speed` |
| `lspc.irq_control` | Written mode bits 7–4 in place, masked with `$F0` |
| `pal_bank` | Selected palette bank, 0 or 1 |
| `ym.bank`, `ym.reg` | Bank (0 for A, 1 for B) and low address byte of the single shared YM2610 selection |
| `ym.reg0`, `ym.reg1` | Selected address byte for bank A or B respectively. The inactive bank reads −1, so `ym.reg1 == $28` requires bank B |
| `sound_cmd`, `sound_reply` | Current command and reply bytes. Sampling leaves the mailbox and NMI state untouched |

| Access rules only | Value |
|---|---|
| `address` / `addr` | Logical start address of the transfer, even if only the second byte of a word is watched |
| `value` / `val` | Right-justified sampled read value or write payload |
| `width` / `size`, `lanes` | Width in bytes (1 or 2) and driven lane mask (68000 upper 2, lower 1, word 3, Z80 1) |

| AES and MVS only | Value |
|---|---|
| `p_bank`, `p_bank_base` | P latch and effective byte offset mapped at `$200000`, including protection mapping |
| `slot`, `q1` | Zero-based active slot and vector selector (0 for BIOS, 1 for cartridge) |
| `z80_bank0`–`z80_bank3` | Bank numbers for the windows at `$F000`, `$E000`, `$C000`, `$8000`, in that order |

| Neo Geo CD only | Value |
|---|---|
| `cd.upload_area`, `cd.sprite_bank`, `cd.pcm_bank` | Effective upload selector and sprite and PCM banks |
| `cd.requests` | Sprite, PCM, Z80 and fix bus requests in bits 0 through 3 |
| `cd.dma_mode` | Raw first DMA program word at `$FF007E` |
| `cd.dma_active`, `cd.dma_status` | Pending bus hold (0 or 1) and raw busy status (0 or `$40`). Zero count can leave busy set without a hold |
| `cd.irq_mask` / `cd.cd_mask`, `cd.irq_pending`, `cd.irq_status` | CD mask at `$FF0002`, pending source bits and board status as in `ngcd.state` |

## Neo Geo Pocket conditions

The Pocket debugger accepts the same language for conditional rules on the
TLCS-900/H. A rule triggers on an instruction address (`RuleTrigger::Pc`) and
carries the same options: an optional condition, Stop or Mark, every N and Once.
The Pocket has no event schema, so an event trigger is unsupported.

An unqualified `pc` is the address of the instruction, and `tick` is the
scheduler edge of the cut. Registers use the prefix `tlcs.` and either case.

| Name | Value |
|---|---|
| `tlcs.XWA0`–`tlcs.XHL3` | 32-bit register of bank 0–3. `tlcs.XWA`, `tlcs.XBC`, `tlcs.XDE` and `tlcs.XHL` select the current bank (`RFP`). |
| `tlcs.WA0`–`tlcs.HL3`, `tlcs.WA`–`tlcs.HL` | Low 16 bits of the same registers. |
| `tlcs.W0`, `tlcs.A0`, `tlcs.B0`, `tlcs.C0`, `tlcs.D0`, `tlcs.E0`, `tlcs.H0`, `tlcs.L0` | Bytes of bank 0–3. A bank number is required. |
| `tlcs.XIX`, `tlcs.XIY`, `tlcs.XIZ`, `tlcs.XSP` | Shared 32-bit registers. |
| `tlcs.PC`, `tlcs.SR`, `tlcs.F'` | Instruction address, status register, alternate flags. |
| `tlcs.S`, `Z`, `H`, `V`, `N`, `C` | Flag bits of `SR`. |
| `tlcs.IFF`, `tlcs.RFP`, `tlcs.SYSM`, `tlcs.MAX` | Interrupt mask, register file pointer, system and maximum mode bits. |

A peek takes the space `tlcs`, as in `peek16le(tlcs, tlcs.XSP) == $FF0009`.
The address is 24 bits. The I/O area `$000000`–`$0000FF` is refused. Every
other byte is read as the CPU would see it at the cut, without side effects.
The peek limits are those of the Mega Drive.

A condition is evaluated against the registers at the start of the instruction
and the memory at the cut before it. A condition that reads no memory is also
tried inside the run, so a false one costs no stop. Any other hit stops at the
cut, where the session evaluates the condition and resumes the run at once if
it is false or the action is Mark.

### Sound Z80

A conditional rule whose source is the Pocket's Z80 uses the same options and the
Mega Drive's `z80.` registers: `z80.A`, `z80.F`, `z80.B`..`z80.L`, `z80.AF`, `z80.BC`,
`z80.DE`, `z80.HL` and their alternates (`z80.AF'`, `z80.H'`), `z80.IX`, `z80.IY`,
`z80.SP`, `z80.PC`, `z80.I`, `z80.R`, `z80.IFF1`, `z80.IFF2` and `z80.IM`. An unqualified
`pc` is the 16-bit address of the instruction. A condition is written for one CPU, so a
`tlcs.` name in a Z80 rule and a `z80.` name in a TLCS-900/H rule are refused when the
rule is installed.

A peek takes the space `z80` and a 16-bit address, as in
`peek8(z80, $0F00) == $55`. Only the shared RAM (`$0000`–`$0FFF`) and the mailbox
latch (`$8000`) answer. Every other address is a device or open, and a peek of it is
unavailable. The rest follows the TLCS-900/H rules above: registers at the start of the
instruction, memory at the cut before it, and a condition that reads no memory is also
tried inside the run.

A conditional rule triggers on an instruction address only. A cycle of the Z80's `IN` and
`OUT` instructions is matched by a data-access rule instead, in the port space
(`NGP_SOUND_Z80_PORTS`, 8-bit addresses). The rule names the port number, which is the low
byte of the address the cycle drives, `Read` or `Write`, and optionally the byte. It stops
after the cycle's effect, as a memory rule does, and the stop reports the port and the
byte. A port is never an operand of an expression: `peek8(z80, ...)` reads the memory map
only.

## Atari 2600 conditions

The [Atari 2600 debugger](debug-atari-2600.md) accepts the same language for conditional rules on the
6507. A rule triggers on an instruction address (`RuleTrigger::Pc`) and carries
the same options: an optional condition, Stop or Mark, every N and Once. The
console has no event schema, so an event trigger is unsupported. Names are
case-insensitive.

| Name | Value |
|---|---|
| `pc`, `tick` | Address of the instruction as the CPU fetched it (`$F020`, not its mirror `$1020`). Scheduler edge of the cut. |
| `cpu.A`, `cpu.X`, `cpu.Y`, `cpu.S`, `cpu.P`, `cpu.PC` | The registers at the start of the instruction. |
| `cpu.N`, `cpu.V`, `cpu.D`, `cpu.I`, `cpu.Z`, `cpu.C` | The flags of `P`, each 0 or 1. |
| `scanline` (or `line`), `clock`, `frame` | Lines since the start of the field, colour clocks since the start of the line, and completed fields. They read the beam at the cut. |
| `VSYNC`–`CXCLR`, `CXM0P`–`INPT5` | The addresses of the TIA write and read registers. Both maps start at `$00`. |
| `SWCHA`, `SWACNT`, `SWCHB`, `SWBCNT`, `INTIM`, `INSTAT`, `TIM1T`, `TIM8T`, `TIM64T`, `T1024T` | The addresses of the RIOT registers. |

A register name is a constant. To read the register, peek it:
`peek8(a2600, INTIM) < 3 && scanline > 100` stops near the end of the timer on
a late line, and `peek8(a2600, CXP0FB) & $80` tests a collision latch. A peek
takes the space `a2600` and a bus address. The address is taken modulo the
13-bit bus. A peek reads the byte the CPU would read, without changing a
register, a latch or a bank, and counts against the 32-byte budget of the
Mega Drive. `peek16le` and `peek16be` read two bytes.

The conditions are evaluated at the stop of the instruction rule, with the
registers of the instruction about to run, and a false one resumes the run at
once.

## Atari Lynx conditions

The [Atari Lynx debugger](debug-atari-lynx.md#expressions) uses the same
expression grammar, wrapping 64-bit signed arithmetic, short-circuit `&&`/`||`,
casts and resource limits (`crates/top-probe/src/expression/lynx.rs`) for
conditional PC breakpoints (`RuleTrigger::Pc`), `LynxCpuRule` access
watchpoints and live expression evaluation. Names are case-insensitive and
accept optional scoped prefixes: `lynx.` accepts all Lynx variables,
`cpu.`/`m65sc02.` accept CPU and frame variables, `mikey.` accepts Mikey
registers and frame variables, `suzy.` accepts Suzy registers and frame
variables, and `io.` accepts Mikey/Suzy registers and frame variables.

| Name | Value |
|---|---|
| `A`, `X`, `Y`, `S`/`SP`, `P`, `PC` | 65SC02 registers at the cut. |
| `N`/`FN`/`FLAG_N`, `V`/`FV`/`FLAG_V`, `B`/`FB`/`FLAG_B`, `D`/`FD`/`FLAG_D`, `I`/`FI`/`FLAG_I`, `Z`/`FZ`/`FLAG_Z`, `C`/`FC`/`FLAG_C` | Flags of `P`, each `0` or `1`. |
| `line`/`scanline`, `frame`, `phase`, `tick` | Current Mikey LCD raster line, completed frames, 10-bit prescaler phase and 16 MHz master tick. |
| `timer0`..`timer7` | Current countdown value (`TIMnCNT`) of Timers 0–7. |
| `suzy_active`, `sleeping`, `suzy_done`, `irq`/`irq_asserted`, `math_busy` | Live Suzy/Mikey handshake and interrupt flags (`0` or `1`). |
| `addr`/`address`, `val`/`value` | Access address (defaults to `PC`) and transferred byte (`Unavailable(NotCaptured)` when no access occurred). |
| Mikey & Suzy register names | Side-effect-free live register values (not addresses), including `TIM0BKUP`..`TIM7CTLB`, `AUD0VOL`..`AUD3MISC`, `ATTEN_A`..`ATTEN_D`, `MPAN`, `MSTEREO`, `INTRST`, `INTSET`, `IRQMASK`, `SYSCTL1`, `IODIR`, `IODAT`, `SERCTL`, `SERDAT`, `SDONEACK`, `CPUSLEEP`, `DISPCTL`, `PBKUP`, `DISPADR`, `GREEN0`–`GREENF`, `BLUERED0`–`BLUEREDF`, `MAPCTL`, Suzy 16-bit pairs (`VIDBAS`, `COLLBAS`, `SCBNEXT`, etc.) and `*L`/`*H` bytes, `MATHA`–`MATHP`, `SPRCTL0`–`SPRINIT`, `SUZYBUSEN`, `SPRGO`, `SPRSYS`, `JOYSTICK`, `SWITCHES`, `RCART0`, `RCART1`. |

Side-effect-free peeks (`peek8`, `peek16le`, `peek16be`, `peek32le`, `peek32be`)
accept an optional space `lynx`/`bus` (default when omitted), `dram`/`ram`,
`mikey` (8-bit offset) or `suzy` (8-bit offset), sharing the 32-byte budget.
Loaded 65SC02 symbols resolve as bare unique names or `65sc02:name` /
`lynx:name`. See the [Atari Lynx debugger guide](debug-atari-lynx.md#expressions)
for examples.

## PC Engine conditions

Use `cpu.A`, `cpu.X`, `cpu.Y`, `cpu.S`, `cpu.P`, `cpu.PC` and
`cpu.MPR0` through `cpu.MPR7` for the register image at the probe.
`flag_n`, `flag_v`, `flag_t`, `flag_d`, `flag_i`, `flag_z` and
`flag_c` read individual status bits. `tick` is the master edge.

`address`, `physical`, `page` and `bank` describe the matched transfer.
`value` reads the write payload, sampled read byte or storage-backed opcode.
`status` exists after a read or write strobe. `peek8(cpu, address)` and
`peek8(physical, address)` read backed storage without invoking guest ports.
For example, `cpu.MPR1 == $f8 && value == $42` can qualify a write rule
on MPR page 1.

## Atari 5200

See the [Atari 5200 debugger guide](debug-atari-5200.md#expressions) for using these rules in the workspace.

SALLY rules use `cpu.PC`, `cpu.A`, `cpu.X`, `cpu.Y`, `cpu.S` and
`cpu.P`. Names are case-insensitive. `scanline` is the physical ANTIC
line, `cycle` is its 0–113 CPU slot, and `frame` is the number of
elapsed field boundaries. `tick` is the scheduler edge. Access rules
can reference `address` and, on post-access rules, `value`.

ANTIC, GTIA and POKEY register symbols have their canonical CPU addresses.
For example, `address == gtia.COLBK && value == $28` can qualify a write,
and `peek8(cpu, antic.NMIST) & $80` reads ANTIC's interrupt status.
`peek8`, `peek16le` and `peek16be` use the live cartridge mapping and
leave the bus, bank selectors and chips untouched. A write-only symbol
still has an address. Peeking there has the chip's normal read decode.

## Atari XEGS

See the [Atari XEGS debugger guide](debug-atari-xegs.md#expressions) for using these rules in the workspace.

SALLY rules use the Atari 5200's register, beam and access names. Chip
register symbols have this console's addresses, and `pia.PORTA`, `pia.PORTB`,
`pia.PACTL` and `pia.PBCTL` join them. `peek8`, `peek16le` and `peek16be` take
the space `cpu` and read the live mapping without a strobe.

PORTB and the cartridge decide what an address reaches. These names describe
the storage behind the observed address, or behind PC on a stopped machine:

| Name | Value |
|---|---|
| `bank` | Selected cartridge bank, or `-1` where no cartridge ROM is mapped |
| `in_cart`, `in_os`, `in_basic`, `in_game`, `in_ram` | `1` when that storage is mapped there |

A breakpoint on `03:A000` is a PC rule with the condition `bank == 3`. The
other spellings are `CART:`, `OS:`, `BASIC:`, `GAME:` and `RAM:` before the
address. A bank counts in the bank size of the cartridge type. An address with
no prefix stops in every mapping.
