; SPDX-License-Identifier: MPL-2.0
; Detects a Super Game Module the way its software does, and checks what it
; adds. Results: RAM at $2000 before it is enabled, then after, RAM at $0000,
; the firmware back in place, a register of the module's sound chip.
;
; While the module's RAM is on, it replaces the console's RAM and the stack
; with it. That part therefore keeps its results in registers.

; Leave 1 in \reg if a cell holds what is written to it, else 0. Uses A.
        .macro  PROBE address, reg
        ld      \reg, 0
        ld      a, 0x5a
        ld      (\address), a
        ld      a, (\address)
        cp      0x5a
        jr      nz, no\@
        ld      a, 0xa5
        ld      (\address), a
        ld      a, (\address)
        cp      0xa5
        jr      nz, no\@
        ld      \reg, 1
no\@:
        .endm

start:  BEGIN
        ld      a, (0)
        ld      l, a
        PROBE   0x2000, b
        ld      a, 0x01
        out     (0x53), a
        PROBE   0x2000, c
        ld      a, 0x0d
        out     (0x7f), a
        PROBE   0x0000, d
        ld      a, 0x0f
        out     (0x7f), a
        ld      e, 0
        ld      a, (0)
        cp      l
        jr      nz, changed
        inc     e
changed:
        xor     a                       ; the console's RAM and stack again
        out     (0x53), a

        ld      a, b
        call    put
        ld      a, c
        call    put
        ld      a, d
        call    put
        ld      a, e
        call    put
        xor     a                       ; fine tone of channel A
        out     (0x50), a
        ld      a, 0x55
        out     (0x51), a
        in      a, (0x52)
        call    put

        ld      a, c
        or      a
        ld      de, without
        jr      z, judge_it
        ld      de, with
judge_it:
        ld      b, end - with
        jp      finish

on_int: reti
on_nmi: retn

without:
        .byte   0, 0, 0, 1, 0xff
with:
        .byte   0, 1, 1, 1, 0x55
end:
        .include "screen.inc"
