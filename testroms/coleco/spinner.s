; SPDX-License-Identifier: MPL-2.0
; Sixteen interrupts of the encoder on port 1. Turn the speed roller one way;
; the screen is yellow until all have arrived.
;
; Results: interrupts, those with D7 high, those with D4 low, those with D5
; low, and D7 one millisecond after the last one. D5 tells the way the
; roller turned (0 or all sixteen), so the last two are not judged (U-4009).

start:  BEGIN
        VREG    7, 0x0a
        out     (JOYSTICK), a
        ld      bc, 0
        ld      de, 0
        ei
wait:   ld      a, b
        cp      16
        jr      c, wait
        di
        ld      a, b
        call    put
        ld      a, c
        call    put
        ld      a, d
        call    put
        ld      a, e
        call    put
        ld      b, 0
pause:  djnz    pause
        in      a, (PORT1)
        and     0x80
        call    put

        ld      de, expected
        ld      b, end - expected
        jp      finish

on_int: push    af
        in      a, (PORT1)
        inc     b
        bit     7, a
        jr      z, rest
        inc     c
rest:   bit     4, a
        jr      nz, phase
        inc     d
phase:  bit     5, a
        jr      nz, seen
        inc     e
seen:   pop     af
        ei
        reti
on_nmi: retn

expected:
        .byte   16, 16, 16
end:
        .include "screen.inc"
