<!-- SPDX-License-Identifier: MPL-2.0 -->
# Importing v2 evidence into Ghidra and IDA

`tools/re/ghidra_import.py` and `tools/re/ida_import.py` read
[topemu.cdl/2](cdl-v2.schema.json) and
[topemu.disassembly/2](disassembly-v2.schema.json) files.
[ADR-0085](../adr/0085-disassembly-interchange.md) defines both formats, and
[the MCP tools](mcp.md#physical-evidence-version-2) write them with
`cdl.export` or `disasm.export`, `version` set to `2` and a `path`.

Run the scripts from a checkout of this repository. They share
`tools/re/topemu_interchange.py` and read the schemas in `docs/tools`.

To create the memory blocks first, use the segment maps of the
[Mega Drive family](mcp.md#mega-drive-family-segment-maps) or
[Neo Geo](mcp.md#neo-geo-ghidra-recipes).

**UNVERIFIED**: the tests use fake hosts. Neither script has been run in a real
Ghidra or IDA yet. Work on a copy of your project or database.

## Arguments

```text
FILE... --map STORE[@GENERATION]=[SPACE:]BASE [--map ...] [--disassemble]
```

- `FILE`: one full export, or every inline page of one selection in order.
- `--map`: where byte 0 of a selected storage image sits in the program.
  `STORE` and `GENERATION` are the IDs in `snapshot.stores` and
  `snapshot.selected`. Omit the generation only when the store has a single
  selected image. `BASE` is decimal, or hexadecimal with `0x`. `SPACE` is a
  Ghidra address space, for example an overlay. IDA takes no space.
- `--disassemble`: create instructions at proven instruction starts. Off by
  default.

Addresses come from the physical byte offsets and your maps, never from the
`logical` alias. One image can appear at several logical addresses, and only you
know which one the program uses. Two generations of the same RAM need two
separate places, such as two overlays or two segments. Overlapping maps are
refused.

## Ghidra

Needs PyGhidra, because the scripts use Python 3. Add `tools/re` to the script
directories, open the program and run `ghidra_import.py`. It asks for one file
and the maps separated by spaces. A headless run takes the arguments directly:

```text
-postScript ghidra_import.py export.json --map 2@8=0x8000 --map 2@9=bank1:0x8000
```

One transaction holds the import. An error rolls all of it back.

## IDA

Needs Python 3. Run `ida_import.py` with **File > Script file**, which asks for
one file and the maps, or pass the arguments on the command line:

```text
ida -S"/path/to/tools/re/ida_import.py export.json --map 2@8=0x8000" game.i64
```

IDA offers scripts no rollback, so save the database first. Segments must use
8-bit bytes. The importer refuses others because file offsets count bytes.

## What is written

Every claim on a mapped image becomes a note at its first byte, with its exact
offsets, counters, producer, store, generation, logical alias, label and text.
Ghidra keeps notes in `Analysis` bookmarks, one category per format and tag. IDA
keeps them in the regular comment, one line per claim, starting with the format
and tag.

| Evidence | Tag | Native reference from an xref | Instruction with `--disassemble` |
| --- | --- | --- | --- |
| `observed` | `observed` | Yes | `opcode` ranges, and targets of `branch`, `call`, `return` and `fallthrough` |
| `static_reachable` | `inferred/static_reachable` | No | No |
| `table_candidate` | `inferred/table_candidate` | No | No |
| `callback_candidate` | `inferred/callback_candidate` | No | No |
| `user` | `user` | Yes | No |
| `unknown` | `unknown` | No | No |

- Only graph xrefs become native references. CDL ranges, including `read` and
  `write`, name no source instruction and stay in notes.
- A native reference cannot say that it is a guess, so inferred and unknown
  ones stay in notes. `return` and `fallthrough` always stay in notes: the host
  derives them from the instruction.
- A `code` region alone never starts an instruction. It can begin at an operand
  byte.
- An opcode range gives one instruction start, its first byte.
- `--disassemble` refuses a file whose starts belong to more than one ISA.
  Export with `filter.producer` instead. A CPU mode that the ISA name does not
  settle must be set in the host first.
- Labels become symbols and claim nothing about execution. IDA has one name per
  address, so further labels stay in the note.
- Existing names, references, data and comments are kept. Importing the same
  file again changes nothing. A new file replaces the notes of its own format
  at the addresses it mentions. Older notes elsewhere remain.

## What is refused and reported

Before the first write, the scripts refuse malformed JSON, unknown members or
versions, noncanonical or oversized decimals, rows out of order, bad intervals,
missing endpoints, incomplete or mixed pages, and maps that lead outside the
program. If a program holds only part of a store, export that part with
`filter.start` and `filter.end`.

The scripts cannot tell whether the program holds the same bytes as the
capture. Check that yourself before you map an image.

The final report lists the snapshot, the filter, every capture and projection
loss, rows on images without a map, and everything the host refused. An import
without losses still says nothing about code that did not run in the capture.

## Tests

```sh
python3 -B -m unittest discover -s tools/tests -p 'test_re_importers.py'
```
