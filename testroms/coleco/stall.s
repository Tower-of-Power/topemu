; SPDX-License-Identifier: MPL-2.0
; How long a write to the sound chip stops the processor (U-4001).
;
; Three loops run for 32 fields each, counted by the frame interrupt. Each
; turn has sixteen instructions under test: NOP, then OUT to a port nobody
; decodes, then OUT to the sound chip. The three 16-bit counts follow, low byte
; first. README.md has the arithmetic.

        .macro  MEASURE insn
        ld      a, 0x9f                 ; channel 1 off, also the byte written
        ld      e, a
        in      a, (VCTRL)
        ld      a, 0xa0                 ; blank screen, interrupt on
        out     (VCTRL), a
        ld      a, 0x81
        out     (VCTRL), a
        ld      a, e
        halt                            ; the first field starts here
        ld      hl, 0
        ld      d, l
turn\@: .rept   16
        \insn
        .endr
        inc     hl
        bit     5, d
        jp      z, turn\@
        VREG    1, 0x80
        ld      a, l
        call    put
        ld      a, h
        call    put
        .endm

start:  BEGIN
        MEASURE nop
        MEASURE "out (0x40), a"
        MEASURE "out (SOUND), a"
        ld      de, 0
        ld      b, 0
        jp      finish

on_int: reti
on_nmi: push    af
        in      a, (VCTRL)
        inc     d
        pop     af
        retn

        .include "screen.inc"
