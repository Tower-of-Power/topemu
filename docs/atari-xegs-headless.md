# Atari XEGS headless tools

The `a8` selector starts the Atari XEGS console with 64 KiB of RAM. Its only
external medium is a cartridge. Disk, tape and XEX files cannot start it.
The desktop also lists the built-in game and BASIC. Its automatic keyboard
setting attaches the detachable keyboard for BASIC and leaves it detached
for other starts. The on-screen keyboard uses the shared input panel.

Run a raw or CART cartridge file with `top-run --a8 cartridge.car 120`.
Use `-` in place of the cartridge to leave the slot empty. When the resolver
reports ambiguity, supply `--cart-type ID` using one of its listed CART type IDs.

The desktop and headless tools use the bundled
[TopEmu cartridge OS](../crates/top-a8/src/open_os.rs) when a normal cartridge
start has no stock OS. It runs autostart cartridges with their own graphics
and provides vertical blank, display and joystick services. Use a stock OS for
software that needs the system font, editor, device handlers or math routines.
Hardcore, Ranked and Verify refuse the bundled OS. States require the same
firmware that recorded them.

Use `--bios firmware.bin` to select a stock ROM or `--bios-dir DIR` to find
one by hash. A bad explicit selection fails the launch. The
combined XEGS image supplies OS, BASIC and built-in game. With a standalone OS,
`--basic FILE` and `--game FILE` supply the other sockets. `--testboot FILE`
accepts a project-authored 16 KiB test OS for local execution.

With the slot empty, use `top-run --a8 - 120 --bios-dir DIR --boot game`
or `--boot basic`. Each needs the OS and the selected built-in ROM.
A cartridge can start with the OS alone.

`--video ntsc|pal` selects the television standard. `--port1` and `--port2`
accept `empty`, `joystick`, `paddles` and `lightgun`. The defaults are NTSC, joystick in
port 1 and port 2 disconnected. `--boot normal|basic|game` selects the
firmware boot path. Repeat `--boot-key start|select|option` for keys held at
power-on, and release them through the input script. The default power-on seed
is fixed. Use `--seed host` to draw one or `--seed DECIMAL` to set its value.

Use `--input-script FILE` with a JSON array of input reports. `frame` is
zero-based within this run. Optional `tick` is an offset from that frame's
starting cut. Report ports are zero-based. Joystick booleans omitted from a
report are released. A `lightgun` report takes an optional `trigger` and an
optional `aim`, a color clock from 34 to 222 and a scanline from 8 to 248.
Without `aim` the gun points away from the screen.

```json
[
  {"frame": 0, "op": "attach", "port": 1, "device": "paddles"},
  {"frame": 0, "op": "paddles", "port": 1, "positions": [30, 200], "buttons": [false, true]},
  {"frame": 1, "tick": 100, "op": "joystick", "port": 0, "left": true},
  {"frame": 2, "op": "attach", "port": 0, "device": "lightgun"},
  {"frame": 2, "op": "lightgun", "port": 0, "aim": [128, 128], "trigger": true},
  {"frame": 2, "op": "console", "key": "start", "pressed": false},
  {"frame": 3, "op": "reset"},
  {"frame": 4, "op": "power"}
]
```

Power is a standalone report at the start of its frame. Attachment reports
take effect before control levels at the same tick.

Each line of run output includes the cut, the state hash, and the canonical
video and audio digests. Use `--state-out FILE` and `--state-in FILE` to split
a run. Keep the same firmware, cartridge, video, boot profile, boot ports,
seed value and cheats when restoring. Use the printed numeric seed if the
first run drew a host seed. Offset frame numbers in the input script for the
second run by the number of frames already completed.
Boot keys apply to a cold boot only and are refused with a state.

Repeat `--ram-cheat ADDRESS:BYTE` to freeze physical RAM bytes at each field.
Repeat `--rom-cheat OFFSET:BYTE` to patch physical cartridge bytes. Values
are hexadecimal. Cartridge offsets are zero-based within the mounted,
CPU-order image. The CART header is outside that address space.

## Application and MCP

See the [Atari XEGS debugger guide](debug-atari-xegs.md#mcp) for instruction tracing, coverage and assembler export.

`topemu --headless --a8` accepts the same arguments as `top-run --a8`.
In a JSON headless script, `open_a8` takes an `options` object. Use
`cartridge`, `frames` and the snake-case forms of the command-line options.
`boot_keys`, `ram_cheats` and `rom_cheats` take arrays. Initial scripted field
digests appear in `a8_frames` in the transcript. Other headless commands can
then step, save, load or capture the open session.

For MCP, call `session.load_rom` with `system: "a8"`, `path` set to the
cartridge file or `"-"`, and an optional `a8` object with the same options.
Omit `frames` to open at the boot cut and advance with `run.step_frames`, which
reports the last retained field’s video and audio digests.

The MCP breakpoint, step, register and disassembly tools work on an open
session. To stop in one bank only, pass `breakpoint.create` a `condition`: the
address `0xA000` with `bank == 3`, or `0xC000` with `in_os`. See
[Atari XEGS expressions](debug-expressions.md#atari-xegs).

Last-writer tracking covers DRAM and the four PIA registers. The debugger's
map view lists what each address range reaches. SALLY and ANTIC share it. On the
desktop it is the **PIA and map** tab.

Edits, freezes and the memory search work on DRAM, including the part a ROM
covers. An edit through the CPU bus is refused where a ROM or a chip answers.
The ROM views are read-only and show each fitted ROM whole, mapped or not.

The display list, DMA, GTIA and POKEY views are the Atari 5200's. A PAL field
has 312 lines in them. Muting a POKEY channel changes host playback only.
