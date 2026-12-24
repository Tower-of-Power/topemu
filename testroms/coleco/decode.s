; SPDX-License-Identifier: MPL-2.0
; Address and port decode of the bare console with an 8 KiB cartridge.

start:  BEGIN
; Write one cell of the 1 KiB RAM through each 1 KiB of $6000-$7FFF and
; count the writes that arrive.
        ld      hl, 0x6200
        ld      de, 0x0400
        ld      bc, 0x0800
mirror: ld      (hl), b
        ld      a, (0x7200)
        cp      b
        jr      nz, apart
        inc     c
apart:  add     hl, de
        djnz    mirror
        ld      a, c
        call    put

; Nothing answers here, nor above the end of the cartridge (U-4003).
        ld      a, (0x2000)
        call    put
        ld      a, (0x5fff)
        call    put
        ld      a, (0xa000)
        call    put
        ld      a, (0xffff)
        call    put

; Two read strobes of the port decoder are not connected (U-4008).
        in      a, (0x80)
        call    put
        in      a, (0xdf)
        call    put

; The video chip looks at A0 only: one byte in through the lowest pair of
; ports and out through the highest.
        ld      a, 0x34
        out     (0xa1), a
        ld      a, 0x40 | 0x12
        out     (0xa1), a
        ld      a, 0x5a
        out     (0xa0), a
        ld      a, 0x34
        out     (0xbf), a
        ld      a, 0x12
        out     (0xbf), a
        nop
        nop
        nop
        in      a, (0xbe)
        call    put

        ld      de, expected
        ld      b, end - expected
        jp      finish

on_int: reti
on_nmi: retn

expected:
        .byte   8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x5a
end:
        .include "screen.inc"
