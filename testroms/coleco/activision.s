; SPDX-License-Identifier: MPL-2.0
; Bank latch of the 64 KiB Activision board. The build puts the number of each
; bank at its offsets $3FB0-$3FFF. This program is in bank 0, always seen at
; $8000. Only the three documented bank addresses are written.

start:  BEGIN
        ld      (0xffa0), a
        call    bank
        ld      a, (0xff90)             ; a read selects nothing
        call    bank
        ld      (0xffb0), a
        call    bank
        ld      (0xff90), a
        call    bank
        ld      a, (0xbfc0)             ; the fixed bank
        call    put

        ld      de, expected
        ld      b, end - expected
        jp      finish

bank:   ld      a, (0xffc1)
        jp      put

on_int: reti
on_nmi: retn

expected:
        .byte   2, 2, 3, 1, 0
end:
        .include "screen.inc"
