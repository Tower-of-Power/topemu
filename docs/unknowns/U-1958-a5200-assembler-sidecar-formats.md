---
system: a5200
component: "Assembler sidecar details"
question: "What exactly do MADS 2.x, xasm and ATasm write in their label, listing and symbol files?"
impact: low
impact_note: debugger names and lines only
filed_from: "[5200 symbol importers](../../crates/top-probe/src/a5200/mod.rs) (#556)"
---
# U-1958 — assembler sidecar details the documentation leaves open

## Question

What exactly do MADS 2.x, xasm and ATasm write in their label, listing and symbol
files?

## Why it matters

The 5200 debugger imports these files. A wrong assumption loses names or source lines,
or refuses a file the assembler wrote.

## What the references say

The MADS English manual (1.9.5) shows the label table with a banner, `Label table:` and
three columns, and a few listing lines; it says the listing is the XASM format plus the
bank. It does not give the column separator, the spelling of a nonzero bank in the label
table, the marker of an included file or the layout of an expanded macro. The xasm
manual names `-l` and `-t` and specifies neither file. The ATasm manual lists `-l`, `-s`
and `-g` without their layout; its change log says the debug listing starts with `mads `.

## How it could be settled

Assemble a small original program with each assembler (two banks, an included file, a
macro, a local label) and commit the files as fixtures.

## Current implementation choice

See items 5 to 8 of the header of `crates/top-probe/src/a5200/mod.rs`: any blank
separates label columns; an xasm row ends in `value name`; `Source: path` names the file
that follows, else the rows belong to the listing's name with `.asm`; the ATasm symbol
export is read as `name = $hhhh` or `name: hhhh` lines.

The 5200 session also asks with the mapped cartridge bank as the assembler bank, which
assumes that a program numbers its MADS banks like the cartridge; a label in bank 0 is
found either way. The llvm-mos address layout (item 11 of the same header) was read from
the SDK link script and no ELF file built for the 5200 has been imported yet.
