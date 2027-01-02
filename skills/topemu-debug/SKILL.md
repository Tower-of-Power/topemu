---
name: topemu-debug
description: Debug a running console game, homebrew program or ROM hack in TopEmu over MCP. Use to answer "what wrote to this address", "why does it crash or hang", "which code runs when X happens" or "where does this value come from", with breakpoints, watchpoints, stepping, instruction traces and last-writer tracking. Needs a session from topemu-run, which covers loading, input, memory addresses and pictures; use that skill alone when no stop or trace is needed. Use topemu-disassembly to map which bytes of a ROM are code or data.
---

# Debug a game in TopEmu

Load `topemu-run` first. It covers sessions, addresses, input and states.

## Check support first

Debugger support differs by system, and by processor within a system. Read the
row for your system in the support table before you choose a method:

- in a TopEmu checkout: `docs/tools/mcp.md`, section "Support by system"
- otherwise: <https://github.com/Tower-of-Power/topemu/blob/main/docs/tools/mcp.md#support-by-system>

Then call `cpu.list`. The server refuses a breakpoint or watchpoint it cannot
install, with a message, and never installs a weaker one in its place. If the
system lacks what you need, use the fallbacks at the end of this page and say
so in your answer.

## The basic loop

1. Load the game and run to just before the problem. Save a state there.
2. Create a breakpoint or a watchpoint. Keep the `handle` it returns.
3. `run.step_frames` with a limit you accept, such as 600.
4. If `breakpoint_hit` is null, nothing fired in those frames. If it is set,
   read `pc_hex`, `address_hex`, `access` and `value` from it.
5. `cpu.registers`, `cpu.disassemble` and `memory.read` at the stop.
6. Delete the point, load the state and test the next idea.

A stop can be in the middle of a frame. `state.save` is refused there.

## A bug in a recorded session

With a `.topmovie` file, the recording plays up to the bug:

```text
movie.inspect   {"path": "bug.topmovie"}
movie.open      {"path": "bug.topmovie", "media": ["game.md"]}
movie.play      {"to": 1830}
```

`movie.inspect` lists the files that `media` needs, with their digests. Set
points at any stop and call `movie.play` again. Writes, input, resets and option
changes are refused until `movie.stop`. If `divergence` in `movie.status` is not
null, the machine left the recording after `lastMatch`, so what you see may not
be the bug. To make such a file, call `movie.record` in an open session, play,
and call `movie.stop` with `path`. See
<https://github.com/Tower-of-Power/topemu/blob/main/docs/tools/mcp.md#movies>.

## What wrote to this address?

**Every write, in order.** `watch.create` logs without stopping:

```text
watch.create    {"address": "0xff0010", "length": 2, "name": "score"}
run.step_frames {"frames": 120}
watch.list      {}
```

Each entry in `events` has the program counter, the value and the clock. The
log keeps the newest 2048 hits and counts the rest in `events_lost`. Clear it
with `watch.clear`.

**Stop at the write.** `watchpoint.create` stops the run:

```text
watchpoint.create {"address": "0xff0010", "length": 2, "value": 100}
run.step_frames   {"frames": 600}
cpu.disassemble   {"count": 8}
```

- Both watch writes unless you give `access` (`read`, `write` or `access` for
  both) or `on_read`.
- `value` limits hits to one transferred value. `break_after_hits` passes that
  many hits first. Some systems refuse `value`.
- The stop comes after the access. `pc_hex` in the hit names the instruction
  that made it. The processor may already be at the next one.
- `address_end` is inclusive. `length` can replace it.
- If a watch on a named memory is refused, use the same range on the
  processor's bus, without `memory`.
- The bus can show one memory at several addresses. A watch on one of them may
  miss a write through another. DMA and other chips may also write without
  passing through the processor you watch.

**Only the last writer.** Where the system supports it:

```text
memory.track_writers {}
run.step_frames      {"frames": 120}
memory.last_writer   {"address": "0xff0010"}
```

Tracking must be on before the write happens. `origin` says whether an
instruction, DMA, an unknown source or your own debugger write was last. This
finds writes that a processor watchpoint misses. `"known": false` means nothing
wrote the byte while tracking was on.

## Stop on code

```text
breakpoint.create {"address": "0x000220", "name": "update score"}
breakpoint.create {"cpu": "z80", "address": "0x0038"}
breakpoint.create {"address": "0x000204", "condition": "m68k.D0 == $1234"}
```

A `condition` is a debugger expression. Names differ by system. See
<https://github.com/Tower-of-Power/topemu/blob/main/docs/debug-expressions.md>.

**A condition can fail instead of being false.** When an operand is not
available at that moment, the run ends when that frame is complete, with
`"hit": false` and an `error` in `breakpoint_hit`. If another point stops the
run first, the error comes with the next complete frame. `breakpoint.list`
keeps the text in `condition_error`, and `armed` is false if the debugger
switched the point off. On the Mega Drive a condition that peeks at memory
fails this way. Delete the point, then create it with another condition. To
test memory, use a watchpoint with `value`, or stop without a condition and
read the memory yourself.

On systems with bank switching, one processor address can be different code at
different times. Compare the bytes from `cpu.disassemble` with the ROM before
you name the routine.

## Step

`run.step` takes `cpu`, `mode` and `count`:

| Mode | Runs to |
| --- | --- |
| `instruction` | the next instruction (the default) |
| `over` | the instruction after a call |
| `out` | the caller |
| `run_to` | `address` |
| `line`, `source` | the next raster line, or the next source line |

Not every processor has every mode. Check `completed` in the result: a step
gives up after `max_frames`, which defaults to 60, and `note` says why. A
breakpoint can end a step early.

## Read what ran before a failure

```text
trace.enable      {"length": 4096, "registers": true}
breakpoint.create {"address": "0x000400", "name": "error handler"}
run.step_frames   {"frames": 600}
trace.get         {"limit": 100}
trace.disable     {}
```

The trace keeps the newest `length` instructions, up to 65536. Enable it before
the run. `trace.get` returns the newest `limit` entries, oldest first. Use
`from` to page further back. Add `cpu` to record one processor. `trace.disable`
drops the trace, so read it first.

`trace.start` and `trace.stop` are something else. They measure the frames and
master clocks between two stops. `cycles` is always null.

## Common symptoms

**Hang.** Run some frames, then `run.step` with `"count": 50` a few times and
compare the program counters. In the loop, find the address it reads, and
watch that address to find who should have written it.

**Crash or reset.** Break on the handlers in the processor's exception or
interrupt vectors, with the trace on. The last entries before the handler show
the fault. If the program counter is in data, look for the last jump or return.

**Wrong value.** Watch the address, stop on the bad `value`, then follow the
source register back through the trace.

**Wrong picture.** Compare video memory, palette and sprite table in
`memory.list` with what the game meant to upload. If the data is wrong, find
who wrote its source buffer. If it is right, look at the code that sets the
video registers.

**It broke after a change.** Run the old and the new build with the same input.
Compare `video.screenshot` hashes to find the first frame that differs, then
save a state just before it in each build.

## Views for one system

The server has no `device.*` or `console.state` tools. Sound chip, video
register and timing panels exist in the desktop app's debugger, which opens a
window and belongs to the user. The guides are the `debug-*.md` files in
<https://github.com/Tower-of-Power/topemu/tree/main/docs>. A panel described
there is not proof that an MCP tool exists. Check `tools/list`. If the answer
needs a panel, tell the user which one to open and what to read.

## When the system lacks a tool

- **No watchpoints.** Bisect with states: save one, run half the frames, read
  the memory, and repeat until one frame holds the change.
- **No breakpoints.** Read `cpu.registers` after each frame.
- **No trace.** Use `run.step` and record the program counter yourself.
- **No debugger at all.** Work from pictures, input and states. In your own
  homebrew, show values on the screen.

These methods give a frame or a range, not the exact instruction. State that
limit in your answer.

## Report

Give the program counter, address, value and frame that prove the finding, and
the input that reproduces it. Say what you inspected if you found nothing.
