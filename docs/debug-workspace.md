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

## Measure a run

Start capture before the event of interest, then run or step and pause to
inspect the result. Changing panels leaves active collectors running.
Stopping capture discards its history. Check gap and eviction counters
before drawing conclusions from missing records.

| Panel | What to look for |
| --- | --- |
| Trace | Select the CPUs, ring size and optional registers before starting. Instructions appear newest first. The Neo Geo family offers no register capture. |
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

### Neo Geo guest-fault detectors

On the Neo Geo family the probe also offers passive guest-fault detectors
(`Probe::set_neo_faults`, `neo_faults_view`). They report where a program leans
on behaviour the hardware does not promise: VRAM accesses closer than the SNK
minimum, a watchdog left unkicked for most of its period, more than 96 sprites
on a line, and a Z80 command posted with the NMI disabled. Each finding names
the spec statement behind it, and the 7/8 watchdog threshold is the debugger's
own policy. They are opt-in and read-only, and the desktop has no panel for
them yet.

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

See the [Atari Lynx debugger guide](debug-atari-lynx.md) for the 65SC02, Suzy, Mikey, event viewer, audio, symbol and guest-fault workflows.
