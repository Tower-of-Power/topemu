; SPDX-License-Identifier: 0BSD
; TopSound VBlank player for SMS, GG and SG-1000.
; HL is the current record; BC and DE are scratch. All paths stay in bank 0.
        .text
        di
        ld sp,0xc3f0
        im 1
        jp setup

        .org 0x38
        jp field
        .org 0x66
        retn                    ; Pause has no transport action.

        .org 0x100
stream: .word 0                  ; Exporter supplies first CPU address.
bank:   .byte 0                  ; Exporter supplies first Sega page.
opll:   .byte 0                  ; Exporter identifies the Japanese SMS profile.
gg:     .byte 0                  ; Exporter identifies Game Gear.
marker  .equ 0xc3e0

setup:
        xor a
        ld (0xfffc),a
        ld a,(bank)
        ld (0xffff),a
        ld a,(gg)
        or a
        jr z,video_setup
        ld a,0xff
        out (0x06),a            ; Game Gear stereo, never SMS memory control
video_setup:
        in a,(0xbf)             ; reset the VDP command latch
        xor a
        out (0xbf),a
        ld a,0x80               ; R0: no line interrupts
        out (0xbf),a
        ld a,0xa0
        out (0xbf),a
        ld a,0x81               ; R1: 16 KiB VRAM, VBlank interrupt, blank display
        out (0xbf),a
        in a,(0xbf)
        ld hl,(stream)
wait:
        ei
        halt
        jp wait

field:
        pop af                  ; discard the halted PC
        in a,(0xbf)             ; acknowledge VBlank
        ld (marker),a
        ld b,(hl)               ; 7
        inc hl                  ; 6
        ld a,b                  ; 4
        cp 255                  ; 7, stop record
        jp z,stop               ; 10
        or a                    ; 4, blank field
        jp z,next               ; 10
slot:
        ld c,(hl)               ; 7, target I/O port
        inc hl                  ; 6
        ld a,(hl)               ; 7, value
        inc hl                  ; 6
        out (c),a               ; 12
        .rept 9                 ; 36, covers YM2413 and TI PSG write gaps
        nop
        .endr
        dec b                   ; 4
        jp nz,slot              ; 10, total 88 T on either path
next:
        ld e,(hl)               ; 7, next CPU address low byte
        inc hl                  ; 6
        ld d,(hl)               ; 7, high byte
        inc hl                  ; 6
        ld a,(hl)               ; 7, next page
        ld (0xffff),a           ; 13
        ex de,hl                ; 4
        ld a,(marker)           ; 13
        inc de                  ; 6, balance the four-T HALT phase
        jp wait                 ; 10

stop:
        ld a,(opll)
        or a
        jr z,mute
        xor a
        out (0xf2),a
mute:
        ld hl,mutes
        ld b,4
mute_one:
        ld a,(hl)
        inc hl
        out (0x7f),a
        .rept 8
        nop
        .endr
        djnz mute_one
park:
        halt
        jp park
mutes:  .byte 0x9f,0xbf,0xdf,0xff
