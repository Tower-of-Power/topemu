# MCP server (`topemu --mcp`)

`topemu --mcp` lets an agent run and debug a game over the
[Model Context Protocol](https://modelcontextprotocol.io/). It opens no window
and plays no sound. It speaks JSON-RPC 2.0 on the standard streams, one message
per line. Only protocol messages go to standard output.

The server drives the same session and debugger as the desktop app. Emulated
time passes only inside `run.*`, `input.tap`, `input.console`, and
`compare.step` / `compare.filmstrip` / `compare.find_frame` calls, so every
other tool sees a stopped machine.

The [agent skills](../../skills/README.md) teach a coding agent to use this
server. They link to [Support by system](#support-by-system), so keep that
heading and its table current.

## Running

```sh
topemu --mcp [--config PATH] [--bios-dir DIR]
topemu --mcp-script FILE [--config PATH] [--bios-dir DIR]
```

- `--config` reads a desktop settings file. Without it, built-in systems use their defaults. Hosted core discovery reads the desktop’s `[libretro]` settings.
- `--bios-dir` is the firmware folder. Without it, the server uses the folder
  the desktop app uses. The `bios` argument of `session.load_rom` wins over both.

A client that takes a command, for example:

```json
{
  "mcpServers": {
    "topemu": {
      "command": "topemu",
      "args": ["--mcp", "--bios-dir", "/path/to/firmware"]
    }
  }
}
```

Only connect trusted clients and run trusted scripts. The server opens and
writes local files with the permissions of the user who starts it. A native
session can also launch a local executable with those permissions.

## A first session

1. `session.load_rom` with `path`. The game rests before its first frame.
   Add `system` when the file does not say what it is.
2. `breakpoint.create` or `watchpoint.create`.
3. `run.step_frames`. If a point fires, the run ends early and the result has
   `breakpoint_hit`.
4. `cpu.registers`, `memory.read`, `cpu.disassemble`, `video.screenshot`.

By default `session.load_rom` replaces the active session. Pass `name` (or
`keep_open: true`) to keep multiple games open side by side in the same server
for cross-port comparisons, and address any session by handle or alias via the
`session` argument (or switch the default with `session.select`). Saves are
discarded unless `base_dir` is given.

## Hosted libretro cores

Run only trusted libraries. They execute inside the server with its permissions.
`libretro.cores` lists IDs, paths, names and advertised extensions without
executing code. It scans the [desktop core folders](../specs/libretro-host.md#desktop-and-headless-launch)
on each call. Use `TOP_DATA_DIR` to select an isolated data root for automation.

For a comparison, send these tools and arguments to the same server.

```text
libretro.cores   {}
session.open     {"name":"ours","system":"md","path":"/games/demo.md"}
session.open     {"name":"ref","system":"libretro","core":"genesis_plus_gx","rom":"/games/demo.md"}
compare.step     {"a":"ours","b":"ref","frames":60,"input_a":{"buttons":["start"]},"input_b":{"buttons":["start"]}}
compare.frames   {"a":"ours","b":"ref","diff_path":"diff.png"}
compare.audio    {"a":"ours","b":"ref"}
video.screenshot {"session":"ref","path":"reference.png"}
mem.spaces       {"session":"ref"}
mem.read         {"session":"ref","region":"system_ram","offset":0,"len":16}
session.close    {"session":"ref"}
```

`core` accepts a file path or a library stem with or without `_libretro`.
`rom` is an alias for `path`. Use `options` for launch overrides and
`base_dir` for persistent saves. Each library image can host one session
at a time. Closing it releases the image and leaves other sessions running.

Hosted cores step by frame. Use RetroPad names with `input.set` or
`compare.step`. The screenshot and comparison hashes cover native RGB pixels.
`mem.spaces` lists read-only `system_ram`, `save_ram` and `map_0`, `map_1`, …
for the buffers and descriptors the core exposes. Offsets count from the
start of each readable slice. CPU debugging requires a processor probe.

## Native PC ports

Use `session.open` with `{"system":"native","path":"/ports/demo","name":"pc"}`
to start a trusted [Native Port Bridge v1](native-port-bridge.md) executable.
The default argument is `--topemu-bridge`. Optional `args` replaces that
argument list, `cwd` sets the working directory, `env` supplies string
overrides and `timeout_ms` sets the per-request deadline (default 30000).
The same tool can open emulated games. It keeps existing sessions by
default. `session.close` is an alias for `session.shutdown`.

Read `session.info` for the port's buttons, capabilities, current geometry
and exact frame rate. Step at least once for a picture. Compare with
`compare.step` using `frames` or `duration_ms`, then use `compare.frames` or
`compare.audio`. `compare.pixel` takes `a`, `b`, `x` and `y` in unscaled
picture coordinates and reports RGB and the signed B minus A difference.
`compare.palette` reports dominant colors and counts of shared and exclusive
RGB values, optionally within `crop_a` and `crop_b`.

A port may offer `state` for checkpoints and best-frame restoration,
`inspect` for port-defined data via `native.inspect` with an optional string
or object `query`, and `memory` for named regions. Use `mem.spaces` to list
them and `mem.read` or `mem.write` with `region`, `offset` and `len` or
`bytes`. Without state support set `restore_best: false` when searching a
native session. CPU steps, breakpoints and instruction traces need an
emulated processor.

## Tools

| Group | Tools |
| --- | --- |
| Session | `session.open`, `session.close`, `session.load_rom`, `session.list`, `session.select`, `session.info`, `session.options`, `session.reset`, `session.set_option`, `session.shutdown`, `session.load_module` (does nothing) |
| Time | `run.step_frames`, `run.step_until`, `run.step`, `run.step_device`, `run.status`, `run.stop` (returns the status), `run.start` (refused) |
| Processors | `cpu.list`, `cpu.registers`, `cpu.write_registers`, `cpu.read_memory`, `cpu.write_memory`, `cpu.disassemble` |
| Memory | `mem.spaces`, `mem.read`, `mem.write`, `memory.list`, `memory.read`, `memory.write`, `memory.track_writers`, `memory.last_writer` |
| Hosted libretro | `libretro.cores` |
| Native ports | `native.inspect` |
| Breakpoints | `breakpoint.create`, `breakpoint.list`, `breakpoint.delete` |
| Watchpoints | `watchpoint.create`, `watchpoint.list`, `watchpoint.delete`, and `watch.create`, `watch.list`, `watch.clear`, `watch.delete` |
| Instruction trace | `trace.enable`, `trace.get`, `trace.clear`, `trace.disable` |
| Time window | `trace.start`, `trace.stop`, `trace.list` |
| Code and data log | `cdl.start`, `cdl.stop`, `cdl.clear`, `cdl.status`, `cdl.get`, `cdl.export` |
| Disassembly | `disasm.configure`, `disasm.start`, `disasm.stop`, `disasm.analyze`, `disasm.status`, `disasm.export` |
| Input and media | `input.set`, `input.tap`, `input.key`, `input.console`, `input.get`, `media.tray`, `media.insert` |
| Picture | `video.screenshot` (PNG, with optional `crop`, `scale`, `grid`), `video.analyze`, `video.export_frame` (PPM) |
| Audio | `audio.status`, `audio.capture`, `audio.clear`, `audio.analyze`, `audio.export_wav` |
| Side-by-side compare | `compare.step`, `compare.frames`, `compare.audio`, `compare.filmstrip`, `compare.find_frame`, `compare.pixel`, `compare.palette` |
| States | `state.save`, `state.list`, `state.load` |
| Scripts | `script.run`, `script.record_start`, `script.record_stop` |

`tools/list` gives the arguments of each. An argument a tool does not declare is
an error, never ignored.

### Controllers, keyboards and console switches

`input.set` replaces everything held on a port. Use `{"buttons":[]}` to
release it. `input.tap` uses the same names. `input.key` changes one keypad
or keyboard contact and preserves the rest. Pass `{"key":"1"}` to hold 1
and `{"key":"1","pressed":false}` to release it. Port numbers start at 0.

| System | Controls in addition to up, down, left and right | `input.console` |
| --- | --- | --- |
| `a26` | `b` for fire | `reset`, `select` |
| `a52` | `fire` (lower), `upper-fire`, digits, `*`, `#`, `start`, `pause`, `reset` | `start`, `pause`, `reset` on the first CX52 |
| `a8` | `fire`, `start`, `select`, `option`, `reset` | `start`, `select`, `option`, `reset` |
| `coleco` | `fire` (left), `right-fire`, digits, `*`, `#` | None |
| `intv` | One of the 16 compass points (`n`, `nne`, `ne`, …), `top`, `bottom-left`, `bottom-right`, digits, `clear`, `enter` | None |
| `odyssey2` | `fire` and keyboard digits on port 0. Use `input.key` for letters and other key labels. | None |

Atari console presses last for `step_frames` (1 through 600, default 1).
The release is submitted at the stopping cut, even on a breakpoint.
The 2600 samples queued switch changes on the next tick. To observe
SWCHB during a press, read $0282 in the guest or watch that address.
Unsupported actions return an error. On the Intellivision, holding
`["up","right"]` also presses the disc to the northeast.

For a PAL Videopac G7000, pass `"system":"odyssey2"` and
`"options":{"odyssey2.model":"g7000"}` to `session.load_rom`. The default
model is `odyssey2` (NTSC). `pal` and `ntsc` are aliases for those two
models. `session.options` reports the loaded model. At SELECT GAME,
`input.tap` with `{"buttons":["1"],"hold_frames":4}` chooses game 1.

For `"system":"a8"`, supply a loose cartridge or ZIP in `path`. The archive
reader selects the first cartridge-sized member with a recognized extension,
such as `.car`, `.rom` or `.bin`. Use `a8.cart_type` for ambiguous raw images.
The [XEGS session](../adr/0039-atari-8-bit-family.md) has no SIO disk drive
or ATR mount. Disk images cannot be attached.

For machines sharing the legacy Md time tag, `run.status.clock_domain`
identifies the board clock as `Atari2600`, `Atari5200`, `Atari8Bit`,
`Coleco` or `Intv`. The tick count in `masterClock` uses the board's own grid.

### Addresses and memories

An address is a JSON number, `0x` or `$` hexadecimal text, or a symbol where the
game has them. Decimal digits sent as text are refused as ambiguous.

The read and write tools accept `offset` as an alias for `address`. Reads
also accept `len` for `length`. On emulated systems, without `memory`, an
address is on the processor's bus. With `memory`, it counts
from the start of that memory. `memory.list` gives the names. The Game Boy
Advance list also has `BIOS`, `Palette RAM`, `VRAM`, `OAM`, `Cartridge ROM` and
`Cartridge save`, which are windows onto the ARM7TDMI bus.

### Breakpoints and watchpoints

- `address_end` is inclusive. `length` can replace it.
- `value` limits a watchpoint to one transferred value. `condition` takes a
  debugger expression. Neither works on every system. A point that a system
  cannot install is refused, never armed as something weaker.
- A condition can fail because an operand is not available at that moment. The
  run then ends when that frame is complete. `breakpoint_hit` has
  `"hit": false` and an `error` that names the reason. The three `list` tools
  for points keep that text in `condition_error`, and `armed` is false if the
  debugger switched the point off. A point that stays on ends a run again each
  time its condition fails, so delete it to run on.
- `break_after_hits` passes that many hits before the first stop.
- On Mega Drive, Mega CD, Neo Geo, Neo Geo CD and PC-FX, a breakpoint can
  land just after the instruction starts. A `memory.write` that changes
  its opcode in RAM takes effect on the first continue or fails without
  changing any bytes. If the CPU has already committed part of the
  instruction, stop earlier to patch it.
- `watchpoint.create` stops and logs. `watch.create` only logs. `watch.list`
  returns the newest 2048 logged hits.

### Code and data log

Run `cdl.start`, then `run.step_frames`, then `cdl.stop`. The result stays
available for export after the stop. Only bytes touched while logging ran are
classified: a byte that did not run is unknown, not data.

`disasm.export` has three formats:

- `json`: regions with processor, kind, start and `end` (exclusive), and the
  symbols that start a code region. The schema is `topemu.disassembly/1`.
- `text`: the same regions as a table.
- `asm`: assembler source where the system's debugger can write it
  (`"dialect": "source"`). Elsewhere it is a readable listing that does not
  assemble (`"dialect": "listing"`).

These exports hold bytes and code from the game. Do not commit or publish them.

## Scripts

A script is a JSON file with `steps`. Each step calls a tool:

```json
{
  "steps": [
    {"tool": "session.load_rom", "arguments": {"path": "/path/to/game.gba"}},
    {"tool": "breakpoint.create", "arguments": {"address": "0x080000c0"}},
    {
      "name": "the entry point runs",
      "tool": "run.step_frames",
      "arguments": {"frames": 600},
      "expect": {"breakpoint_hit": {"handle": "${1.handle}"}}
    }
  ]
}
```

- `expect` names only the values to check.
- `expect_error` passes when the call fails with an error that contains the text.
- `"${1.handle}"` is `handle` in the result of step 1. Steps count from 0.

The run ends at the first failed step. `topemu --mcp-script` prints the report
and exits with an error if a step failed. `script.run` does the same for a
connected client. `script.record_start` and `script.record_stop` turn a live
session into a script. They record handles as they were, so replace a handle
that a later step uses with a reference.

## Support by system

Every emulated system loads, runs, takes input, gives pictures and saves states. The
debugger tools depend on the system:

| System | Debugger tools |
| --- | --- |
| Native port | Optional semantic inspection, memory and states as declared in `session.info`. |
| Mega Drive, PC Engine, PC-FX, Game Boy, Game Boy Advance, Neo Geo, Neo Geo CD, Neo Geo Pocket, Atari 2600, Atari 5200, Atari Lynx | Breakpoints, watchpoints, steps, trace, code and data log |
| Atari 7800 | Breakpoints, watchpoints and steps. No generic trace or code and data log. |
| Master System, Game Gear, Jaguar | Breakpoints, watchpoints and steps. No trace or code and data log. |
| Mega CD | Main 68000, Z80 and sub 68000: breakpoints, watchpoints, instruction and field steps, trace and memory writes to RAM. No code and data log. Mega LD has no debugger. |
| 32X cartridge | Both SH-2s support breakpoints, read and write watchpoints, steps and bounded instruction trace. Memory writes to SDRAM and the frame buffer page being drawn. No code and data log. |
| 32X CD | Exact supports breakpoints, read and write watchpoints and steps on the main 68000, Z80, sub 68000 and both SH-2s. Both SH-2s support bounded instruction trace. A cache miss can stop on a neighbouring address as the processor fills a 16-byte line. Legacy Play allows passive inspection only. Integrity mode and CartFX-HUR disable the probe. No code and data log or memory writes. |
| SNES | S-CPU and SPC700: breakpoints, watchpoints, steps, trace, code and data log, except `line`, `beam` and `source` steps. Cartridge processors: execution breakpoints on all but the SGB's, steps on the DSP-n, Cx4 and ST018, `run_to` also on the Super FX, and trace on the SA-1. |
| NES, Famicom Disk System | Breakpoints, watchpoints, steps, trace, code and data log. A memory write needs the processor between instructions, so step one instruction first. |
| 3DO | The ARM60 and the DSPP: breakpoints, watchpoints, steps, disassembly, trace, code and data log, last writer, memory writes, memory search and freezes. No conditions. DSPP breakpoints and watchpoints take word addresses, and its memory views take byte offsets. |

On both 32X systems, an SH-2 cache hit reports the processor's data read
at its original address, with the size and value it read. A watch can match
any byte in the access range. The value filter compares the whole transfer.
DMA does not trigger these watchpoints.

On 32X CD, including cartridge boot with a paired disc (Mode 1), read
`SH-2 SDRAM` and `68000 work RAM` from offset zero. For example,
`memory.read {"memory":"SH-2 SDRAM","address":0,"length":65536}`
returns the first 64 KiB of physical SDRAM, independent of the two caches.
`Sub 68000 PRG RAM`, `Word RAM (physical)`, `32X framebuffer 0`,
`32X framebuffer 1` and `32X palette` also use physical offsets.
`Cartridge ROM` appears when a program is mounted. For a watchpoint,
choose the issuing CPU and its bus address instead.

Within a row, each processor decides which watch shapes, conditions and step
modes it accepts. For example, `line` and `source` steps and `over`, `out` and
`run_to` exist only on some of them. A refusal says so. A watchpoint on a named
memory may be refused where the same range on the processor's bus is accepted.

`cpu.list` and `memory.list` show what an open game offers.

## Use with existing skills

Tool names, common aliases and result fields follow the documentation of the
agent skills for the Exodus, ares and Mesen MCP servers. No code was taken from
those projects. Results come as JSON text in `content[0].text`. A failed call has
`isError` and an `error` text.

Known differences:

- `run.start` is refused, because the server never runs between calls. Use
  `run.step_frames`.
- `trace.stop` returns frames and master clocks. `cycles` is null.
- `jump_tables` is always empty and `predicted_code` always 0. The log records
  what ran and does not infer the rest. `cdl.export` leaves `jumpTarget` and
  `subEntryPoint` null for the same reason.
- `cdl.export` writes one hexadecimal string of flags per block, not one object
  per byte.
- `disasm.configure` takes only `start` and `end`. There is no `idc` format.
- `device.*`, `console.state` and `logpoint.*` do not exist. Use `watch.create`
  for logging without a stop.
- There is no `address_mask` or `negate` on a breakpoint.
- [Controller and keyboard input](#controllers-keyboards-and-console-switches) includes cabinet switches such as `coin1`–`coin4`, `service` and `test` on supported boards. There is no light gun or mouse input.
- A screenshot is the native picture, without the aspect correction and shaders
  of the desktop app. Optional `crop`, `scale` and `grid` transforms are
  applied on the native picture.
- Captured audio is resampled deterministically to 48 kHz stereo for `audio.*`
  and `compare.audio` while reporting each system's native sample rate.
  `audio.analyze` and `compare.audio` report both raw PCM metrics and
  DC-blocked (`ac_*`) loudness, silence, channel-mode and envelope metrics
  computed by subtracting each channel's mean over the selected capture window,
  so consoles with non-zero DAC DC bias can be compared cleanly against
  centered PCM. Centering asymmetric waveforms can yield `ac_peak_l`/`ac_peak_r`
  above `32768` and `ac_peak_db` above `0.0`, while `clipping_samples` and
  `bands_db` remain raw.
