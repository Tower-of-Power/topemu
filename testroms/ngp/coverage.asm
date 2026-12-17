; SPDX-License-Identifier: MPL-2.0
; Each byte comment was derived from the Toshiba tables. See README.md.
        cpu 93c141
        maxmode on

        ld a,42h                 ; bytes: 21 42
        ld wa,1234h              ; bytes: 30 34 12
        ld xwa,12345678h         ; bytes: 40 78 56 34 12
        ld hl,ix                 ; bytes: DC 8B
        ld ra1,42h               ; bytes: C7 10 03 42
        ld rwa1,1234h            ; bytes: D7 10 03 34 12
        ld xwa1,12345678h        ; bytes: E7 10 03 78 56 34 12
        ld a,a`                  ; bytes: C7 D0 89
        ld qwa`,wa               ; bytes: D7 D2 98
        ld xwa,xwa`              ; bytes: E7 D0 88
        ldf 2                    ; bytes: 17 02
        incf                     ; bytes: 0C
        decf                     ; bytes: 0D

        ld a,(12h:8)             ; bytes: C0 12 21
        ld a,(1234h:16)          ; bytes: C1 34 12 21
        ld a,(123456h:24)        ; bytes: C2 56 34 12 21
        ld a,(xix)               ; bytes: 84 21
        ld a,(xix-3)             ; bytes: 8C FD 21
        ld a,(xix+0:8)           ; bytes: 8C 00 21
        ld a,(xix+1234h)         ; bytes: C3 F1 34 12 21
        ld a,(xwa1)              ; bytes: C3 10 21
        ld a,(xix+c)             ; bytes: C3 03 F0 E4 21
        ld a,(xix+bc)            ; bytes: C3 07 F0 E4 21
        ld a,(-xix)              ; bytes: C4 F0 21
        ld wa,(xix+)             ; bytes: D5 F1 20
        ld xwa,(-xix)            ; bytes: E4 F2 20
        ld (xix+1234h),a         ; bytes: F3 F1 34 12 41
relative:
        ldar xwa,relative        ; bytes: F3 13 FC FF 30
        jr relative              ; bytes: 68 F9
        jrl relative             ; bytes: 78 F6 FF

        swi 3                    ; bytes: FB
        swi                      ; bytes: FF
        reti                     ; bytes: 07
        halt                     ; bytes: 05
        ei 2                     ; bytes: 06 02
        ei                       ; bytes: 06 00
        di                       ; bytes: 06 07
        ldir                     ; bytes: 83 11
        ldirw (xix+),(xiy+)      ; bytes: 95 11
        mul wa,c                 ; bytes: CB 41
        div xwa,bc               ; bytes: D9 50
        muls wa,5                ; bytes: C9 09 05
        divs xwa,1234h           ; bytes: D8 0B 34 12
        daa a                    ; bytes: C9 10
        ldx (12h),34h            ; bytes: F7 00 12 00 34 00
