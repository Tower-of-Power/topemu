---
name: topemu-run
description: Run and inspect a console game, homebrew program or ROM hack in the TopEmu emulator without a window, over MCP or from a script file. Use to check that a build boots, step frames, press buttons, read registers and memory, edit RAM, take a screenshot or a picture hash, save and load states, or write a repeatable regression test. Load it before the other TopEmu skills, because it explains sessions, addresses and which system supports what. For breakpoints, watchpoints, traces and "what wrote this address", continue with topemu-debug. To separate code from data or export a disassembly, continue with topemu-disassembly.
---

# Run and inspect a game in TopEmu

`topemu --mcp` is an MCP server that opens one game at a time, with no window
and no sound. Emulated time passes only inside `run.*` calls. Between calls the
machine is stopped, so reads are consistent and nothing needs to be paused.

## Check support first

Every system loads, runs, takes input, gives pictures and saves states.
Registers, memory and debugger tools depend on the system. Before you plan
around one, read the row for your system in the support table:

- in a TopEmu checkout: `docs/tools/mcp.md`, section "Support by system"
- otherwise: <https://github.com/Tower-of-Power/topemu/blob/main/docs/tools/mcp.md#support-by-system>

The table on `main` can be newer than the installed build. The running server
has the last word: `session.load_rom` returns `debugger`, `cpu.list` and
`memory.list` show what the open game offers, and a tool the system lacks fails
with a message. Report that refusal. Do not present a guess as a reading.

## Start a session

```text
session.load_rom {"path": "/path/to/homebrew.md"}
run.step_frames  {"frames": 60}
video.screenshot {"path": "/path/to/output/frame-60.png"}
```

- `system` says which console to use when the file does not. The error for an
  unknown name lists the accepted ones. Discs name their own system.
- `bios` is a firmware file or folder supplied by the user. If a game refuses
  to start for lack of firmware, ask the user for it. Do not search for or
  download firmware.
- `base_dir` is a folder that keeps saves. Without it they are discarded, which
  is what a test wants.
- The game rests before its first frame. There is no picture until one frame
  has run.
- Loading another game replaces the open one, with its breakpoints and states,
  unless you pass a `name` (or `keep_open: true`) to keep multiple sessions open
  side by side (see `topemu-compare`).
- An Atari XEGS starts with `"system": "a8"`, and `"path": "-"` starts it
  without a cartridge. Its launch options go in the `a8` argument.

After each rebuild, call `session.load_rom` again. The server does not notice
that the file changed.

## Run

- `run.step_frames` with `frames` runs that many frames. `"reset": true` power
  cycles first.
- Read `breakpoint_hit` in every result. When it is not null, the run ended
  early and `frames` is less than `requested`.
- `session.reset` takes `kind`: `power` or `soft`.
- `run.start` is refused by design. Use `run.step_frames`.

Boot screens take time. If a picture is blank, run more frames before you
conclude that the game failed. Then read the registers twice, some frames
apart: a program counter that stays inside a small loop shows where it waits.

## Press buttons

`input.set` holds the buttons you name and releases the others on that port,
until the next `input.set`. To tap a button, hold it for a few frames and then
release it:

```text
input.set       {"port": 0, "buttons": ["start"]}
run.step_frames {"frames": 4}
input.set       {"port": 0, "buttons": []}
run.step_frames {"frames": 30}
```

`buttons` takes RetroPad names, which go by position on the pad and can differ
from the letters printed on the console's pad. For a Mega Drive pad, use
`md_buttons` with `a`, `b`, `c`, `x`, `y`, `z`, `start`, `mode` and the
directions. Give one of the two, not both. Confirm the effect in memory or in a
picture: a button the console lacks may do nothing.

`media.tray` and `media.insert` change discs.

An Atari 2600 Supercharger tape starts stopped, as on the console, and the BIOS
waits for it. Press Play, then run through the load:

```text
media.tape      {"action": "play"}
run.step_frames {"frames": 1200}
```

`run.status` shows the deck under `tape`. When `loader_entries` goes up during
play, the game wants the load whose ID is `requested_id`: if the deck is
stopped or past that load, `cue` it by its position on the tape and press
`play` again.

## Read and write

```text
cpu.list         {}
cpu.registers    {"cpu": "m68k"}
memory.list      {}
memory.read      {"memory": "68000 work RAM", "address": "0x0010", "length": 32}
cpu.read_memory  {"cpu": "m68k", "address": "0xff0010", "length": 32}
```

These names are from a Mega Drive game. Take the ones for your system from
`cpu.list` and `memory.list`.

- **Two kinds of address.** With `memory`, an address counts from the start of
  that memory. Without it, the address is on the processor's bus. The two reads
  above return the same bytes.
- **Number format.** Send a JSON number, or text with `0x` or `$`. Decimal
  digits as text are refused. A symbol works where the game has symbols loaded.
- Symbols come from map, symbol or debug files with the game's base name in the
  same folder. The formats are in
  <https://github.com/Tower-of-Power/topemu/blob/main/docs/debug-symbols.md>.
- Reads have no side effects, so some device registers cannot be read. The
  error gives the first address that failed.
- `length` defaults to 16 and goes up to 65536. Use `path` to write a larger
  range to a file.
- `memory.write` takes `bytes` as an array or hexadecimal text. Check
  `verified` in the result. `memory.list` marks the `writable` memories.
- `cpu.registers` marks each register that `changed` since your previous call.
- `cpu.write_registers` sets several registers, all or none.

Video memory, palettes and sprite tables are memories in `memory.list` where
the system exposes them. Read them there: the server has no `device.*` tools.

## Pictures

- `video.screenshot` with `path` writes a PNG. Without `path` it returns the
  image. Every result has `width`, `height`, `frame` and `sha256`.
- `sha256` is a hash of the RGB pixels, not of the file. Compare it to detect a
  changed picture without looking at the image.
- `video.export_frame` gives the same picture as PPM.

The picture is the last completed frame, at native size, without aspect
correction or shaders. In the middle of a frame, for example at a breakpoint,
it still shows the frame before.

## States

`state.save` keeps a state in a named `slot`, and also in a file with `path`.
`state.load` brings it back. Use a state to return to a point just before a bug
instead of replaying the whole run.

Save only after a `run.step_frames` that finished its last frame. A save before
the first frame, or at a breakpoint in the middle of a frame, is refused.

## Repeatable tests

A script runs the same tools without an MCP client:

```json
{
  "steps": [
    {"tool": "session.load_rom", "arguments": {"path": "/path/to/homebrew.md"}},
    {"tool": "run.step_frames", "arguments": {"frames": 120}},
    {
      "name": "the title picture did not change",
      "tool": "video.screenshot",
      "arguments": {"path": "/path/to/output/title.png"},
      "expect": {"sha256": "HASH_FROM_A_GOOD_RUN"}
    }
  ]
}
```

```sh
topemu --mcp-script test.json --bios-dir /path/to/firmware
```

It prints a JSON report, stops at the first failed step and exits with an error
if one failed. `expect` lists only the values to check. `"${1.handle}"` is
`handle` in the result of step 1, counting from 0. `script.record_start` and
`script.record_stop` turn a live session into a script.

Take `sha256` from a run you checked by eye. A new TopEmu version can change a
picture, so look at the picture before you blame the game.

## Other command-line tools

- `top-run` is a developer tool in the TopEmu source tree. It runs a game for a
  number of frames and prints hashes of the machine state. Build it with
  `cargo build --locked --release -p top-run`. `top-run --help` lists the
  systems and their options, which differ. Prefer the MCP server unless you
  need one of those options.
- `top-run --gdb` serves a GDB client without a window, for a Mega Drive
  cartridge. The desktop app has a listener for more systems, but it opens a
  window, so ask the user first. See
  <https://github.com/Tower-of-Power/topemu/blob/main/docs/tools/gdb-stub.md>.

## Rules

- Use only game and firmware files that the user supplied.
- Do not commit or publish games, firmware, states, memory dumps or exported
  game code.
- Write screenshots, states and dumps to a scratch folder, not to the project.
