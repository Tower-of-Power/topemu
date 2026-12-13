; SPDX-License-Identifier: 0BSD
; TopSound feasibility player. All counts in Z80 T, including +3 per
; ROM/PSG byte (MD bus spec). DMA and BUSREQ holds are additional.
; HL walks the bank window, BC counts slots, D stays at $40 between slots.
        .text
        di
        ld sp,0x2000
        im 1
        jp setup

; No subroutines. Discard the HALT return address (2-byte high water).
; IM1 13 + marker 13. Marker to first slot = 10 + 2*16 + 4+4+10 = 60.
        .org 0x38
tick:
        ld (0x1ff0),a
        pop af
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ld a,b
        or c
        jp z,stop
slot:
        .if DAC
        ld a,(hl)              ; 10+6+13 = 29, DAC remains selected
        inc hl
        ld (0x4001),a
        .endif

        ld a,(hl)              ; 16+7+10 = 33, tag is the port offset
        inc hl
        cp 4
        jp nc,special
        .if DAC
        .rept 9                ; 36 extra T before FM, 96 T from DAC data
        nop
        .endr
        .endif
        ld e,a                 ; 4+16+7 = 27 to address
        ld a,(hl)
        inc hl
        ld (de),a
        inc e                  ; 4+16+7 = 27 to data
        ld a,(hl)
        inc hl
        ld (de),a
        .if DAC
        .rept 20               ; 80+7+13 = 100 to re-select, enough
        nop                    ; for all 12 rotating write slots
        .endr
        ld a,0x2a
        ld (0x4000),a
        .rept 4                ; 16+13 = 29
        nop
        .endr
        ld a,(0x1ff0)
        .endif
        jp next                ; 10. Plain 97, DAC 291 before tail.

special:
        .if DAC
        cp 5                   ; bank at 29+33+7+10 = 79
        jp z,change_bank
        jp nc,idle             ; idle or PSG at 89
        .else
        cp 6                   ; 7+10, plain PSG effect moves to +79 T
        jp nc,plain_idle
        .endif
        ld a,(hl)              ; 16+16 = 32
        inc hl
        ld (0x7f11),a
        .if DAC
        .rept 40               ; 121+160+10 = 291
        nop
        .endr
        jp next
idle:
        .rept 48               ; 89+192+10 = 291
        nop
        .endr
        jp next
change_bank:
        ld a,(hl)              ; 10, last byte in old bank
        ld de,0x6000           ; 10
        .rept 8                ; 88
        ld (de),a
        rrca
        .endr
        xor a                  ; 4+7, A23=0
        ld (de),a
        ld hl,0x8000           ; 10+10
        ld de,0x4000
        .rept 15               ; 79+10+10+88+11+20+60+13 = 291
        nop
        .endr
        ld a,(0x1ff0)
        .else
        ld a,0                 ; 33+17+32+15 = 97
        nop
        nop
        .endif
next:
        dec bc                 ; 6+4+4+10 = 24 even on final slot
        ld a,b                 ; totals 121 plain, 315 DAC
        or c
        jp nz,slot
        ld (0x1ff1),a          ; 13, end marker
wait:
        ei                     ; 4+4 to interruptible HALT
        halt
stop:
        halt                   ; zero count ends the one-shot stream
        jr stop

        .if !DAC
plain_idle:
        .rept 6                ; 33+17+24+13+10 = 97
        nop
        .endr
        ld a,(0x1ff0)
        jp next
        .endif

setup:
        ld hl,0x6000
        ld (hl),1              ; bank 1, all nine bits LSB first
        xor a
        .rept 8
        ld (hl),a
        .endr
        ld de,0x4000
        .if DAC
        ld a,0x2a
        ld (de),a
        .endif
        ld hl,STREAM
        jp wait
