; SPDX-License-Identifier: MPL-2.0
; Bank latch of a 128 KiB MegaCart. The build puts the number of each bank at
; its offsets $3FB0-$3FFF. This program is in bank 7, always seen at $8000.

start:  BEGIN
        ld      a, (0xffb0)             ; the bank at power-on
        call    put
; Reading $FFF8+n selects bank n, and the read itself returns the new bank.
        ld      hl, 0xfff8
select: ld      a, (hl)
        call    put
        ld      a, (0xffb0)
        call    put
        inc     l
        jr      nz, select
; The rest of the last 64 bytes selects too.
        ld      a, (0xffc5)
        call    put
        ld      a, (0xbfb0)             ; the fixed bank
        call    put
; Not judged: whether a write selects (U-4004). 2 if it does, 5 if not.
        ld      (0xfffa), a
        ld      a, (0xffb0)
        call    put

        ld      de, expected
        ld      b, end - expected
        jp      finish

on_int: reti
on_nmi: retn

expected:
        .byte   0
        .byte   0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7
        .byte   5, 7
end:
        .include "screen.inc"
