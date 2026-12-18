# Atari 2600 debugger

Start an Atari 2600 game and choose **Debug → Open debugger**. The workspace
stops the 6507 and shows its listing. Opening it leaves any integrity claim, as
on the Mega Drive, and while a claim is held every tool here refuses (see
[Integrity effects](#integrity-effects)). With nothing armed the console runs as
it always does, and nothing on this page changes the machine unless it says so.

This page covers what is specific to the 2600. The window, the keyboard
bindings, **Find and hold a value** and **Measure a run** work as described in the
[workspace guide](debug-workspace.md). Conditions are written in the language of
[debugger expressions](debug-expressions.md#atari-2600-conditions), edits follow the
[mutation rules](debug-mutation.md#44-the-6507-atari-2600), and names and source
come from [symbols and source](debug-symbols.md#atari-2600-debugger-symbols-and-source).
There is no GDB server for the 2600.

## The panels

The row above the listing offers these pages. A **DBG** mark beside the step
buttons says a rule, a step or a collector is armed and the console runs slower.
**Partial frame** says the console stopped inside a field and the picture ends at the stop.

| Panel | Use it to |
| --- | --- |
| CPU | Read the listing, the registers, the source excerpt and the beam position, set breakpoints, and step. |
| Edit & freeze | Change RIOT RAM, cartridge RAM and the CPU registers, undo, and hold bytes. |
| Search | Find a value in RIOT RAM or cartridge RAM and freeze a match. |
| Trace | Record each instruction the 6507 starts. |
| Code / data | Log which bytes ran as code, were read or were written, and export DASM source. |
| Profiler | Charge emulated time to routines and addresses. |
| TIA objects, Collisions, TIA sound, RIOT | Read the chips as they stand at the stop. |
| Events | See every TIA, RIOT and hotspot access on the colour clock by line grid, and the cycle budget of each line. |
| Guest faults | Turn on the detectors for behaviour real hardware does not promise. |
| Debug render | Paint the last field with one fixed colour per object. |

The memory views are the 6507 bus, the 128 bytes of RIOT RAM, every ROM bank in
image order, the cartridge RAM (when the cartridge has any), the **TIA write
shadow** and the **RIOT registers**. The bus view reads without side effects, so
a TIA or RIOT register shows its value and does not clear a latch.

## Read the listing

The listing decodes the live mapping, so a banked cartridge shows the bank the
CPU sees now. Undocumented opcodes keep their usual names (`LAX`, `SAX`, `DCP`,
`ISC`, `SLO`, `SRE`, `RLA`, `RRA`, `ANC`, `ALR`, `ARR`, `ANE`, `LXA`, `AXS`, `SHA`,
`SHX`, `SHY`, `TAS`, `LAS`) and the twelve `JAM` encodings are one byte.

## Stop on a bug

Instruction, read and write rules compare addresses modulo the 13-bit bus:
`$F123` and `$1123` are one location. A read or write rule sees every bus cycle
that is not an opcode fetch, including operand fetches, the dummy reads of
indexed and stack instructions and both writes of a read-modify-write
instruction.

An instruction breakpoint stops with the previous instruction retired and the
next one about to run, so the registers are those the instruction will see. A
read or write breakpoint stops just after the cycle, inside the instruction.

A conditional breakpoint takes an expression with the registers, the flags, the
beam (`scanline`, `clock`, `frame`) and the TIA and RIOT register names, for
example `peek8(a2600, INTIM) < 3 && scanline > 100`. The rule stops only at an
instruction address, and the conditions are read with the registers of the
instruction about to run. See [Atari 2600 conditions](debug-expressions.md#atari-2600-conditions).

## Step

| Step | Stops |
|---|---|
| Step | At the next instruction start. |
| Step over | A `JSR` runs to its return address with the original stack pointer. Any other instruction is one step. |
| Step out | At the instruction after the next return that leaves the stack above where the step began. |
| Run to cursor | At an instruction start at the address of the selected listing row. |
| Step line | At colour clock 0 of the next line. |
| Step source | At the first instruction whose source line is not the line of the instruction about to run. A call that has lines of its own is entered. It needs the program's sidecars ([Names and source](#names-and-source)); without a source line it is one instruction. |
| Step field | At the detected end of the field, wherever the field started. |
| To WSYNC | Just after the next write to WSYNC retires. The CPU then waits for the end of the line. Step line follows it to the release. |
| To beam | At the first colour clock of the line and colour clock typed beside the button, in this field or a later one. Lines run from 0 and colour clocks from 0 to 227. |

Step over from a stop inside an instruction (after a read or write breakpoint)
is one step, because only a call about to run is stepped over.

Over, out, run to cursor, step source and to WSYNC or beam give up after 60
fields with a step limit stop. A step line or a run to a beam position
recomputes its target when the program writes RSYNC, because RSYNC moves the end
of the line. The beam readout beside the buttons shows the line, the colour
clock and the field, and marks a WSYNC hold.

A stop inside a field keeps the picture and the sound the field produced so far.
Continuing finishes the same field, with the same picture, the same sound and the
same state as a run that never stopped. A source line that produced code can hold a
breakpoint ([Names and source](#names-and-source)); **Step source** steps by line.

## Read the chips

The four chip pages read the chips at the cut where the machine stopped.
Nothing is read through the bus, so no flag clears. The snapshot is a small copy
taken only while the debugger is open.

| Tab | Shows |
|---|---|
| TIA objects | For each of P0, P1, M0, M1 and the ball: the position counter (0 to 159), ticks to the next copy start, the HM nibble and the move it means (positive is left), whether HMOVE motion is still pending, and whether a copy is drawing. Players add NUSIZ, the pattern name, the size in effect, the next graphics bit, GRP and its delayed copy, VDEL and REFP. Missiles add width, enable and RESMP lock. The ball adds CTRLPF, width, enable, the delayed enable and VDEL. Below: PF0 to PF2, CTRLPF, the four colour registers, the HMOVE compare step and the writes still in flight. |
| Collisions | The fifteen latches as a matrix of P0, P1, M0, M1, BL and PF, with the eight CX register values as a read returns them. |
| TIA sound | For each channel: AUDC, AUDF, AUDV, the waveform and its repeat length, the pitch, the divider count, both shift sections and the output level. Below: the audio phase and the last averages. |
| RIOT | The interval timer (INTIM, the interval, cycles to the next count, the timer and edge flags, the PA7 edge), SWCHA and SWCHB (latch, direction, pins and the value a read returns) and the console switches. |

Registers show the byte the program wrote, so a value can be compared with the
operand of its store. The sound page gives the nominal pitch of the waveform's
repeat: the output shift rate (two per 228 colour clocks of the console's
standard) divided by AUDF plus one and by the shifts in one cycle. A noise
setting repeats at that rate and has no single note, so the page shows no note
name for it.

## Find a timing problem

### Event viewer and cycle budget

The **Events** tool plots every access to the TIA, to the RIOT's I/O ports and
timer, and to a cartridge hotspot on a grid of colour clocks by lines over a
field.

1. Select **Start capture**, then run or step the game. Capture is off by default.
   While it is on the console runs through the observed path, as it does for a
   breakpoint, and it never changes the machine.
2. Choose **Beam grid**, **Event list** or **Cycle budget**, and pick a field in
   the **Field** list (the latest finished field, an earlier retained one or the
   open one).
3. Filter by chip (TIA, RIOT, Cartridge), by reads or writes, and by a register
   name or a `$address`.
4. Select a mark or a row. The detail names the access and the instruction that
   issued it, and **Show in listing** opens that instruction.
5. **Stop capture** releases the history. Loading a state, rewinding or a power
   cycle starts a new one.

What the viewer shows:

- **Position.** A mark sits on the colour clock where the chip sees the access. A
  TIA write takes effect on the first clock after its CPU cycle (three clocks per
  cycle), so a write in the last cycle of a line lands on clock 0 of the next line.
  An RSYNC strobe shortens the line the way the board does. A field that opens
  mid-line (a VSYNC fall) counts its first line from the real start of that line.
- **Views.** The beam grid shows the marks, with each line tinted by its region and
  horizontal blank darker. The event list holds the same events, with the keyboard.
- **Cycle budget.** For each line the viewer counts the CPU cycles that ran, whether
  the program wrote WSYNC, and the cycles the CPU spent held until the end of the
  line (76 cycles in an ordinary line). Regions are read at colour clock 68: VSYNC
  while the VSYNC pin is on, the kernel while VBLANK is off, and otherwise VBLANK
  before the first kernel line of the field and overscan after it. The totals leave
  out lines that were cut short by the field's start or end. A line over its budget
  has a red bar.
- **Cartridge hotspots.** The viewer does not know the mapper. A non-fetch
  cartridge access counts as a hotspot candidate when its address is in the top 64
  bytes of a 4 KiB window (`$xFC0` to `$xFFF`), where the common bank-switch
  hotspots sit. Hotspots in TIA or RIOT space (3F, 3E, UA, 0840) show up as TIA
  and RIOT events at their raw address.
- **Limits.** Each field keeps up to 65,536 events and counts what it dropped. The
  view holds the last two finished fields and the open one. A warning above the
  grid counts gaps in capture and older fields dropped.

### Debug render

The **Debug render** tool paints a second frame of the last completed field, next
to the game's picture and never instead of it. Select **Show the debug render**.
Every colour clock wears the fixed colour of the object that won it: P0, P1, M0,
M1, BL, PF and BK each have their own, and horizontal blank, the extended blank
that HMOVE leaves at colour clocks 68 to 75 (the HMOVE bar) and VBLANK are drawn
in colours of their own. A layer checkbox hides one object and gives its colour
clocks to the next object in the TIA's priority order, so priority mode and score
mode behave as on the chip. **Picture window** shows the 160-wide picture.
**Every colour clock** shows all 228 clocks of every line of the field, with the
lines outside the picture window dimmed, so HBLANK, the HMOVE bar, VBLANK and
overscan are all on screen.

The render is an observation layer, not a TIA mode. With it off nothing is tagged
and the console runs as it always does. With it on the canonical picture, the
digests and the machine are the same; only a second set of per-clock tags is
kept. It is informed presentation (see [Integrity effects](#integrity-effects)).

### Stepping to a spot in a line

To find the cycle where a kernel goes wrong, stop at the start of the field with
**Step field**, then use **To beam** with the line and colour clock from the event
viewer, or **To WSYNC** and **Step line** to walk a kernel line by line. The
chip pages show the registers at that cut.

## Change a value

Pause, then open **Edit & freeze** or **Search**.

- **Where.** The editable storage is the 128 bytes of RIOT RAM and the cartridge's
  RAM, when it has any. A bus write resolves to RIOT RAM only. The TIA, the RIOT
  registers and the cartridge window are ports, and are refused.
- **Registers.** A register poke (`PC`, `A`, `X`, `Y`, `S`, `P`) needs a stop on an
  instruction (a breakpoint, a step or a run to cursor). After a read or write stop
  the CPU is inside the instruction and refuses. A poke of `PC` redirects the
  instruction about to run. A `PC` poke at a granted fetch is not seen by rules at
  the new address, so an execute rule there does not stop (see
  [the mutation rules](debug-mutation.md#44-the-6507-atari-2600), which also hold the
  storage masks, undo and redo).
- **Freeze.** A freeze puts its bytes back at the start of each field. A stop inside
  a field leaves the frozen bytes alone. A session with a freeze does not run ahead.
- **Search.** Search runs over RIOT RAM and cartridge RAM. The steps are those of
  [Find and hold a value](debug-workspace.md#find-and-hold-a-value); **Freeze**
  beside a match holds it.
- **Last writer.** **Track last writer** observes every run and keeps, for each byte
  of RIOT RAM and each TIA register, the instruction that wrote it last. The memory
  view **TIA write shadow** shows the last value written to each of the 64 registers
  since tracking began (a register the program has not written reads as zero), and
  **RIOT registers** shows the eight RIOT registers without side effects. Cartridge
  RAM and the RIOT registers are not tracked.

Edits mark the session as modified, end a recording and leave the cold-boot
timeline, so no integrity claim can follow.

## Record a run

Start before the event of interest, then run or step and pause. All three
collectors observe every run while they are on, and stopping one discards what it
collected. They never change the machine: a collected run ends at the same state
as one with nothing armed.

**Trace.** Choose the ring size and **Registers**, then **Start trace**. The trace
records each instruction the 6507 starts: the edge, the address, its bytes and,
when asked, the registers it sees (`A X Y S P`). An instruction appears once it has
all its bytes, so a stop inside one leaves it out until the run goes on. Entries
are newest first. The ring keeps the newest entries up to its capacity, and the
counters say how many it evicted. With symbols loaded each row carries its name,
qualified by the bank.

**Code / data.** **Start logging** keeps one flag set for each byte of the cartridge
ROM image (every bank, in image order), the cartridge RAM and the 128 bytes of RIOT
RAM. The core resolves each bus cycle to its byte through the live bank mapping,
so a byte carries the same flags whichever window of the address space the program
used to reach it, and a bank the program never ran stays unclassified. An opcode
byte is `C`, the operand bytes `O`, a data or stack read `R` and a data or stack
write `W`. A write over a RAM byte that already ran as code is `M` and counts in
the modified-code total. The dummy cycles of the 6502 (the read after an implied
opcode, an indexed read that crosses a page, the first write of a read-modify-write)
are not logged. A cartridge whose data is no plain image offset (the Supercharger,
the DPC chip, the 4A50 and the ARM boards) leaves no flag in the ROM or cartridge
RAM views.

**Profiler.** **Start capture**, run, then read the **Functions** or **Hot PCs**
table. The profiler charges each instruction the master ticks from its start to the
start of the next one (135 ticks a CPU cycle), so a `WSYNC` hold charges the
instruction that strobed it. A row is an address and the ROM bank it ran from.
`JSR` and `BRK` open a routine and `RTS` and `RTI` close one. Self time excludes
callees and inclusive time counts every active frame. A routine entered by `JMP`
stays in the one that jumped. A tilde marks costs the profiler inferred, for
example before the first call it saw. An instruction is charged when its successor
starts, so the one a stop interrupted waits for the next run.

## Names and source

The debugger reads the files the assembler already writes. Place them next to the
cartridge with the same base name. For `game.bin` it looks for `game.map`,
`game.sym`, `game.lbl`, `game.vice`, `game.lst`, `game.rep` and `game.dbg`, and for
the linked ELF file of an llvm-mos program, `game.bin.elf` (the name the linker gives
it) or `game.elf`. batari Basic writes `game.bas.sym` and `game.bas.lst`, which a
`game.bas.bin` image finds. The text of a file, not its extension, says which importer
reads it, and a listing is read with the label file of the same assembler. When
several listings could go with one label file, the debugger reads the one that gives
the most of its labels a bank, and says which it left out. A TopEmu text map is read first, so
its names win. Source files are read from the directory beside the image and never
from outside it.

DASM, batari Basic, ca65/ld65, ACME, 64tass and llvm-mos are supported, with the options
and what each gives listed in
[Atari 2600 debugger symbols and source](debug-symbols.md#atari-2600-debugger-symbols-and-source),
together with how banks are named (`BANK:ADDRESS`, `BANK` being the image offset divided
by 4096) and what each importer skips. A file that fails to import is reported in the
debugger's symbol messages and the others still load. The names are display data:
the machine never reads them.

Where they show up:

- the listing and the location line, at the PC and at the target of a branch, `JSR` or `JMP`;
- the **source** excerpt that follows the PC, with the file and line, and with
  **Interleave disassembly** the instructions of each line;
- **Step source**, which needs source lines. A routine the sidecars have no lines for
  is not a line: a source step passes through it to the next line it knows, and a step
  that starts there is one instruction;
- **source-line breakpoints**, below;
- the trace, the profiler and the code / data table.

### Breakpoints on a source line

With source lines loaded, the gutter of a line that produced code in the **Source**
excerpt sets or clears a breakpoint, and **Break at** takes `file:line` (a base name
works when it is unique). A line with no code binds to the first line after it that has
some, and the rule shows the line it is bound to. The rule stops at every address the
line produced: a macro or a loop condition can give a line several. Each address
belongs to the bank the sidecar put it in, and the rule stops there only while that
bank is the one the cartridge has mapped, so a line in one bank never stops the same
bus address in another. Loading new sidecars clears these breakpoints, since their
lines are gone. A source-line breakpoint is an execute breakpoint without a
condition; it costs nothing while no rule is set.

Limits: the llvm-mos importer knows the SDK's 4K and 3E layouts and assumes the same
packing for other mappers ([the symbols page](debug-symbols.md#llvm-mos)).

## Export what ran as DASM source

While the code / data logger runs, **Copy DASM source** puts the cartridge on the
clipboard as DASM source, one `org` block for each bank. The program is the executed
bytes as instructions, and the data and the unexplored bytes as `.byte` and `ds.b`
rows. The three vectors at the end of a bank are `.word` rows when no executed
instruction covers them. Names come from the sidecars: a symbol that is a plain
identifier labels its byte, a register or RAM operand takes the name of its address,
and a jump, branch, data operand or vector that points into its own bank gets a
`Code<bank>_<address>` or `Data<bank>_<address>` label.

Assembling the text with `dasm game.asm -f3 -ogame.bin` gives the cartridge image
back, byte for byte, for any coverage. The coverage decides only what reads as code:
an instruction the logger did not see is data, an undocumented encoding is a `.byte`
row with its decoded text in a comment, and code that ran from RAM is not part of the
image. A cartridge whose bytes are no plain image offset (see **Code / data**) exports
as data only. Bank origins come from the reset vectors, and a 2 KiB cartridge sits at
the top of the window. The specification is the module header of
`crates/top-probe/src/a2600/export.rs`.

## Find guest faults

The **Guest faults** tool turns on nine opt-in detectors for programs that lean on
behaviour real hardware does not promise. Select **Start detectors**, then run or
step the game. Like capture, the detectors put the console on the observed path
while they are on, and with them off the console runs as it always does. They never
change the machine, and a pass that the scheduler discards leaves nothing behind.

Each rule reports once. A finding reaches the player as the same guest notice that
the 32X and Mega Drive rules raise, with the same **Copy prompt** button, and the
tool lists what was found. **Report again** lets every rule report once more.
**Stop detectors** forgets the findings.

| Rule | Reports |
|---|---|
| Lines per field | A field that is not 262 or 312 lines long, or that differs from the one before. The notice says when an odd count on a 50 Hz console also loses the colour. |
| VSYNC length | A VSYNC pulse that did not span three line wraps. |
| Undriven TIA bits | A branch, a consumed flag (the carry of `ADC`, `SBC`, `ROL` and `ROR`, or the flags `PHP` pushes), a store, a push, `TXS` or an index that depends on D5 to D0 of a TIA read. `BIT INPT4` then `BMI` is not a use. |
| RAM before write | A program read of RIOT or cartridge RAM before the program wrote that byte since power-on. Armed only when the detectors start at power-on or see a power cycle, and disarmed by a load, a rewind or a debugger edit. The tool says when it waits for the next power cycle. |
| Bank switch by a dummy or indexed access | A cycle in the hotspot window (`$xFC0` and up) that changes the mapped banks while it is a dummy cycle or an indexed access. |
| KIL/JAM | An opcode of the twelve halting encodings fetched as an instruction. |
| Stack overflow | A `PHA`, `PHP`, `JSR` or `BRK` whose write lands at `$0180`, which takes the stack pointer from `$80` to `$7F`. It does not report while the pointer is one the program set with `TXS` and no stack operation has moved it since. A clearing loop that stores through `$0100` to `$01FF` with `STA` is not a push and does not report; one that pushes through `$0180` does. |
| INTIM on the wrap | A read of INTIM in the cycle where the counter wraps, which returns `$FF` and keeps the timer flag. |
| HMxx after HMOVE | A write to HMP0, HMP1, HMM0, HMM1 or HMBL within 24 CPU cycles of an HMOVE strobe. HMCLR does not report. |

The undriven-bit rule follows the six undriven bits through A, X, Y and the flags
by evaluating each instruction for every value of the tainted bits, so `AND #$C0`
or a compare that only the driven bits decide clears the taint without a rule of
its own. In decimal mode an `ADC` or `SBC` with a tainted input taints every result
bit and flag. The undocumented opcodes other than `NOP`, `LAX` and `SAX` end the
tracking, and the taint does not follow memory: a tainted register that is pushed
or stored counts as a use at the push or store, and a value loaded back afterwards
is clean, so its later use is a miss. The detectors can therefore miss a use, and
never invent one.

## Integrity effects

- **Opening the debugger** leaves any integrity claim, and the cold-boot timeline
  is marked as left, so the run cannot go back to a claim.
- **Under a claim** the debugger refuses its queries and controls: the chip pages,
  the collectors, edits, the render and the export. Entering integrity mode from the
  desktop drops every rule and step, and turns the debug render off.
- **Edits leave the timeline.** A changing edit or a freeze that changes a byte ends
  a recording, drops a run-ahead prediction and leaves the cold-boot timeline, and a
  debug-modified write marks the run as one no integrity claim can follow.
- **The debug render** is informed presentation. While it is on it is reported in
  the integrity report, and it is refused under Hardcore, Ranked and Verify.
- **Observation tools do not change the machine.** The chip pages, the event
  viewer, the detectors, the trace, the code / data logger, the profiler and last
  writer tracking only watch. A run with them on ends at the same state, with the same
  digests, as a run with nothing armed. They put the console on the observed path, so
  it runs slower while any is on.
- **Never serialized.** None of this debugger state is part of a savestate or of
  the savestate identity: not the captured events, the detector findings, the trace,
  the code / data flags, the profile, the symbols, the edit transcript or the
  undo history. Loading a state or rewinding restarts the event capture.

## Limits at a glance

- Event viewer hotspots are low-12-bit candidates, with no mapper attribution.
- A `PC` poke at a granted fetch is not seen by execute rules at the new address.
- The undriven-bit detector does not follow taint through memory and stops
  tracking at most undocumented opcodes.
- Symbols: llvm-mos images are placed by the rule of the SDK's 4K and 3E layouts, and a
  source-line breakpoint has no condition.
- Code / data and the DASM export see no bytes of cartridges whose data is not a
  plain image offset (Supercharger, DPC, 4A50 and the ARM boards).
- The DASM round-trip tests run when DASM is available (`TOP_DASM`, else `dasm` on
  the `PATH`) and are skipped otherwise. The export's behaviour was confirmed
  against DASM 2.20.18.
