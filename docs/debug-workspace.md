# Mega Drive debugger workspace

Start a stand-alone Mega Drive game and choose **Debug → Open debugger**.
Integrity mode blocks debugging. The additional panels described here are
specific to the native Mega Drive. Choose **68000** or **Z80** in the top
row to switch CPU context. Use Tab and Shift+Tab to move between controls
and Enter to activate a focused button. The default F5 binding pauses or
continues, and F10 steps the selected CPU.

## Layout presets

The **Layout** row above the workspace switches between three presets.
**Debug** shows the CPU workspace and follows the program counter.
**Graphics** opens the video chip's panel (Raster on the Mega Drive, LSPC
on the Neo Geo, the Graphics page of Hardware on the Neo Geo Pocket, Debug
render on the Atari 2600). **Audio** opens the sound chip's panel (Audio,
YM2610, the Sound page of Hardware, TIA sound). Choosing a panel by hand
leaves the preset. In the Developer view, the command palette (Ctrl+K, or
⌘K on macOS) lists the same presets as **Debugger layout: …** and opens the
workspace first when it is closed.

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

## Watch values while the game runs

The **RAM watch** list sits below the search in the **Search** panel. A row is
a physical space, a hexadecimal offset, a width, a byte order, a sign and a
label of your choice. The list holds up to 64 rows.

1. Choose **Watch** beside a search match to add it with the format of the
   search. Or fill in **Watch storage**, **Watch hex offset** and the format
   under the list and choose **Add watch**.
2. Let the game run. Each row shows its value now, in decimal, and the value
   it had before its last change. Reading a watch changes nothing in the
   machine.
3. Type in the first cell of a row to name it. **Remove** takes the row off
   the list.
4. Pause and choose **Freeze** in a row to hold its bytes as they are. It is
   the same freeze as the one of a search match and is listed under
   **Edit & freeze**.

A row reads `not readable` when the session refuses the read. The list is
kept for each game beside its savestates: it is read when the game starts
and saved when the game closes, if it changed.

## Measure a run

Start capture before the event of interest, then run or step and pause to
inspect the result. Changing panels leaves active collectors running.
Stopping capture discards its history. Check gap and eviction counters
before drawing conclusions from missing records.

| Panel | What to look for |
| --- | --- |
| Trace | Select the CPUs, ring size and optional registers before starting. Instructions appear newest first. On Neo Geo AES, MVS and CD, register capture records the 68000 or Z80 registers at instruction start. |
| Code / data | Select a storage row and enter a hex offset to see executed bytes, operands, reads, writes and modified code. A byte can have several classifications. On the Neo Geo CD the rows are program RAM, system ROM and Z80 RAM, keyed by physical offset, and the export lists each run of classified bytes with its disassembly. |
| DMA / FIFO | Inspect transfer destinations, completion and FIFO stalls. Enable **Track last writer** for attribution in the memory viewer. |
| Bus / IRQ | Compare waits by CPU and inspect interrupt masking and latency. On the Neo Geo family it shows the waits of each master, the 68000's interrupt latency, the 68000 to Z80 mailbox with its NMI and reply, and the watchdog, with gap and drop counters. On the Neo Geo CD it also shows each program DMA with its mode, source (program RAM address, or the decoder buffer address and the CD sector it holds), destination and length, who owns the main bus while the DMA runs and how many ticks the 68000 lost to it. It is read-only and opt-in. |
| Events | On the Neo Geo family, a line × dot map of one field with the same events as a list: LSPC and palette writes, interrupt levels and acknowledges, the 68000 to Z80 mailbox, YM2610 writes and, on the Neo Geo CD, data sectors and program DMA. Pick the field, hide groups, and click a mark to select it. A position is derived from the event's tick, not sampled from the chip. It is read-only and opt-in, and shares one observer with Bus / IRQ. The map is the one the Mega Drive event viewer uses. |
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

### PC-FX timing and capture

**Bus / Cache / IRQ** measures V810 beats from grant to actual application,
including device retries, and groups them by decoded bus region. IRQ latency
starts when the board presents a level at the CPU pin and ends at first
acceptance, including any time spent masked in the V810. Unpaired events
increment the gap counters. Cache occupancy counts valid sub-blocks even
while lookup is disabled. Evictions count demand refills that replace a
valid tag. Software invalidate, restore and reset do not count as evictions.

The V810 trace uses the words that retired, including cache hits. Code / data
shows physical DRAM, BIOS and fitted backup storage. The profiler measures
reference ticks from instruction issue to retirement, including the board
waits in that interval, and follows observed calls and exception entries.
The optional guest detectors report a fatal synchronous exception with
PSW.NP set, as documented in the V810 specification, and a data access that
no device of the console answers. The areas of optional hardware (FX-BMP,
FXGA and the SCSI adapter) are left out, because programs probe them.

### Neo Geo guest-fault detectors

On the Neo Geo family the probe also offers passive guest-fault detectors
(`Probe::set_neo_faults`, `neo_faults_view`). They report where a program leans
on behaviour the hardware does not promise: VRAM accesses closer than the SNK
minimum, a watchdog left unkicked for most of its period, more than 96 sprites
on a line, a Z80 command posted with the NMI disabled, a byte write to the
low half of an LSPC register, a palette access while the picture is drawn, and a
read of an address that nothing drives. Each finding names the spec statement behind it,
and the 7/8 watchdog threshold is the debugger's own policy. They are opt-in and read-only. On the desktop, open **Guest faults**
and select **Start detectors**, then run or step. Each rule keeps one finding
with a count and its worst measurement. **Copy prompt** includes the spec
statement.

### NES, SNES, 3DO and Neo Geo Pocket guest-fault detectors

On the NES, Famicom, SNES, 3DO and Neo Geo Pocket, opening **Guest faults** starts the detectors,
and leaving the page or closing the debugger stops them and drops the findings.
There is no start button. They are off in a new session, because observing every
access slows the game down. The uninitialised-memory rule of the NES and SNES
needs the detectors to run from power-on, so it stays off when the page opens
later; the page says so.

The Neo Geo Pocket has one rule: the watchdog ran out because the program did not
restart it in time. It needs a console BIOS, because the detector recognises the
watchdog by the handlers that the BIOS names.

## Connect a local debugger

Open **GDB**, choose a port and select **Start GDB server**. Use
`target remote 127.0.0.1:2345` in `m68k-elf-gdb` with the displayed port.
The desktop binds to loopback. Memory and register writes require opting in
before starting the server. Select **Stop GDB server** when finished.
Enabling integrity mode from the desktop also stops the server.

## Atari 2600 debugger

The workspace also opens on an Atari 2600 game and stops the 6507. Its panels,
steps, event viewer, debug render, detectors, symbols and integrity effects are
in the [Atari 2600 debugger guide](debug-atari-2600.md).

See the [Game Boy and Game Boy Color debugger guide](debug-game-boy.md) for the SM83 workspace and homebrew workflows.

See the [Atari 5200 debugger guide](debug-atari-5200.md) for SALLY, ANTIC, GTIA, POKEY, symbols and CDL export.

See the [Atari XEGS debugger guide](debug-atari-xegs.md) for the SALLY workspace, physical bank coverage and MCP export.

See the [Atari Lynx debugger guide](debug-atari-lynx.md) for the 65SC02, Suzy, Mikey, event viewer, audio, symbol and guest-fault workflows.

See the [Atari 7800 debugger guide](debug-atari-7800.md) for the SALLY and MARIA pages, DMA budget, audio, high-score and GDB workflows.

## PC-FX

Select **V810** for the 32-bit memory map and disassembly, the general and
system registers, and the floating-point status bits from PSW. Floating-point
instructions use the same general registers for their 32-bit operands and
results. The listing reads storage through side-effect-free peeks. It can
differ from an instruction already fetched or held in the guest cache.

In **Memory and I/O rules**, select the address space, access and phase.
Addresses match the start of each physical bus beat, so a word split across
the 16-bit bus can match two addresses. Lane bits refer to byte positions
within the aligned 32-bit word. Before rules stop at the edge before issue.
After rules include the observed status and value and stop at the exclusive
cut after the effect. Execute rules stop before the instruction starts.
Use `v810.r0` through `v810.r31`, `v810.PSW`, `v810.TKCW`, PSW flag names
such as `v810.FIV`, `pc`, and `tick` in conditions. Access conditions also
receive `address`, `lanes`, `value` when available, and `status` after the
effect. `peek8(v810, address)` and `peek16le(io, address)` read without port
side effects.

**Step** stops after a retirement. **Over** follows a retired JAL to its
fall-through address at the original stack pointer. **Out** follows calls
and the conventional `JMP [r31]` link return. It can also follow RETI out of
an exception handler. Run to Address and other pending navigation survive
an intervening user breakpoint. Navigation expires after 60 field ends.

Select a physical RAM or backup view to search, edit or freeze bytes.
Edits and freeze reassertions go into the undo transcript. Register edits
require an instruction boundary. Explicit edits to a backup store keep
that store private to the session. **Track last writer** attributes applied
guest writes to the issuing instruction, including writes through backup
mirrors. Inspection, stops and last-writer capture preserve the board's
schedule and retained A/V prefix.

## PC Engine

The HuC6280 listing shows the logical PC and the physical bank and offset.
Enter a logical hexadecimal address or a physical address such as `F8:0100`
in **Go to listing**. A breakpoint set on a physical row follows that bank
when the MPRs map it to a different logical page. Physical disassembly reads
within one bank at a time. Relative operands that cross its edge are shown as
signed displacements because their physical target depends on the MPR mapping.

In **CPU access rules**, choose logical addresses, physical bank addresses, or
MPR indices 0–7. Read and write rules can stop before or after a bus strobe.
A before-read rule sees no sampled byte. An execute stop leaves the opcode
strobe due and admits edits to the architectural registers, including the MPRs.
The speed, timer and interrupt rows are inspection values.

Last-writer tracking follows backing bytes across mirrors and mapper changes.
Memory searches and freezes use linear writable RAM views. Freezes apply at
field boundaries. The transcript can undo or redo the newest memory or
register change at the same cut. Edits through CPU addresses resolve to
writable storage when admitted. Use the linear Arcade Card RAM and ADPCM RAM
views to edit those stores directly.

**Trace** records the bytes fetched by the HuC6280, with optional registers and
MPRs. The bank prefix comes from the opcode fetch. SF2 window banks keep the
MPR bank in the low byte. A non-default backing adds one plus the cartridge's
512 KiB chunk number in the high byte.

**Code / data** attributes accesses to backing bytes. Mirrors share coverage.
Different backing banks behind the same mapper window keep separate flags.
**Copy ca65 source** exports the fitted ROM in 8 KiB segments in storage order,
with covered instructions and per-byte flags in comments. The byte directives
preserve aliases, overlaps and instructions spanning two banks.

**Profile** counts master clocks from the start of each instruction through
retirement, including waits. It tracks calls, returns and interrupt frames
with bank-qualified entries. Interrupt entry time before the first handler
instruction is outside the profile.

**Guest faults** reports controller reads below the usual select delay,
palette writes during active output, and eligible IRQ1 or IRQ2 pulses that
were sampled and withdrew during a block transfer. These findings do not
change guest execution.

**PCE events** maps one field by line and master clock: CPU writes to the VDC,
VCE and PSG ports, VDC status bits, interrupt inputs and vector fetches, SATB
and VRAM DMA words, ADPCM RAM writes and, on CD units, sectors and the nibbles
the ADPCM decoder reads. Pick a field, hide groups, and click a mark or a row
to select it. When an instruction had started, **Show in listing** opens it.
The capture keeps the last complete field and the open one, up to 32,768
events each, and reads retained execution only.

## NES and Famicom Disk System

Memory searches and freezes take installed RAM: work RAM, cartridge RAM, CHR
RAM, the nametables, the palette and OAM. A freeze is put back when a field
opens between two instructions, so a frozen byte can show another value until
then.

**Edit & freeze** lists neighbouring frozen bytes as one freeze. A memory
write needs the processor between instructions, so step one instruction
first. Edits have no undo, and the registers cannot be written.

**Track last writer** names the instruction that was running when a byte of
RAM was written. A byte that the PPU or a DMA stored during that instruction
is charged to it too. Coverage starts where tracking was switched on, and
starts again after a state load, a rewind or a step back.

## Game Boy Advance

**GBA events** records accepted activity on a 228-line × 308-dot raster.
Select a field, filter categories or DMA channels, and select a mark or a
list row. The label `D251+3` means dot 251, cycle 3 within that dot. The
HBlank band starts at oscillator cycle 1007. Open an event's ARM instruction
when it has a recorded PC, or open the associated I/O, DMA, timer or audio page.
FIFO requests and the DMA bus beats they cause are separate events.

**GBA PPU** reads physical graphics memory and the current PPU latches. Pick
a character block, BG map, bitmap page, OBJ entry, or palette. Click a palette
swatch and apply a 16-bit palette word while paused. The tile, map, bitmap and
OBJ pages also admit raw VRAM or OAM halfword edits. A write takes effect when
the debugger's queued mutation enters the accepted prefix. Save PNG exports the
selected preview. The Layers page recomposes settled pixels on the current
visible line using the current palette and fetch buffers. Its toggles act on
that preview. The OBJ cycle cost uses current OAM and the selected line.
The window view shows the configured rectangles and the sampled OBJ window on
the current line.

**GBA I/O** exposes named display and interrupt fields, programmed DMA registers
and live transfer cursors, timer reload and cascade settings, WAITCNT and the
prefetch queue. **GBA audio** shows the four PSG generators, both wave banks
and both Direct Sound FIFOs. Mute and solo control the host playback mix.
Movie and verification evidence use the canonical mix.
