# Atari 5200 debugger workspace

Start a stand-alone Atari 5200 game and choose **Debug → Open debugger**.
Entering the debugger ends an active integrity claim. The CPU workspace shows
SALLY's registers, memory, disassembly and breakpoints. The listing follows
the current cartridge mapping and marks undocumented opcodes with an asterisk.
The default F5 binding pauses or continues and F10 steps the CPU.

## Stop and step

- At a CPU address, set an instruction breakpoint with `$4000` or select
  **Break here** on a disassembly row. `01:4000` stops at that address when
  cartridge bank 1 is mapped. Bank numbers and addresses are hexadecimal.
- **Step over**, **Step out** and **Run to cursor** navigate at instruction
  boundaries. **Step field** runs to the next field boundary.
- **Step line**, **To WSYNC** and **To beam** stop on the next line, the next
  WSYNC write or the requested line and colour clock. ANTIC has 262 lines
  per field and 228 colour clocks per line.
- Use access rules to catch reads and writes. The interrupt choices include
  **DLI NMI**, **VBI NMI** and **POKEY IRQ**.

### Expressions

Use `cpu.PC`, `cpu.A`, `cpu.X`, `cpu.Y`, `cpu.S` and `cpu.P` for
registers. `scanline` is the physical ANTIC line, `cycle` is its CPU
slot (0–113), `frame` counts elapsed field boundaries and `tick` is the
scheduler edge. A post-access rule can match the transferred byte with
`address == gtia.COLBK && value == $28`. Use `peek8(cpu, antic.NMIST) & $80`
to inspect the high bit of ANTIC's interrupt status. `peek16le` and
`peek16be` read two bytes in the selected order. These reads use the current
mapper selection without triggering bank switches or chip side effects.
See the [Atari 5200 expression reference](debug-expressions.md#atari-5200).

## Names and source

Place sidecar files beside the cartridge image with the same base name, then
open the game. The loader recognizes MADS and xasm label tables and
listings, ATasm symbols and listings, DASM symbols and listings, ld65
`.dbg` and llvm-mos ELF. It checks `.lab`, `.lst`, `.sym`, `.dbg`
and `.elf`, as well as an appended `.elf` such as `game.bin.elf`.
For source excerpts, keep the files referenced by the debug data alongside
the image.

Use **Symbols** to search by name, address or sidecar file. The listing and
memory buttons open the logical CPU address using the current mapping.
The breakpoint button uses the symbol name. If an unqualified name is
ambiguous, enter a bank-qualified name such as `01:DRAW` in the breakpoint
field. Where the sidecar supplies a payload offset, the breakpoint follows
that physical byte across its mirrors. Label-only files supply names without
source lines.

The source excerpt follows the stopped instruction. Turn on **Interleave
disassembly** to see the instructions for each displayed line in the mapped
bank. A source line breakpoint can bind to the next line that produced code.
Enter `file:line` or use the controls on the source row. **Step source**
runs until execution reaches another source line, entering calls. If the
current instruction has no source line, it steps one instruction.

## Find and hold a value

**CPU bus** reads use the current mapping. **DRAM**, **ROM** and **BIOS**
show physical storage. ROM offsets count from the start of the cartridge
payload, including all banks. GTIA, ANTIC and POKEY write shadows show the
last observed write to each register after it has been written.

Pause and use **Search** to sample physical DRAM. Run the program, pause
again and refine the search when the value changes. Use **Freeze** beside a
current match to reapply its bytes at field boundaries. **Edit & freeze**
accepts DRAM bytes and stopped register edits, and contains the freeze
list and undo/redo controls. Enable **Track last writer** in the memory
viewer to attribute subsequent writes. See the [5200 mutation
rules](debug-mutation.md#46-atari-5200-sally).

## Measure a run

| Panel | What to look for |
| --- | --- |
| Display list | ANTIC's decoded list, screen data, character set and player/missile storage. |
| ANTIC DMA | The **DMA map** shows the recorded owner of each CPU slot. **Events** shows register writes and interrupt timing. **Cycle budget** counts observed CPU slots against the slots spent on screen and interrupt lines. |
| GTIA | Live registers, collisions and debug rendering. |
| POKEY | Sound channels, timers, interrupts, potentiometer state and I/O. |
| Trace | Start a bounded SALLY instruction log before running. The disassembly and names use each recorded instruction's bank. **Stop and discard** drops the retained trace. |
| Code / data | See opcode, operand, read and write classifications by physical byte in DRAM, cartridge ROM and BIOS. A byte can have several classifications. |
| Profiler | Inspect SALLY costs by address and bank, and costs attributed to interrupt handlers. These are emulated timing measurements. |
| Guest faults | Choose **Start detectors** before reproducing a problem. The findings include ANTIC list or screen wraps, interrupt and POKEY timing, uninitialized DRAM, stack overflow, CPU jams and writes to mapper hotspots. |

## Export what ran as assembler source

1. Open **Code / data** and choose **Start logging**.
2. Run the parts of the program you want decoded, then pause. To collect code
   from a switched bank, run that code while the bank is mapped.
3. While logging is enabled, choose **Copy MADS source** or **Copy ca65
   source**. Save the clipboard as `cart.asm`.

The export covers the cartridge payload in file order. Its assembly origins
describe the mapper's CPU windows, so different banks can have the same
origin. Loaded cartridge symbols become assembler-safe labels. Confirmed
instruction rows use the SALLY disassembler. Unobserved and data bytes use
byte directives, and undecodable, overlapping or nonportable instruction
encodings keep their original bytes. DRAM, BIOS and the optional CART
container header are outside the export.

With [MADS](https://mads.atari8.info/mads_eng.html), assemble directly to a
raw payload:

```sh
mads cart.asm -o:cart.bin
```

With [ca65 and ld65](https://cc65.github.io/doc/), extract the linker
configuration embedded in the listing and assemble:

```sh
sed -n 's/^; ld65 | //p' cart.asm > cart.cfg
ca65 cart.asm -o cart.o
ld65 -C cart.cfg cart.o -o cart.bin
```
