---
name: topemu-disassembly
description: Map a console ROM or homebrew binary with TopEmu over MCP by running it. The code and data log records which bytes executed and which were read or written, and exports regions, a table or an assembler listing. Use to separate code from data, find the routines a feature uses, measure how much of a ROM a run covered, or prepare a disassembly for a ROM hack. Only for systems whose row in the TopEmu support table has the code and data log. Needs a session from topemu-run. To read a few instructions at a known address, or to find what wrote an address, use topemu-debug instead.
---

# Map code and data with TopEmu

Load `topemu-run` first. It covers sessions, addresses, input and states.

## Check support first

Not every system has the code and data log. Read the row for your system:

- in a TopEmu checkout: `docs/tools/mcp.md`, section "Support by system"
- otherwise: <https://github.com/Tower-of-Power/topemu/blob/main/docs/tools/mcp.md#support-by-system>

`cdl.start` fails with a message where there is no log. Without it,
`cpu.disassemble` can still decode a range you already know to be code, on
systems whose debugger disassembles. It decodes data as if it were code, so its
output alone does not prove that a range runs.

## Log a run

```text
session.load_rom {"path": "/path/to/homebrew.md"}
cdl.start        {}
run.step_frames  {"frames": 600}
cdl.stop         {}
disasm.export    {"format": "json", "path": "/path/to/output/regions.json"}
```

- Start the log before the first frame to include the boot code.
- While it runs, drive the game with `input.set` through the parts you want to
  map. What the game does not do is not logged.
- `cdl.status` gives the code and data bytes of each memory so far.
- `cdl.stop` keeps the result for export. A later `cdl.start` begins a new,
  empty log, so export first.
- Add `cpu` to `cdl.start` to log one processor.

## Read the result

A byte that did not run and was not read is **unknown**, not data. Never report
it as data or as unused. A byte that both ran and was read counts as code.

`disasm.export` formats:

| `format` | Gives |
| --- | --- |
| `json` | Regions with processor, kind, memory, `start` and `end` (exclusive), and labels from loaded symbols |
| `text` | The same regions as a table |
| `asm` | Assembler source or a readable listing |

- For `asm`, read `dialect` in the result. `source` is meant for an assembler.
  `listing` does not assemble. Which one you get depends on the system. Before
  you rely on a `source` export, assemble it and compare it with the original
  bytes.
- `include_unknown` adds the gaps between logged regions.
- `disasm.configure` with `start` and `end` limits the `json` and `text`
  exports to a range. `end` is exclusive. It does not limit `asm`.
- Inline results stop at `max_regions` and set `truncated`. Use `path` to get
  everything.
- `incomplete_memories` names memories whose export misses some logged bytes.
- Addresses count from the start of the named `memory`. On a system with bank
  switching, they are not the addresses the processor used.
- `jump_tables` is always empty, `predicted_code` is always 0, and
  `cdl.export` leaves `jumpTarget` and `subEntryPoint` null. The log records
  what ran and infers nothing. Find entry points from calls in the trace or in
  the listing, and say that you inferred them.

For single bytes, `cdl.get` returns the flags of a range in one memory.
`cdl.export` summarizes one memory, and writes every flag to `path`.

## Find the code behind one feature

Compare two logs that differ only in the feature:

1. Run to just before the feature. End on a completed frame and `state.save`.
2. `cdl.start`, run 120 frames without the feature, `cdl.stop`, then
   `disasm.export` to one file.
3. `state.load`, `cdl.start`, trigger the feature with `input.set`, run 120
   frames, `cdl.stop`, then export to a second file.
4. Code regions that are only in the second file are the candidates.
5. Confirm one with `breakpoint.create`: it must stop when the feature runs,
   and not without it. The topemu-debug skill covers that.

## Cover more of a ROM

Run separate sessions for separate parts of the game, such as the title, each
level type, menus, pause and game over. Export each one to its own file and
join the regions yourself. Record the input of each run, or save it as a script
with `script.record_start`, so the map can be made again.

Report coverage as observed bytes out of the memory size, with the runs that
produced it. Low coverage is normal for a short run.

## Rules

- Exports hold code and data from the game. Do not commit or publish them
  unless the user owns the program.
- Label names come from symbol files or from you. Mark the ones you invented.
