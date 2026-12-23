# Atari 7800 debugger

Start an Atari 7800 game and choose **Debug → Open debugger**. The workspace shows
the SALLY CPU (the 6502) and the pages described here. The window, the keyboard
bindings and the layout presets are the ones in the
[workspace guide](debug-workspace.md). F5 pauses or continues and F10 steps.

Opening the debugger ends any integrity claim (see
[Integrity effects](#integrity-effects)). Turn run-ahead off and stop movie
recording first: the debugger refuses while either is on.

## The pages

| Page | Use it to |
| --- | --- |
| CPU | Read the listing and registers, set breakpoints and step. |
| Edit & freeze | Change RAM and CPU registers, hold bytes, undo. |
| Search | Find values in RAM and narrow the results by comparing samples. |
| CPU and bus | See each bus grant, strobe, hold, MARIA read and interrupt. |
| MARIA display list | Walk the zones, lines and objects MARIA read. |
| DMA budget / events | See what each line's DMA cost and where register writes landed. |
| Graphics | Look at the captured picture, graphics data, palettes and line buffers. |
| 7800 audio | Read TIA, POKEY, YM2151 and BupChip and mute or solo channels. |
| Atari 7800 memory | Browse memory, trace, code / data log, profiler and DASM export. |
| Symbols and source | Follow your source and see the latest opcode fetches. |
| Guest faults | Report behaviour that real hardware does not promise. |
| GDB | Serve a local GDB client. |

**Capture follows the page.** A page records only while it is selected, and leaving
it drops what it held. Select the page first, then run or step. **Graphics** is the
exception: it has its own **Start capture** button. CPU and bus, DMA budget /
events, trace and profiler hold the current field, so pause inside or at the end of
the field you want. Every capture is bounded and counts what it dropped. None
captures while you rewind.

## CPU and bus

The **CPU** page shows the listing and the registers `PC`, `A`, `X`, `Y`, `S` and `P`.

### Breakpoints

Type `$C000`, a label from the loaded symbols, or `file:line` in **Break at** and
select **Add**. You can also choose a row of the listing or a line of the source.
Labels must identify a single location. If the symbol records a cartridge offset,
the breakpoint stops only on the matching bank. Use [GDB](#gdb-target) to set read
and write watchpoints.

### Step

| Button | Stops |
| --- | --- |
| Step | At the next instruction. |
| Step over | A `JSR` runs to its return. Any other instruction is one step. |
| Step out | After the return that leaves the routine or interrupt handler. |
| Run to cursor | At the address of the selected listing row. |
| Step source | At the next instruction on a different source line. Needs source lines. |
| Step line | At dot 0 of the next line. |
| To WSYNC | When the CPU starts to wait after a write to WSYNC. |
| To beam | At the line and MARIA dot (0 to 453) typed beside the button. |
| Step field | At the end of the field. |
| Step zone | When MARIA next loads a DLL entry. On the CPU and bus page. |
| Next DLI | When a display list interrupt is delivered. On the CPU and bus page. |

The beam readout beside the buttons shows line, dot and field, and marks a WSYNC
hold. A **DBG** mark means something is armed and the console runs slower.
**Partial frame** means the console stopped inside a field.

### The CPU and bus page

**Bus events** lists, with the board tick of each:

- the grant of each SALLY access, with the cartridge bank when known;
- the strobe, with address and value;
- `HALT` (MARIA) and `WSYNC` holds, with the tick they last until;
- the `/IRQ`, `/NMI` and `/SO` pins;
- each MARIA read, with its number in the pass, and the release of the bus;
- DLI delivery, and each NMI or IRQ entry with its latency in ticks when known.

**Instructions** lists what SALLY fetched, with the bytes and disassembly. Hover a
byte to see its ROM offset and bank. **Capture from tick** says where the record
starts and how much was dropped.

## MARIA display list

The picture is the one MARIA produced in the captured field. Dots that were not
captured are dark grey. Click a pixel to select the zone, line and object that
drew it.

- **Zones** lists each DLL entry: `DLL $addr  DL $addr  height`, then `DLI`, `H16`
  and `H8` when the entry sets them.
- **Raster lines** picks a line of the zone.
- **Objects** lists the headers MARIA read for that line: header address, source
  address, palette, width, X, mode (160A, 160B, 320A, 320B, 320C, 320D), write mode,
  indirect flag and header size (4 or 5 bytes).
- **Object preview** draws the selected object's palette indices in grey.

The list is built from the reads MARIA made. A header that the DMA budget cut off
was never read, so it is not listed.

## DMA budget and events

A scanline is 454 MARIA dots, or 908 board ticks. MARIA asks for the bus at dot 28.
It stops admitting headers and data when the charge reaches 430, and then holds the
CPU to the end of the line. The timing rules are in the header of
`crates/top-maria/src/lib.rs`.

**Cycle budget** draws one column per line: **CPU**, **MARIA HALT** and **WSYNC**
time, with a red **Budget cutoff** mark on lines where MARIA dropped something.
Click a column, or move the **Line** slider, to read:

`DMA n dots · CPU n granted cycles · n slow cycles · n observed ticks`

and the outcome: **Budget ended before the next header** or **Current object
truncated**. **Show events for DLL** filters the event grid to that zone.

**Event grid** plots register accesses and DMA timing by line and by tick within the
line. Filter by **MARIA**, **TIA**, **RIOT**, **POKEY**, **Bank registers** and **DMA
and CPU timing** (CPU cycles, holds, DMA passes, releases and DLIs). Click a mark to
list only the events there. A selected event with a known instruction shows its
`PC`, the instruction and the source line, and **Show in listing** opens it.

A **Partial capture** note means the record does not cover the whole field: capture
began inside it, the field has not finished, or records were dropped.

## Graphics viewers

Select **Start capture**, then run or step.

- **Frame** shows the captured picture. **Object outlines** and **Zone outlines** draw
  boxes. Under **Hide in this view only**, hide palettes `P0` to `P7`, zones or
  objects; **Show all** restores them. The game is not changed.
- **Graphics and characters** decodes memory at **Address** in a chosen mode, with
  **Bytes wide** (1 to 32, or 1 to 2 for characters), **Lines** (1 to 16) and
  **Palette** (0 to 7). Tick **Characters** to see the 256 characters of the page at
  Address.
- **Palettes** shows `BACKGRND` and the three colours of `P0` to `P7`, with their
  register values.
- **Line buffers** shows both banks, marked **On screen** and **Being built**. Hover a
  cell for its number and five-bit value.

Colour registers, CTRL and write mode in the replay start from their values where the
machine stopped, which assumes the previous field began as this one ended. Lines
that showed TIA video are black.

## Audio

The page reads the chips where the machine stopped.

- **TIA**: each channel's AUDC, AUDF, AUDV, waveform, pitch, divider, shift sections
  and output.
- **POKEY 1** and **POKEY 2** (cartridge) and **XM POKEY**, when fitted: AUDCTL and,
  per channel, AUDF, AUDC, timer, DAC and pitch. A channel with no single pitch shows
  a dash. Cartridge POKEY notes use the nominal fast Φ2 clock, so slow bus cycles can
  lower the real pitch.
- **YM2151** (XM), when fitted: timers A and B, status and the left and right output,
  then per channel ALG, FB, L / R routing, KC, KF and **Key on** (M1, M2, C1, C2).
- **BupChip** (Souper cartridges with their music data): the song number from 0, the
  music volume, whether the game paused it and the left and right output, then per
  voice the instrument, level, pan and sample position. A silent voice shows dashes.
  Mute and solo act on the whole device.

**Mute** and **Solo** change only what you hear. Mute wins over solo. They last while
the page is selected.

## Memory, code / data, trace and profiler

The **Atari 7800 memory** page has four tabs.

### Memory

Pick a region: **Console RAM and mirrors**, **RIOT RAM**, **RIOT registers**, **MARIA
registers**, **TIA write shadow**, **Cartridge ROM**, **Cartridge RAM**, **BIOS ROM**,
**HSC ROM**, **HSC SRAM** or **XM RAM**. Only regions that exist are listed. **Bank**
moves in 16 KiB steps. **Find hex byte** keeps only the rows that hold the byte.
`--` is a byte that cannot be read. Selecting a byte shows **Last writer**: the
value and tick of the latest captured SALLY write to it, or **No write in captured
history**.

### Code / data

The log marks each cartridge ROM byte that was used, by bank and offset:

| Flag | Use |
| --- | --- |
| `01` | CPU opcode |
| `02` | CPU operand |
| `04` | CPU data |
| `08` | DLL |
| `10` | Display list |
| `20` | Character map |
| `40` | MARIA graphics |

The flags add up. The log grows across fields while the memory page stays selected.

### Export the disassembly

**Copy DASM source**, on the Code / data tab, copies the cartridge (without its A78
header) as DASM source. Executed bytes are instructions, DLL and display list
records that MARIA read are labelled, names come from your symbols and everything
else is data. The file says to reassemble it with `dasm <file> -f3 -o<image>` for the
same bytes. RAM and BIOS contents are never exported. A comment at the end reports
dropped transfers, if any.

### Trace

Each row is a bus transfer in board order: `SALLY R` or `W` with address and value,
or `MARIA R` with its number in the pass and what it fetched (DLL, header, map or
graphics). The last column is the storage behind the address.

### Profiler

Columns are **PC · Storage · Instructions · Ticks**, busiest first. A row is a
routine entry reached by `JSR`; code outside any call is charged to the first
instruction seen. Ticks are elapsed board time from one opcode fetch to the next, so
DMA and WSYNC holds count. They go to the innermost routine only. An interrupt or
reset vector discards the inferred call stack. The last instruction before the stop
is not counted.

## Editing and freezes

Pause first. Editable storage is console RAM, RIOT RAM, cartridge RAM and HSC SRAM.
ROM and chip registers are refused.

- On the memory page, select a byte, then **Write bytes** (hex pairs) or set **Bytes
  to freeze** and select **Freeze current bytes**. **Remove freeze** releases it.
- **Edit & freeze** does the same by **Storage** and **Offset**, writes CPU registers
  with **Write register**, lists **Frozen ranges** and keeps the **Edit history** with
  **Undo** and **Redo**.

A freeze is applied again at field boundaries. A write is at most 4096 bytes. There
can be 256 freezes holding 64 KiB in all, and freezes cannot overlap. Undo and redo
work only while the machine has not moved since the edit. The history keeps the last
1024 entries. The general rules are in [debugger mutation](debug-mutation.md).

## Search

Pause and choose a storage region and range. **Start exact** finds a known
value, and **Start unknown** starts with every candidate in the range. Let the
game run, pause again, and use **Changed**, **Unchanged**, **Increased**,
**Decreased**, or a value filter to compare with the last sample. Select
**New search** to discard the results. To freeze an address from the results,
enter it on **Edit & freeze**.

## High-score editor

With a High Score Cartridge fitted, choose **HSC SRAM** on the memory page. The
**High-score editor** heading appears, with addresses counted from `$1000`. It is a
byte editor: it does not decode the score table. Games share this save, and after a
debugger change the store stays in this session only. A change to battery-backed
cartridge RAM does the same to that save.

## Symbols and source

Put your assembler's files next to the cartridge with the same base name. For
`game.a78` the debugger looks for `game.dbg`, `game.sym`, `game.symbol.txt`,
`game.lbl`, `game.vice`, `game.lst`, `game.list.txt` and `game.rep`.

| Toolchain | Files |
| --- | --- |
| DASM and 7800basic | symbol file and listing; 7800basic listings map back to BASIC lines |
| ca65 / ld65 | `.dbg` |
| ACME, 64tass | label file and report or listing |

Source files are read from beside the image. A sidecar may be up to 8 MiB, a source
file 1 MiB and all sources 8 MiB. Failures are listed in the debugger's symbol
messages. A cartridge loaded from inside an archive loads no sidecars, and so does a
**2600 cartridge on 7800 hardware**: 7800 sidecars describe the 7800 cartridge map.

Names appear in the listing. **Symbols and source** shows the source excerpt, with
**Interleave disassembly**, lets you set a breakpoint on a line that produced code, and
lists the last 32 opcode fetches as **SALLY address** and **ROM offset**.

## Guest faults

Detectors run while the page is selected. Each reports once; **Report again** lets
them fire again. **Copy prompt** copies a description to ask for help with.

| Finding | Meaning |
| --- | --- |
| MARIA ran out of time before reaching the display-list terminator | The next header did not fit the line's budget. |
| MARIA cut an object short | The budget ran out inside an object. |
| MARIA pointer reached non-memory space | A DLL or header read hit no RAM or ROM. |
| MARIA mode or DMA enable changed outside VBLANK | CTRL changed the read mode or DMA enable during an active line. |
| A display-list interrupt overlapped an earlier one | A DLI arrived with one pending or being handled. |
| Write resembled an attempt to change locked INPTCTRL | The latch was locked, so the write went to the TIA. |
| The NTSC BIOS selected Atari 2600 fallback | The BIOS did not start the 7800 program. |
| A78 header and cartridge catalogue disagree | Shown from the loader, not from the run. |
| Volatile RAM read before initialisation | No write to the byte since power-on. |
| A dummy or indexed access switched cartridge banks | A strobe you may not have meant hit the mapper. |
| Sally executed KIL/JAM | The CPU halted. |
| POKEY remained in INIT with audio configured | SKCTL bits 1–0 stayed clear across a field. |

The RAM finding needs a record from power-on: power-cycle with this page open.
Cheats turn it off.

## GDB target

Open **GDB**, keep port 2345 or choose another and select **Start GDB server**. It
listens on `127.0.0.1` only. Connect with a client that supports MOS 6502, using
`target remote 127.0.0.1:2345`.

- Registers are `a`, `x`, `y`, `s`, `p` and `pc`. Memory is the 64 KiB CPU bus, read
  without side effects.
- Breakpoints, read, write and access watchpoints, continue and single step work. A
  watchpoint stops after the access. One memory request or watchpoint covers at most
  4096 bytes.
- Writes are refused unless you tick **Allow GDB to write memory and registers**
  before starting. Memory writes reach RAM, cartridge RAM and HSC SRAM only.

Select **Stop GDB server** when done. Turning integrity mode on also stops it.

## Conditions

On the CPU page, use **Conditional rule** to stop at an instruction address.
Choose **Stop**, keep **Every Nth match** at 1 and leave **Once** unchecked. The
condition is optional. The session also accepts conditions on access rules
with the same stop policy. The [debugger expression language](debug-expressions.md)
provides these names:

| Name | Value |
| --- | --- |
| `beam_x` or `cycle` | MARIA dot in the line. |
| `beam_y` or `line` | Line in the field. |
| `frame` | Completed fields. |
| `zone` | Current DLL entry address, when DMA is on. |
| `peek8(device, address)` | A byte from `sally`, `maria`, `tia`, `riot`, `pokey`, `cart` or `expansion`, read without side effects. `maria` takes the register number 0 to 31 (CTRL is `$1C`). |

CPU register names are not part of the 7800 language.

## Worked example: a DMA overrun and a DLI timing bug

This small program was written for this guide. It draws 14 objects in one 8-line
zone and changes the background colour at the zone below with a DLI. It has two
bugs.

The readings here are **derived from the documented MARIA timing, not observed** in a
run. Your line numbers and exact ticks come from the panel.

```asm
        processor 6502

INPTCTRL = $01
BACKGRND = $20
P0C1     = $21
WSYNC    = $24
MSTAT    = $28
DPPH     = $2C
DPPL     = $30
CTRL     = $3C
WIDTH    = $18          ; 8 bytes wide. $1C is 4 bytes wide.

        org $C000
Reset
        sei
        cld
        lda #$07
        sta INPTCTRL
        ldx #$FF
        txs
        lda #$60        ; DMA off
        sta CTRL
        lda #0
        sta BACKGRND
        lda #$0F
        sta P0C1
        lda #>Dll
        sta DPPH
        lda #<Dll
        sta DPPL
Boot1   bit MSTAT
        bmi Boot1
Boot2   bit MSTAT
        bpl Boot2
        lda #$40        ; DMA on, during VBLANK
        sta CTRL
Main    bit MSTAT
        bmi Main
Blank0  bit MSTAT
        bpl Blank0
        lda #0          ; restore the colour for the next field
        sta BACKGRND
        jmp Main

Nmi                     ; bug 2: writes the colour at once
        pha
        lda #$34
        sta BACKGRND
        pla
Irq     rti

Dll     .byte $0F,>Empty,<Empty         ; 16 blank lines
        .byte $07,>Crowd,<Crowd         ; 8 lines, 14 objects
        .byte $87,>Marker,<Marker       ; 8 lines, DLI
        REPEAT 14
        .byte $0F,>Empty,<Empty
        REPEND

Empty   .byte 0,0

Crowd                                   ; bug 1: too much for one line
XPOS    SET 0
        REPEAT 14
        .byte <Gfx,WIDTH,>Gfx,XPOS
XPOS    SET XPOS+11
        REPEND
        .byte 0,0

Marker  .byte <Gfx,$1C,>Gfx,76
        .byte 0,0

        org $E000                       ; one page per zone line
Gfx     ds 8,$55
        org $E100
        ds 8,$55
        org $E200
        ds 8,$55
        org $E300
        ds 8,$55
        org $E400
        ds 8,$55
        org $E500
        ds 8,$55
        org $E600
        ds 8,$55
        org $E700
        ds 8,$55

        org $FFF8
        .byte $FF,$C7
        .word Nmi,Reset,Irq
```

Build it with `dasm game.asm -f3 -ogame.bin -sgame.sym -lgame.lst`, then sign it and
give it an A78 header as `game.a78` with your usual 7800 tools. Keep `game.sym`,
`game.lst` and `game.asm` beside it.

**What you see:** the 14th object (X = 143) is missing, and the new colour starts one
line above the lower zone.

### Find the overrun

1. Open **DMA budget / events** and run a few fields, then pause.
2. In **Cycle budget**, eight columns carry the red cutoff mark. Click one. Expected:
   `DMA 432 dots`, **Budget ended before the next header**, and only about 7 CPU
   cycles. The last line of the zone reads 457: 432, plus 8 to end a zone, plus 17
   because the next entry has a DLI.
3. Open **MARIA display list** and click the crowded zone. Its lines list 13 objects,
   not 14. **Guest faults** reports *MARIA ran out of time before reaching the
   display-list terminator*.

The sum: 16 to start, then 8 for each header and 3 for each byte, so 32 per object.
Thirteen objects reach 432, past the limit of 430.

### Find the DLI bug

The DLI bit of the lower zone's entry raises an NMI when the DMA pass on the last
line of the zone above releases the bus. Call that line L. MARIA shows each line one
line after it reads it, so the lower zone starts on line L+2.

1. In **Event grid**, find the **DLI** event. Expected: at tick 0 of line L+1, not
   inside line L, because the overrun held the bus to the end of the line.
2. Follow it to the MARIA write to `$0020`, a little later on line L+1. That is one
   line early. Select the write, then **Show in listing** to see the `STA BACKGRND`
   in `Nmi`.

### Fix both

First make the objects narrower: set `WIDTH = $1C`. A line now costs 296 dots, or
321 on the last line, all 14 objects are drawn and the DMA releases at dot 352 of
line L (tick 704). The colour bug is still there and now tears line L: the write
lands partway across the picture, two lines early.

Then make the handler wait for the two line boundaries:

```asm
Nmi
        pha
        sta WSYNC       ; to line L+1
        sta WSYNC       ; to line L+2
        lda #$34
        sta BACKGRND
        pla
Irq     rti
```

In the event grid the write to `$0020` should now sit near the start of line L+2,
before the picture begins (dot 134, tick 268). Had you fixed only the handler, the
late DLI would have put the colour on line L+3: an overrun moves your interrupts.

## Integrity effects

- **Opening the debugger ends the claim.** While a claim is held the debugger refuses.
- **Entering a claim** needs a fresh power-on. It is refused while anything is
  capturing, a breakpoint or step is armed, a freeze is held or the audio page is
  selected, and after input or a debugger edit until you power-cycle.
- **Hardcore** is refused for every 7800 title today: no build and title is approved.
  Ranked and Verify have their own requirements in
  `crates/top-session/src/a7800/claims.rs`.
- **Observation does not change the machine.** Captures and detectors only watch, but
  the console runs slower while they are on.
- **Edits mark the session** as modified, so no claim can follow.

## Limits at a glance

- Freeze search results by address on **Edit & freeze**.
- Conditional rules support **Stop** on every match.
- Read and write watchpoints are available through GDB only.
- A 2600 cartridge on 7800 hardware loads no symbol sidecars.
- Captures are per field and bounded, except the code / data log, and leaving a page
  drops its record.
- The profiler has no interrupt accounting and no inclusive time.
- The high-score editor edits raw bytes.
