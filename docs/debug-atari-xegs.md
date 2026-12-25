# Atari XEGS debugger workspace

Start an Atari XEGS session with a cartridge and choose **Debug → Open debugger**
in Developer view. For a scripted launch, see the [XEGS headless guide](atari-xegs-headless.md).
Use the **Debug** layout for SALLY's registers, memory, disassembly and breakpoints.
The listing follows the current CPU mapping. Turn off run-ahead to use the debugger.

## Stop and step

- Enter `$A000` for a breakpoint at a CPU address. Enter `03:A000` to stop there
  when cartridge bank `$03` is mapped. The bank and address are hexadecimal.
- Use `CART:A000` for any cartridge bank, `RAM:A000` for DRAM or one of the
  `OS:`, `BASIC:` and `GAME:` prefixes for the selected firmware ROM.
- Step by instruction, over a call, out of a call or to the cursor. Raster
  steps can run to the next line, field, WSYNC write or a selected beam position.
- Use conditional read and write rules to catch transfers. A post-access rule
  can match the transferred byte with `address == gtia.COLBK && value == $28`.
  Named DLI, VBI and POKEY interrupt break rules are unavailable on XEGS.

### Expressions

Use `cpu.PC`, `cpu.A`, `cpu.X`, `cpu.Y`, `cpu.S` and `cpu.P` for registers.
`scanline`, `cycle`, `frame` and `tick` describe emulated time.
`peek8(cpu, pia.PORTB)` reads through the current mapping without a bus strobe.
See the [Atari XEGS expression reference](debug-expressions.md#atari-xegs)
for storage predicates, chip addresses and multi-byte peeks.

## Names

Assembler symbols beside the cartridge image load with it. They name lines and
operands in the listing, and **Break at** accepts them. The listing also names
the hardware registers and the documented OS variables.
See [Atari XEGS symbols](debug-symbols.md#atari-xegs) for the formats and how
names follow the banks.

## Find and hold a value

**CPU bus** follows the current mapping. **DRAM** and each fitted ROM show physical
storage. **PIA and map** shows the PIA ports and the ranges selected by PORTB and
the cartridge. The last-writer tracker covers DRAM and the PIA write shadow.

Pause the guest and use **Search** to sample physical DRAM. Run the program and
refine the search after a value changes. Freezing a result reapplies its bytes
at field boundaries. **Edit & freeze** accepts DRAM and stopped register edits
and offers undo and redo. CPU bus edits require the address to map to DRAM.
ROM views are read-only.

## Inspect and record a run

| Panel | What it shows |
| --- | --- |
| Display list | ANTIC's decoded list, screen data, character set and player/missile storage. |
| ANTIC DMA | Recorded slot owners, register writes, interrupt timing and cycle budgets. The field has 262 lines in NTSC or 312 in PAL. |
| GTIA | Live registers, collisions and debug rendering. |
| POKEY | Sound channels, timers, interrupts, potentiometer state and I/O. Mute and solo affect host playback. |
| Guest faults | Choose **Start detectors** before reproducing a problem. The findings are writes to firmware ROM, writes to the cartridge control page with no cartridge fitted, and CPU jams. |
| Trace | A bounded instruction log with bytes, PC and cartridge bank. |
| Code / data | Opcode, operand, read and write flags by physical byte in DRAM and fitted ROMs. |

The trace and code/data log start off. Start the collector before the run you
want to inspect. Source-level debugging and the instruction profiler are
unavailable on XEGS.

## Export what ran as assembler source

1. Open **Code / data** and choose **Start logging**.
2. Run the paths you want decoded, including code in each relevant switched
   bank, then pause.
3. Choose **Copy ca65 source** or **Copy MADS source** while logging is enabled.
   Save the clipboard as `cart.asm`.

The export emits the mounted cartridge ROM in CPU byte order. Bank origins
describe the mapper's CPU windows, so different banks can have the same origin.
The last bank of a split-window XEGS mapper uses its fixed upper window.
Confirmed instructions use SALLY mnemonics. Data, unobserved bytes and
encodings that the assembler might change use byte directives. For images
whose wiring changes the byte order, the listing uses the decoded image.
The CART header and firmware ROMs are outside the export.

To assemble a raw payload with MADS, run `mads cart.asm -o:cart.bin`.
For ca65, extract the ld65 configuration embedded in the listing and assemble.

```sh
sed -n 's/^; ld65 | //p' cart.asm > cart.cfg
ca65 cart.asm -o cart.o
ld65 -C cart.cfg cart.o -o cart.bin
```

## MCP

Load a cartridge with `session.load_rom` using `system: "a8"`. The [headless
guide](atari-xegs-headless.md#application-and-mcp) lists the launch options.
For an instruction breakpoint at `0xA000` in bank 3, call `breakpoint.create`
with `address: "0xA000"` and `condition: "bank == 3"`.

- Call `trace.enable` with `cpu: "sally"` and optional `length` or
  `registers`. Advance with `run.step_frames`, read entries with `trace.get`,
  then call `trace.disable` to discard the trace. `trace.start` and
  `trace.stop` measure a time window.
- Call `cdl.start` with `cpu: "sally"`, then run. Use `cdl.status` for a
  summary, or `cdl.get` with `memory: "Cartridge ROM"`, `offset` and
  `length` for flags at physical offsets. `cdl.export` writes coverage data
  when given a `path`.
- Call `disasm.export` with `format: "asm"` and `path: "cart.asm"` for
  ca65 source. `cdl.stop` retains a snapshot for export after logging stops.
  A mounted cartridge is required for assembler export.
