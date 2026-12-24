; SPDX-License-Identifier: MPL-2.0
; The controller latch and its strobes. Hold the stick up, the left button and
; key 1 of the hand controller in port 1; nothing on port 2. The screen is
; yellow until all three are held.

start:  BEGIN
        VREG    7, 0x0a
held:   out     (JOYSTICK), a
        call    settle
        in      a, (PORT1)
        cpl
        and     0x41                    ; up and left button
        cp      0x41
        jr      nz, held
        out     (KEYPAD), a
        call    settle
        in      a, (PORT1)
        and     0x0f
        cp      0x0f                    ; some key
        jr      z, held

; The first and last address of each strobe, read back through the mirrors of
; both ports.
        out     (0xc0), a
        call    settle
        in      a, (0xfc)
        call    put
        out     (0x9f), a
        call    settle
        in      a, (0xfd)
        call    put
        out     (0xdf), a
        call    settle
        in      a, (0xe1)
        call    put
        out     (0x80), a
        call    settle
        in      a, (0xe0)
        call    put
        in      a, (0xfe)
        call    put
        out     (0xc0), a
        call    settle
        in      a, (0xe3)
        call    put

        ld      de, expected
        ld      b, end - expected
        jp      finish

; Contacts settle and the lines charge.
settle: ld      b, 64
pause:  djnz    pause
        ret

on_int: reti
on_nmi: retn

expected:
        .byte   0x3e, 0x7d, 0x3e, 0x7d, 0x7f, 0x7f
end:
        .include "screen.inc"
