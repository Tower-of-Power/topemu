# Mega Drive debugger workspace

Start a stand-alone Mega Drive game and choose **Debug → Open debugger**.
Integrity mode blocks debugging. The additional panels described here are
specific to the native Mega Drive. Choose **68000** or **Z80** in the top
row to switch CPU context. Use Tab and Shift+Tab to move between controls
and Enter to activate a focused button. The default F5 binding pauses or
continues, and F10 steps the selected CPU.

## Find and hold a value

1. Pause, open **Search** and choose a physical space. Offsets are hexadecimal.
   Leave the length blank to search up to 256 KiB from that offset. A length
   entered by hand is a decimal byte count. Larger regions need separate
   searches.
2. Select the width, signedness and byte order. The search includes
   overlapping values. Use **Start unknown** or enter a decimal value
   and choose **Start exact**.
3. Run until the value changes, then pause. Choose **Changed**, **Increased**
   or **Decreased** to compare against the last successful sample. Use
   **Unchanged** when the value should have stayed the same. **Filter**
   compares with a decimal number using the selected operator.
4. Choose **Freeze** beside a match. If execution advanced or those bytes
   changed, refine again before freezing. The debugger checks both the sample
   and the current bytes. Remove a freeze under **Edit & freeze**.

A freeze reapplies the stored bytes at field boundaries. To set a different
value, pause and use **Write bytes** first. Enter hex pairs such as
`00 2A` at a physical offset. **Freeze current bytes** captures storage,
ignoring any unsubmitted text in the byte editor. Register values are also
hexadecimal. Undo and redo require a matching machine state at the same
cut. See the [mutation rules](debug-mutation.md) for storage masks, register
restrictions and the effect on session integrity.

## Measure a run

Start capture before the event of interest, then run or step and pause to
inspect the result. Changing panels leaves active collectors running.
Stopping capture discards its history. Check gap and eviction counters
before drawing conclusions from missing records.

| Panel | What to look for |
| --- | --- |
| Trace | Select the CPUs, ring size and optional registers before starting. Instructions appear newest first. |
| Code / data | Select a storage row and enter a hex offset to see executed bytes, operands, reads, writes and modified code. A byte can have several classifications. |
| DMA / FIFO | Inspect transfer destinations, completion and FIFO stalls. Enable **Track last writer** for attribution in the memory viewer. |
| Bus / IRQ | Compare waits by CPU and inspect interrupt masking and latency. |
| Raster | Compare sprite evaluation, fetches and scroll or window latches. The target sprite line can differ from the current beam line. Only Mode 5 is covered. |
| Audio | Inspect live YM2612 channels, operators, DAC and timers alongside PSG tones and noise. No capture is required. |
| Profiler | Switch between functions and hot PCs for each CPU. Self time excludes callees. Inclusive time counts every active frame, including recursive calls. |

Profiler ticks measure emulated instruction time, including waits. The CPUs
can overlap, so adding their ticks does not give elapsed frame time. Banked
Z80 addresses include the bank. A tilde marks inferred costs, for example
when capture starts inside a function. Unmarked tail calls and mapper
generations cannot be distinguished. Z80 IM0 interrupt instructions can
lose attribution, reflected in the loss counters. Load
[symbols](debug-symbols.md) to identify function entries.

## Connect a local debugger

Open **GDB**, choose a port and select **Start GDB server**. Use
`target remote 127.0.0.1:2345` in `m68k-elf-gdb` with the displayed port.
The desktop binds to loopback. Memory and register writes require opting in
before starting the server. Select **Stop GDB server** when finished.
Enabling integrity mode from the desktop also stops the server.

## Atari 2600 debugger

The debugger workspace also opens on an Atari 2600 game and stops the 6507.
Opening it leaves any integrity claim, as on the Mega Drive.
Nothing here changes the machine, and with nothing armed the console runs as it
always does.

**Listing and memory.** The listing decodes the live mapping, so a banked
cartridge shows the bank the CPU sees now. Undocumented opcodes keep their
usual names (`LAX`, `SAX`, `DCP`, `ISC`, `SLO`, `SRE`, `RLA`, `RRA`, `ANC`, `ALR`,
`ARR`, `ANE`, `LXA`, `AXS`, `SHA`, `SHX`, `SHY`, `TAS`, `LAS`) and the
twelve `JAM` encodings are one byte. The memory views are the 6507 bus, the
128 bytes of RIOT RAM, every ROM bank in image order and the cartridge RAM. The
bus view reads without side effects, so a TIA or RIOT register shows its value
and does not clear a latch.

**Breakpoints.** Instruction, read and write rules compare addresses modulo the
13-bit bus: `$F123` and `$1123` are one location. A read or write rule sees every
bus cycle that is not an opcode fetch, including operand fetches, the dummy reads
of indexed and stack instructions and both writes of a read-modify-write
instruction. A conditional breakpoint takes an expression (see the Atari 2600
conditions above) with the TIA and RIOT register names and the beam.

**Where it stops.** An instruction breakpoint stops with the previous instruction
retired and the next one about to run, so the registers are those the
instruction will see. A read or write breakpoint stops just after the cycle.

**Steps.**

| Step | Stops |
|---|---|
| Step | At the next instruction start. |
| Step over | A `JSR` runs to its return address with the original stack pointer. Any other instruction is one step. |
| Step out | At the instruction after the next return that leaves the stack above where the step began. |
| Run to cursor | At an instruction start at the address. |
| Step line | At colour clock 0 of the next line. |
| Step source | At the first instruction whose source line is not the line of the instruction about to run. A call that has lines of its own is entered. It needs the program's sidecars ([Atari 2600 debugger symbols and source](debug-symbols.md#atari-2600-debugger-symbols-and-source)); without a source line it is one instruction. |
| Step field | At the detected end of the field, wherever the field started. |
| To WSYNC | Just after the next write to WSYNC retires. The CPU then waits for the end of the line. Step line follows it to the release. |
| To beam | At the first colour clock of a line and clock of the field, in this field or a later one. |

Step over from a stop inside an instruction (after a read or write breakpoint) is one step, because only a call about to run is stepped over.

Over, out, run to cursor, step source and to WSYNC or beam give up after 60 fields
with a step limit stop. A step line or a run to a beam position recomputes its target when
the program writes RSYNC, because RSYNC moves the end of the line.

A stop inside a field keeps the picture and the sound the field produced so far.
Continuing finishes the same field, with the same picture, the same sound and the
same state as a run that never stopped.

**Chip inspectors.** With the workspace open, the tab bar above the listing offers
four chip pages beside **CPU**. They read the chips at the cut where the machine
stopped. Nothing is read through the bus, so no flag clears. The snapshot is a
small copy taken only while the debugger is open.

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

**Edit, freeze and search.** Pause, then open **Edit & freeze** or **Search**. The editable
storage is the 128 bytes of RIOT RAM and the cartridge's RAM, when it has any. A bus write
resolves to RIOT RAM only. The TIA, the RIOT registers and the cartridge window are ports,
and are refused. A register poke needs a stop on an instruction (a breakpoint, a step or a
run to cursor): after a read or write stop the CPU is inside the instruction and refuses. A
poke of `PC` redirects the instruction about to run. Edits mark the session as modified,
end a recording and leave the cold-boot timeline, so no integrity claim can follow. A
freeze puts its bytes back at the start of each field. A session with a freeze does not
run ahead.

**Last writer and the TIA write shadow.** **Track last writer** observes every run and
keeps, for each byte of RIOT RAM and each TIA register, the instruction that wrote it last.
The memory view **TIA write shadow** shows the last value written to each of the 64
registers since tracking began, and **RIOT registers** shows the eight RIOT registers
without side effects.

**Trace.** **Trace** records each instruction the 6507 starts: the edge, the address, its
bytes and, when asked, the registers it sees (`A X Y S P`). An instruction appears once it
has all its bytes, so a stop inside one leaves it out until the run goes on. The ring keeps
the newest entries up to its capacity, and the counters say how many it evicted.

**Code / data.** The logger keeps one flag set for each byte of the cartridge ROM image
(every bank, in image order), the cartridge RAM and the 128 bytes of RIOT RAM. The core
resolves each bus cycle to its byte through the live bank mapping, so a byte carries the same
flags whichever window of the address space the program used to reach it, and a bank the
program never ran stays unclassified. An opcode byte is `C`, the operand bytes `O`, a data
or stack read `R` and a data or stack write `W`. A write over a RAM byte that already ran
as code is `M` and counts in the modified-code total. The dummy cycles of the 6502 (the read
after an implied opcode, an indexed read that crosses a page, the first write of a
read-modify-write) are not logged. A cartridge whose data is no plain image offset (the
Supercharger, the DPC chip, the 4A50 and the ARM boards) leaves no flag in the ROM or
cartridge RAM views.

**DASM source export.** While the logger runs, **Copy DASM source** on the code and data
page puts the cartridge on the clipboard as DASM source, one `org` block for each bank. The
program is the executed bytes as instructions, and the data and the unexplored bytes as
`.byte` and `ds.b` rows. The three vectors at the end of a bank are `.word` rows when no
executed instruction covers them. Names come from the program's sidecars
([Atari 2600 debugger symbols and source](debug-symbols.md#atari-2600-debugger-symbols-and-source)):
a symbol that is a plain identifier labels its byte, a register or RAM operand takes the
name of its address, and a jump, branch, data operand or vector that points into its own
bank gets a `Code<bank>_<address>` or `Data<bank>_<address>` label. Assembling the text with
`dasm game.asm -f3 -ogame.bin` gives the cartridge image back, byte for byte, for any
coverage. The coverage decides only what reads as code: an instruction the logger did not
see is data, an undocumented encoding is a `.byte` row with its decoded text in a comment,
and code that ran from RAM is not part of the image. A cartridge whose bytes are no plain
image offset (see above) exports as data only. The specification is the module header of
`crates/top-probe/src/a2600/export.rs`.

**Profiler.** The profiler charges each instruction the master ticks from its start to the
start of the next one (135 ticks a CPU cycle), so a `WSYNC` hold charges the instruction that
strobed it. A row is an address and the ROM bank it ran from. `JSR` and `BRK` open a routine
and `RTS` and `RTI` close one. Self time excludes callees and inclusive time counts every
active frame. A routine entered by `JMP` stays in the one that jumped. A tilde marks costs
the profiler inferred, for example before the first call it saw. An instruction is charged
when its successor starts, so the one a stop interrupted waits for the next run.

All three observe every run while they are on, and stopping one discards what it
collected. They never change the machine: a collected run ends at the same state as one with
nothing armed.

**Event viewer.** The **Events** tool plots every access to the TIA, to the RIOT's
I/O ports and timer, and to a cartridge hotspot on a grid of colour clocks by
lines over a field. Select **Start capture**, then run or step the game. Capture is
opt-in and off by default. While it is on the console runs through the observed
path, as it does for a breakpoint, and it never changes the machine. Stopping the
capture releases the history, and loading a state, rewinding or a power cycle starts a new one.

- **Position.** A mark sits on the colour clock where the chip sees the access. A
  TIA write takes effect on the first clock after its CPU cycle (three clocks per
  cycle), so a write in the last cycle of a line lands on clock 0 of the next line.
  An RSYNC strobe shortens the line the way the board does. A field that opens
  mid-line (a VSYNC fall) counts its first line from the real start of that line.
- **Views.** The beam grid shows the marks, with each line tinted by its region
  and horizontal blank darker. The event list holds the same events, with the
  keyboard. Filters keep a chip, reads or writes, and a register name or a
  `$address`. A selected event names the instruction that issued it, and **Show
  in listing** opens that instruction.
- **Cycle budget.** For each line the viewer counts the CPU cycles that ran, whether
  the program wrote WSYNC, and the cycles the CPU spent held until the end of the
  line (76 cycles in an ordinary line). Regions are read at colour clock 68: VSYNC
  while the VSYNC pin is on, the kernel while VBLANK is off, and otherwise VBLANK
  before the first kernel line of the field and overscan after it. The totals leave
  out lines that were cut short by the field's start or end.
- **Cartridge hotspots.** The viewer does not know the mapper. A non-fetch
  cartridge access counts as a hotspot candidate when its address is in the top 64
  bytes of a 4 KiB window (`$xFC0` to `$xFFF`), where the common bank-switch
  hotspots sit. Hotspots in TIA or RIOT space (3F, 3E, UA, 0840) show up as TIA
  and RIOT events at their raw address.
- **Limits.** Each field keeps up to 65,536 events and counts what it dropped. The
  view holds the last two finished fields and the open one.

### Guest faults

The **Guest faults** tool turns on nine opt-in detectors for programs that lean on
behaviour real hardware does not promise. Select **Start detectors**, then run or
step the game. Like capture, the detectors put the console on the observed path
while they are on, and with them off the console runs as it always does. They never
change the machine, and a pass that the scheduler discards leaves nothing behind.

Each rule reports once. A finding reaches the player as the same guest notice that
the 32X and Mega Drive rules raise, with the same **Copy prompt** button, and the
tool lists what was found. **Report again** lets every rule report once more.
Stopping the detectors forgets the findings.

| Rule | Reports |
|---|---|
| Lines per field | A field that is not 262 or 312 lines long, or that differs from the one before. The notice says when an odd count on a 50 Hz console also loses the colour. |
| VSYNC length | A VSYNC pulse that did not span three line wraps. |
| Undriven TIA bits | A branch, a consumed flag (the carry of `ADC`, `SBC`, `ROL` and `ROR`, or the flags `PHP` pushes), a store, a push, `TXS` or an index that depends on D5 to D0 of a TIA read. `BIT INPT4` then `BMI` is not a use. |
| RAM before write | A program read of RIOT or cartridge RAM before the program wrote that byte since power-on. Armed only when the detectors start at power-on or see a power cycle, and disarmed by a load, a rewind or a debugger edit. |
| Bank switch by a dummy or indexed access | A cycle in the hotspot window (`$xFC0` and up) that changes the mapped banks while it is a dummy cycle or an indexed access. |
| KIL/JAM | An opcode of the twelve halting encodings fetched as an instruction. |
| Stack overflow | A push or `JSR` that takes the stack pointer from `$80` to `$7F`, unless the program had just set the pointer with `TXS`. The `TXS`, `PHP` idiom that writes the TIA through `$011D` to `$011F`, and the clearing loop that runs the stack through all of `$0100` to `$01FF`, do not report. |
| INTIM on the wrap | A read of INTIM in the cycle where the counter wraps, which returns `$FF` and keeps the timer flag. |
| HMxx after HMOVE | A write to HMP0, HMP1, HMM0, HMM1 or HMBL within 24 CPU cycles of an HMOVE strobe. HMCLR does not report. |

The undriven-bit rule follows the six undriven bits through A, X, Y and the flags by
evaluating each instruction for every value of the tainted bits, so `AND #$C0` or
a compare that only the driven bits decide clears the taint without a rule of its
own. In decimal mode an `ADC` or `SBC` with a tainted input taints every result bit and
flag. The undocumented opcodes other than `NOP`, `LAX` and `SAX` end the tracking, and
the taint does not follow memory. The detectors can therefore miss a use, and never
invent one.

### Debug render

The **Debug render** tool paints a second frame of the last completed field, next
to the game's picture and never instead of it. Every colour clock wears the fixed
colour of the object that won it: P0, P1, M0, M1, BL, PF and BK each have their
own, and horizontal blank, the extended blank that HMOVE leaves at colour clocks
68 to 75 (the HMOVE bar) and VBLANK are drawn in colours of their own. A layer
toggle hides one object and gives its colour clocks to the next object in the
TIA's priority order, so priority mode and score mode behave as on the chip.
**Picture window** shows the 160-wide picture. **Every colour clock** shows all
228 clocks of every line of the field, with the lines outside the picture window
dimmed, so HBLANK, the HMOVE bar, VBLANK and overscan are all on screen.

The render is an observation layer, not a TIA mode. With it off nothing is tagged
and the console runs as it always does. With it on the canonical picture, the
digests and the machine are the same; only a second set of per-clock tags is kept.
The render is informed presentation: it is refused while an integrity claim is
held, and it is dropped when integrity mode is entered.
