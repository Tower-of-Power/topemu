---
system: md
component: vasm old listing macro call sites
question: "How can a consumer of a vasm `-Lfmt=old` listing recover the invoking file and line for every byte row produced by a macro expansion, including nested macros and invocations hidden by listing directives?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0960 — vasm old listing macro call sites

## Question

How can a consumer of a vasm `-Lfmt=old` listing recover the invoking file
and line for every byte row produced by a macro expansion, including nested
macros and invocations hidden by listing directives?

## Why it matters

The Mega Drive debugger uses the listing for the Source pane and
`file:line` breakpoints on an absolute `-Fbin` build.

## What the references say

The [vasm manual §2.1][options] describes `-no-msrcdebug` as a debug-output
option for using invocation coordinates. The [Motorola `msource` directive][mot]
is documented for Hunk line debugging (official). In vasm 2.0f the two old
listings generated from [the fixture](../../crates/top-probe/tests/fixtures/vasm/game.s)
with and without `-no-msrcdebug` are identical. Its expanded rows use a
synthetic source ID whose Sources entry is the macro name (single-source).

## How it could be settled

Find a documented listing option or record for the expansion's parent
coordinate. Verify it with nested calls, repeated invocations, and
`nolist` and `list` transitions before adopting it.

## Current implementation choice

Use the main source and include paths corroborated by their visible directives.
Skip expansion rows with synthetic source IDs. Their labels still come from
the symbol table.

[options]: https://sun.hasenbraten.de/vasm/release/vasm.html#General-Assembler-Options
[mot]: https://sun.hasenbraten.de/vasm/release/vasm.html#Mot-Syntax-Module
