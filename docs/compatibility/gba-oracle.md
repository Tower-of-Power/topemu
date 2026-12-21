# Game Boy Advance: oracle proof and media inventory (#461)

Research run of 2026-12-21 for M-GBA P0b (epic #458). No TopEmu build was
involved. Media is referred to by SHA-1 only.

## Verdict

The Mesen-for-ai oracle runs GBA headlessly and deterministically from an
existing MesenCE build. It can serve as a runnable differential for code
coverage, instruction timing, I/O writes, DMA data and IRQ entry, with these
limits:

- The MCP tools alone export **none** of the three event classes the issue
  asks for as a log (CPU trace, I/O writes with position, DMA and IRQ). Those
  come from a custom Lua script run through `scripts/run_headless.sh`. Only
  CDL has an MCP export.
- **DMA has no tag.** DMA accesses look like CPU reads and writes to Lua.
- **IRQ raise is not an event.** It has to be polled from `IF`.

For DMA attribution and IRQ raise time the differential is therefore an
investigation tool, not an automatic gate. It is not a cut dependency.

## Build and setup

| Item | Value |
|---|---|
| Emulator | MesenCE 2.2.1, source commit [`20ba206cef5ba207c21203176d02cb9f43dda9fb`](https://github.com/SourMesen/Mesen2/commit/20ba206cef5ba207c21203176d02cb9f43dda9fb) |
| Local changes in that tree | `Core/Debugger/LuaApi.cpp` (`setInput` stack fix) and two files under `Core/PCE`; nothing under `Core/GBA` |
| `Mesen` SHA-256 | `f6ad16a68c5a306a01791a341d70662d956960e9d9cb215651b2d030629fa0c2` |
| `MesenCore.so` SHA-256 | `0eecec73d3ab0700bd931dbe5cbde1a32e7546652dec87d74c3722a22a50a233` |
| `Mesen.dll` SHA-256 | `036f6e56e44d20271329988008fe56491895aaffc187eeb9f0862241fb986f8b` |
| Mesen-for-ai | commit `3856ee25a00e7afb98b70514f73dd87ccc32a603` |
| Host | ingrid, `xvfb-run`, `--testrunner` |
| BIOS | GBA boot ROM, World, SHA-1 `300c20df6731a33952ded8c436f7f186d25d3492` |

Nothing was compiled from emulator source.

Mesen-for-ai does not set up a GBA BIOS. Its runner creates an empty Mesen
home, so `MESEN_BIN` was pointed at this wrapper:

```sh
#!/usr/bin/env bash
set -euo pipefail
cfg="$HOME/.config/MesenCE"      # the runner's isolated session home
mkdir -p "$cfg/Firmware"
cp "$GBA_BIOS" "$cfg/Firmware/gba_bios.bin"
python3 -I -c 'import json,sys;p=sys.argv[1];d=json.load(open(p));d["Gba"]["SkipBootScreen"]=True;json.dump(d,open(p,"w"))' "$cfg/settings.json"
exec "$REAL_MESEN" "$@"
```

The other settings are the runner's defaults (`Gba.RamPowerOnState = 1`,
all zeros).

## Traps

1. **A missing BIOS is silent.** The ROM loads and runs with exit code 0, but
   the IRQ vector at `0x18` reads zero and execution goes wrong after the
   first interrupt. A harness must check that the BIOS file is in place.
2. **Reset kills the process.** `run.step_frames(reset=true)` on a GBA session
   closes the bridge. A plain Lua `emu.reset()` from `endFrame` exits with
   code 255. Start a new session and use `reset=false`. The skills' advice to
   use `reset=true` for evidence runs does not apply to GBA.
3. **The MCP session misses the first 3695 cycles.** The daemon holds at the
   first `startFrame` event. With skip-boot the machine starts at line 225, so
   three lines of the program have already run. `trace.start` on a new session
   reported clock 3695. A write watch armed there saw no register write from
   the jsmolka `arm` test in three frames, while a Lua script loaded by the
   runner saw its one write (`DISPCNT`, at cycle 91).
4. **Callback values are cut to 8 bits for `exec`.** Read the opcode from
   `pipeline.execute.opCode` or from memory.
5. **MCP watch and breakpoint events have no PC.** The bridge looks for a
   `pc` key in the CPU state, and the GBA state has only `r15`. Events give address, value and cycle
   only.
6. **`r15` is the prefetch address.** Use `pipeline.execute.address` for the
   instruction that made an access.

## What can be exported

| Need | Available | How | Limits |
|---|---|---|---|
| CPU trace with cycle cost, including wait states | Yes, Lua | `exec` memory callback over ROM, IWRAM and BIOS; `emu.getMasterClock()` deltas; registers from `emu.getCpuState` | The delta between two callbacks belongs to the earlier instruction and includes DMA time and any fetch penalty it caused. No disassembly. No split into N, S and I cycles |
| I/O register writes with line and dot | Yes, Lua | `write` callback on `0x04000000-0x040003FF`; `ppu.scanline` and `ppu.cycle` (0 to 1231, dot is `cycle/4`) from `emu.getState()` | No access width. From reading the core, the value is passed before truncation to that width |
| DMA transfers | Data and timing, Lua | Reads and writes appear as ordinary callbacks | No channel or DMA flag. Attribute by address against `dmaController.ch[n].source`, `.destination` and `.control`, the only DMA fields in the state |
| IRQ taken | Yes, Lua | `emu.eventType.irq` | Fires after exception entry, at the handler |
| IRQ raised | Indirect | Poll `memoryManager.if`, `ie`, `ime` in the `exec` callback | Resolution is one instruction |
| CDL per ROM byte | Yes, MCP and Lua | `cdl.export` with `gbaPrgRom`, or `emu.getCdlData` | ROM only, not code run from RAM. Code `0x01`, data `0x02`, jump target `0x04`, sub entry `0x08`; the Thumb bit `0x20` shows only in `raw`. Opcode fetches do not mark data; DMA reads do (the probe's four-word table, read only by DMA3, is marked data) |
| Screen, state, registers | Yes, MCP | `video.export_frame`, `console.state`, `cpu.registers` | |
| Full-run counters | Yes, MCP | `trace.start` / `trace.stop` | Frames and cycles only, not an instruction log |

The MesenCE core also has a GBA trace logger and an event viewer that tags DMA
accesses and IRQs with line and cycle. Neither is reachable from Lua or MCP.
They sit behind the native debugger interface; a harness for it was not built
or tested.

## Evidence

### Synthetic probe ROM

A hand-written ROM (source in the appendix, SHA-1
`6b5b97d6d7b6e9ca6b440da1c27ccd9dd6e047b7`) did an immediate DMA3 with IRQ, a
VBlank DMA0, a timer IRQ, a VBlank IRQ, ARM and Thumb code in ROM, code in
IWRAM and a `WAITCNT` change. Two 4-frame runs gave byte-identical event logs.

Cycle deltas with `WAITCNT = 0` agree with GBATEK's access times (ROM 4/2
wait states on a 16-bit bus, EWRAM 2 wait states on a 16-bit bus):

| Instruction | Code in | Data in | Cycles |
|---|---|---|---|
| ARM `mov r0, r0` | ROM | none | 6 |
| ARM `ldr` | ROM | IWRAM | 10 |
| ARM `ldr` | ROM | EWRAM | 15 |
| ARM `ldrh` | ROM | EWRAM | 12 |
| Thumb `mov r8, r8` | ROM | none | 3 |
| Thumb `ldr` | ROM | IWRAM | 7 |
| Thumb `ldr` | ROM | EWRAM | 12 |
| ARM `mov r0, r0` | IWRAM | none | 1 |
| ARM `ldr` | IWRAM | IWRAM | 3 |
| ARM `ldr` | IWRAM | EWRAM | 8 |
| ARM `mov r0, r0` after `WAITCNT = 0x4317` (prefetch on) | ROM | none | 4 |

Also seen: DMA3 moved four words ROM to EWRAM at 12 cycles per word; DMA0
copied two words at line 160, cycle 16 and 28; `IF` showed `0x0800` (DMA3),
`0x0008` (timer 0) and `0x0001` (VBlank); the 188 header bytes the program
never touched stayed unmarked in the CDL.

### Public test ROMs through MCP

[`jsmolka/gba-tests`](https://github.com/jsmolka/gba-tests) at
`a7113b67e63f83a9b321696ddd7042ccfad6c881` (MIT). Each ROM ran twice for 60
frames in a new session; the frame and the CDL export were byte-identical
between runs, and each reached the same "All tests passed" screen.

| ROM | SHA-1 | CDL code / data / size in bytes |
|---|---|---|
| `arm/arm.gba` | `753d7f40f50735bf13faab215cf9268f76cf9065` | 5584 / 76 / 8824 |
| `thumb/thumb.gba` | `bdcf58182e9a99b388acba5fbca87ac31e8f58eb` | 1946 / 76 / 3680 |
| `memory/memory.gba` | `5f989b9a4017f16a431f76fd78a95e9799aa8fca` | 912 / 80 / 2172 |

`session.load_rom`, `run.step_frames`, `video.export_frame`, `cpu.registers`,
`console.state`, `cdl.start`, `cdl.export`, `trace.start`, `trace.stop`,
`watch.create`, `watch.list` and `breakpoint.create` were exercised. A write
watch over the I/O range returned the probe ROM's timer and VBlank
acknowledgements.
`input.*`, `cpu.read_memory`, `cpu.write_memory`, `cdl.get` and the delete
tools were not.

## Media inventory

Source: the owner's MEGA corpus, `No-Intro/`, listed on 2026-12-21. The main
set, which failed with an I/O error on 2026-12-17, listed cleanly. Every entry
is a ZIP. `rclone` could not reach the `mega:` remote (connection refused), so
listings and the few copies used the FUSE mount, one directory or file at a
time.

| Set (`Nintendo - Game Boy Advance…`) | Files | Bytes (zipped) |
|---|---|---|
| main | 3592 | 14614314214 |
| Aftermarket | 235 | 507473822 |
| Multiboot | 100 | 8845424 |
| e-Reader | 3263 | 12482818 |
| e-Reader Aftermarket | 10 | 62857 |
| Video | 44 | 1611418142 |
| Video Aftermarket | 64 | 1524621717 |
| Video Private | 1 | 91532634 |
| Play-Yan | 15 | 2189202 |
| Private | 19 | 79674538 |

A `Source Code - Nintendo - Game Boy Advance` directory is also present. It
was not opened.

### BIOS

`300c20df6731a33952ded8c436f7f186d25d3492`, 16 KiB, in
`~/corpus/tower-of-power/bios/gba/gba_bios.bin`. It matches the ROM inside the
No-Intro `[BIOS] … Boot ROM (World)` ZIP. The pool also holds the Beta,
GameCube and two GBC-mode boot ROM ZIPs.

### e-Reader cartridges (main set)

| Entry | Bytes | SHA-1 |
|---|---|---|
| `e-Reader (USA)` | 8388608 | `4b7005e81ee9ffee333b3f6095c3611800b56588` |
| `Card e-Reader (Japan)` | 4194304 | `5cf045a083bf7c86a197a7f19caf7153f3e227f4` |
| `Card e-Reader+ (Japan)` | 8388608 | `2af41785dd72c664e8a1c0f1e1ce0edcd105dd5e` |

### Aging cartridges (main set)

The AGS dumps exist.

| Entry | Bytes | SHA-1 |
|---|---|---|
| `AGB Aging Cartridge (World)` and `(v1.0)` (same ROM) | 4194304 | `30b3ea4b0c2611a7d8aaf1cacbe8c3b79eb2ab78` |
| `AGS Aging Cartridge (World) (Rev 1) (v7.0)` | 4194304 | `5c73fb4074b19c5a1a9bb60fd359b528d2ed99a6` |
| `AGS Aging Cartridge (World) (v7.1)` | 8388608 | `d1da0137253de862aef724da1cfba5e2ca3cd511` |
| `AGS Aging Cartridge (World) (Rev 3) (v9.0)` | 4194304 | `4a21b60c23014750250e56a8a22b886032f0d33d` |
| `AGS Aging Cartridge (World) (v10.0)` | 1326620 | `710c858c4a10818e20c52b5e71a5e84d855db957` |

The aging cartridges were hashed, not run.

## SingleStepTests ARM7TDMI

The set exists and covers Thumb.

| Item | Value |
|---|---|
| Repository | [`SingleStepTests/ARM7TDMI`](https://github.com/SingleStepTests/ARM7TDMI) |
| Commit | `e3097d88d428752736b949d94c094d5da50f0db6` (2025-06-13) |
| Licence | MIT |
| Files | 20 ARM and 25 Thumb `v1/*.json.bin`, with `transcode_json.py` |
| Size | 50000 tests in each of the four file headers sampled |

Before using it as a gate:

- The vectors are **generated from NanoBoyAdvance**, which is also this
  project's GBA reference. Passing them shows agreement with that reference,
  not an independent check: record results as `single-source
  (NanoBoyAdvance)`.
- The README calls the set experimental. It says transaction order is
  recorded but the cycle numbers are not correct, so it cannot gate timing.
- It treats memory as flat, with no wait states or I/O.
- The README states that some unassemblable cases with `r15` write-back may
  be wrong. It also says 20000 tests per file, which the headers contradict.

It is not in the corpus yet (`~/corpus/tower-of-power/singlestep/` has no
ARM7 set). Fetching it at the commit above is a step for the CPU work. This
also bears on the vector-availability unknown U-1469.

## Requests to the owner

None. The BIOS, the e-Reader cartridges and the aging cartridges are all
present.

## Appendix: probe ROM source

Built with `llvm-mc -triple=armv4t-none-eabi -filetype=obj` and
`llvm-objcopy -O binary -j .text`. The header is empty, so it boots only with
skip-boot.

<details>
<summary>probe.s</summary>

```asm
    .syntax unified
    .cpu arm7tdmi
    .text
    .global _start
    .arm
_start:
    b main
    .space 0xBC
main:
    mov r0, #0x04000000
    ldr r1, =0x0403
    strh r1, [r0]
    mov r0, #0x12
    msr cpsr_c, r0
    ldr sp, =0x03007FA0
    mov r0, #0x1F
    msr cpsr_c, r0
    ldr sp, =0x03007F00
    @ install irq handler
    ldr r0, =0x03007FFC
    ldr r1, =(irq - _start + 0x08000000)
    str r1, [r0]
    mov r0, #0x04000000
    mov r1, #8
    strh r1, [r0, #4]
    ldr r2, =0x04000200
    ldr r1, =(1 | (1<<3) | (1<<11))
    strh r1, [r2]
    mov r1, #1
    strh r1, [r2, #8]
    @ DMA3 immediate, 4 words ROM -> EWRAM, irq on end
    add r3, r0, #0xD4
    ldr r1, =(table - _start + 0x08000000)
    str r1, [r3]
    ldr r1, =0x02000000
    str r1, [r3, #4]
    ldr r1, =0xC4000004
    str r1, [r3, #8]
    nop
    nop
    @ timing block executed from ROM (ARM)
    ldr r4, =0x02000100
    ldr r5, =0x03000100
    nop
    nop
    ldr r6, [r5]
    nop
    ldr r6, [r4]
    nop
    ldrh r6, [r4]
    nop
    mul r7, r1, r1
    nop
    @ thumb
    adr r0, thumbcode + 1
    bx r0
    .thumb
thumbcode:
    nop
    nop
    ldr r1, [r5]
    nop
    ldr r1, [r4]
    nop
    adr r0, back
    bx r0
    .balign 4
    .arm
back:
    @ copy iwram snippet and call it
    ldr r0, =(iw - _start + 0x08000000)
    ldr r1, =0x03000000
    mov r2, #(iw_end - iw)
copy:
    ldr r3, [r0], #4
    str r3, [r1], #4
    subs r2, r2, #4
    bne copy
    ldr r0, =0x03000000
    mov lr, pc
    bx r0
    @ waitstate change then same nops
    ldr r0, =0x04000204
    ldr r1, =0x4317
    strh r1, [r0]
    nop
    nop
    nop
    nop
    ldr r6, [r4]
    nop
    @ vblank dma0 (start timing = vblank)
    mov r0, #0x04000000
    add r3, r0, #0xB0
    ldr r1, =0x02000000
    str r1, [r3]
    ldr r1, =0x02000040
    str r1, [r3, #4]
    ldr r1, =0x94000002
    str r1, [r3, #8]
    add r3, r0, #0x100
    ldr r1, =0x00C0FF00
    str r1, [r3]
idle:
    b idle
irq:
    mov r0, #0x04000000
    add r0, r0, #0x200
    ldrh r1, [r0, #2]
    strh r1, [r0, #2]
    tst r1, #8
    movne r2, #0
    strhne r2, [r0, #-0xFE]
    bx lr
iw:
    nop
    nop
    ldr r6, [r5]
    nop
    ldr r6, [r4]
    nop
    bx lr
iw_end:
    .ltorg
table:
    .word 0x11111111, 0x22222222, 0x33333333, 0x44444444
```

</details>
