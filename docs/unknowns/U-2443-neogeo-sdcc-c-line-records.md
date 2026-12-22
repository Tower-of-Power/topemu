---
system: neogeo
component: "SDCC C line records"
question: "What exactly does `sdld -y` write for a line of C source in a `.cdb` file, and is the shape the importer reads (`L:C$file$line$block$level:ADDRESS`) the real one?"
impact: low
impact_note: "Z80 programs written in C; assembly lines are observed"
filed_from: "SDCC debug-file importer ([`sdcc.rs`](../../crates/top-probe/src/symbols/sdcc.rs), issue #948) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2443 — Shape of the C line records in an SDCC `.cdb` file

- System — `neogeo`
- Impact — low
- Source keys and contract — [`sdcc.rs`](../../crates/top-probe/src/symbols/sdcc.rs) "Formats", T-NEO-DBG8 #948, M-NG epic

## Question

What exactly does `sdld -y` write for a line of C source in its `.cdb` file? The debugger reads `L:C$file$line$block$level:ADDRESS` (upper-case hexadecimal address, source named by base name) and skips the function records `G$`, `XG$` and `XF$`.

## Why it matters

A Neo Geo sound driver written in C (for example with ngdevkit's SDCC) can only show source lines and take `file:line` breakpoints if the C records are read right. A wrong shape would import no lines, without an error, for a program that has them.

## What the references say

The assembly records (`L:A$module$line:ADDRESS`) were observed first-hand: the pinned toolchain's `sdasz80 -alosjy` and `sdld -n -i -m -j -y` ran on `testroms/neogeo/sound.s`, and their output is the fixture. The C record shape comes from the SDCC user guide's debugging chapter and from memory of the compiler's debug output, not from a compiler run: the installed toolchain's `sdcc` stops with "cannot execute `cc1`", so no C file could be compiled. Confidence: documentation for the shape, none observed.

## How it could be settled

Compile one small C file of our own with `sdcc -mz80 --debug`, link it with `sdld -y`, and compare the `L:` records with the importer's expectations (the hand-written sample `crates/top-probe/tests/fixtures/neo/c-sample.cdb` is the stand-in to replace). That needs a toolchain whose SDCC preprocessor works.

## Current implementation choice

The importer reads the shape above and ignores every other `L:` record. A record that names a C line with an unreadable line number or address is an error that names the file and line; any other shape is skipped without a message.
