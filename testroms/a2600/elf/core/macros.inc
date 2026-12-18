@ SPDX-License-Identifier: MPL-2.0
@ Shared macros of the top-cortexm test programs (issue #1147).
@
@ Result convention: R7 points at a word window of the test bus; every `out`, `flags`, `chk`
@ and `ichk` line stores one word and carries its hand-derived expectation after `@ =`. The
@ Rust tests read the expectations from this source in line order, so a program must be
@ straight-line (loops and calls may exist, but every output line runs exactly once, in order).
@ R5 is the scratch register of `setc`/`clrc`; R6 the one of `flags`; R7 the result pointer.

    .macro out r
    stmia r7!, {\r}
    .endm

    .macro flags
    mrs r6, apsr
    stmia r7!, {r6}
    .endm

    @ Flags N=0 Z=1 C=1 V=0 (0 - 0).
    .macro setc
    movs r5, #0
    cmp r5, r5
    .endm

    @ Flags N=1 Z=0 C=0 V=0 (1 - 2).
    .macro clrc
    movs r5, #1
    cmp r5, #2
    .endm

    @ Branch on condition \cc and record 1 in result word \n of the current window when taken.
    @ R3 must hold 1; the stores do not touch the flags.
    .macro chk cc, n
    b\cc 8f
    b 9f
8:  str r3, [r7, #(4*\n)]
9:
    .endm

    @ The same through an IT block: a conditional store.
    .macro ichk cc, n
    it \cc
    str\cc r3, [r7, #(4*\n)]
    .endm

    @ A literal pool in the middle of a program, branched over.
    .macro pool
    b 7f
    .ltorg
7:
    .endm
