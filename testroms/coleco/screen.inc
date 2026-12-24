; SPDX-License-Identifier: MPL-2.0
; The result list, its verdict and the screen that shows both.

unused: ret

; Append A to the list.
put:    ld      (iy + 0), a
        inc     iy
        ret

; Compare the first B results with the bytes at DE, show both and stop.
; B = 0 is a measurement without an expectation.
finish: di
        push    de
        push    bc
        push    iy
        pop     hl
        ld      de, 0 - RESULTS
        add     hl, de
        ld      a, l
        ld      (COUNT), a
        pop     bc
        pop     de
        push    de
        push    bc
        ld      hl, RESULTS
        ld      c, 0
        ld      a, b
        or      a
        jr      z, judged
        inc     c
judge:  ld      a, (de)
        cp      (hl)
        jr      z, agrees
        ld      c, 2
agrees: inc     hl
        inc     de
        djnz    judge
judged: ld      a, c
        ld      (VERDICT), a

        VREG    0, 0x00
        VREG    1, 0x80
        VREG    2, 0x06                 ; names at $1800
        VREG    3, 0x80                 ; colours at $2000
        VREG    4, 0x00                 ; patterns at $0000
        VREG    5, 0x36                 ; sprites at $1B00
        VREG    6, 0x07
        ld      hl, 0x1b00
        call    vram
        ld      a, 0xd0                 ; no sprites
        out     (VDATA), a
        ld      hl, 0x2000
        call    vram
        ld      b, 32
colour: ld      a, 0xf0
        out     (VDATA), a
        djnz    colour
        ld      hl, 0
        call    vram
        ld      hl, glyphs
        ld      b, 17 * 8
glyph:  ld      a, (hl)
        out     (VDATA), a
        inc     hl
        djnz    glyph
        ld      hl, 0x1800
        call    vram
        ld      c, 3
clear:  ld      a, BLANK                ; B is 0: 256 cells a turn
        out     (VDATA), a
        djnz    clear
        dec     c
        jr      nz, clear

        ld      a, (COUNT)
        ld      b, a
        ld      de, RESULTS
        ld      hl, 0x1800 + 2 * 32 + 4
        call    print
        pop     bc
        pop     de
        ld      hl, 0x1800 + 13 * 32 + 4
        call    print

        ld      a, (VERDICT)
        ld      hl, colours
        ld      e, a
        ld      d, 0
        add     hl, de
        ld      a, (hl)
        out     (VCTRL), a
        ld      a, 0x87
        out     (VCTRL), a
        VREG    1, 0xc0
        ld      a, 0xa5
        ld      (DONE), a
stop:   jr      stop

; Dark blue measured, green as expected, red not.
colours:
        .byte   0x04, 0x02, 0x08

; Set the video memory write address to HL.
vram:   ld      a, l
        out     (VCTRL), a
        ld      a, h
        or      0x40
        out     (VCTRL), a
        ret

; Print B bytes from DE, eight to a row, from name cell HL.
print:  ld      a, b
        or      a
        ret     z
row:    call    vram
        ld      c, 8
cell:   ld      a, (de)
        rrca
        rrca
        rrca
        rrca
        call    digit
        ld      a, (de)
        call    digit
        ld      a, BLANK
        out     (VDATA), a
        inc     de
        dec     b
        ret     z
        dec     c
        jr      nz, cell
        push    de
        ld      de, 32
        add     hl, de
        pop     de
        jr      row
digit:  and     0x0f
        out     (VDATA), a
        ret

glyphs:
        .byte   0x70, 0x88, 0x98, 0xa8, 0xc8, 0x88, 0x70, 0x00
        .byte   0x20, 0x60, 0x20, 0x20, 0x20, 0x20, 0x70, 0x00
        .byte   0x70, 0x88, 0x08, 0x10, 0x20, 0x40, 0xf8, 0x00
        .byte   0x70, 0x88, 0x08, 0x30, 0x08, 0x88, 0x70, 0x00
        .byte   0x10, 0x30, 0x50, 0x90, 0xf8, 0x10, 0x10, 0x00
        .byte   0xf8, 0x80, 0xf0, 0x08, 0x08, 0x88, 0x70, 0x00
        .byte   0x30, 0x40, 0x80, 0xf0, 0x88, 0x88, 0x70, 0x00
        .byte   0xf8, 0x08, 0x10, 0x20, 0x20, 0x20, 0x20, 0x00
        .byte   0x70, 0x88, 0x88, 0x70, 0x88, 0x88, 0x70, 0x00
        .byte   0x70, 0x88, 0x88, 0x78, 0x08, 0x10, 0x60, 0x00
        .byte   0x20, 0x50, 0x88, 0x88, 0xf8, 0x88, 0x88, 0x00
        .byte   0xf0, 0x88, 0x88, 0xf0, 0x88, 0x88, 0xf0, 0x00
        .byte   0x70, 0x88, 0x80, 0x80, 0x80, 0x88, 0x70, 0x00
        .byte   0xe0, 0x90, 0x88, 0x88, 0x88, 0x90, 0xe0, 0x00
        .byte   0xf8, 0x80, 0x80, 0xf0, 0x80, 0x80, 0xf8, 0x00
        .byte   0xf8, 0x80, 0x80, 0xf0, 0x80, 0x80, 0x80, 0x00
        .byte   0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
