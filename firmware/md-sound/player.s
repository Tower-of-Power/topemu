; SPDX-License-Identifier: 0BSD
; TopSound VBlank player. All counts in Z80 T, including +3 per
; ROM/PSG byte (MD bus spec). DMA and BUSREQ holds are additional.
; HL walks the bank window, BC counts slots, D stays at $40 between slots.
        .ifndef EXPORT
        .equ EXPORT,0
        .endif
        .text
        di
        ld sp,0x2000
        im 1
        jp setup

; No subroutines. Discard the HALT return address (2-byte high water).
; IM1 13 + marker 13. Marker to first slot = 10 + 2*16 + 4+4+10 = 60.
        .org 0x38
tick:
        .if EXPORT
        pop af
        .endif
        ld (0x1ff0),a
        .if !EXPORT
        pop af
        .endif
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        .if EXPORT
        ld a,c
        ex af,af'              ; keep the low count byte for the HALT phase
        .endif
        ld a,b
        or c
        .if EXPORT
        jr nz,slot             ; 12 T taken: still 60 T from marker to slot
        jp finish
        .else
        jp z,stop
        .endif
; Select a linear cart bank. Shift A15–A22 and zero A23.
        .macro select_bank
        ld de,0x6000           ; 10
        .rept 8                ; 88
        ld (de),a
        rrca
        .endr
        xor a                  ; 11
        ld (de),a
        .endm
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
        cp 5                   ; 7+10, plain PSG effect stays at +79 T
        jp nc,plain_control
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
        cp 7
        jp z,jump_loop
        ld a,0
        .rept 42               ; 89+17+7+168+10 = 291
        nop
        .endr
        jp next
change_bank:
        ld a,(hl)              ; 10, last byte in old bank
        select_bank            ; 109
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
        .if EXPORT
; VBlank periods are multiples of four T. Balance the whole IRQ-to-HALT
; path modulo four so every INT is sampled at the same field phase.
        ex af,af'
        .if !DAC
        cpl                    ; plain slots add +count mod 4
        .endif                 ; DAC slots add -count mod 4
        rrca
        jr c,1f                ; 12 vs 7 T, adds 1 mod 4 for bit zero
1:      rrca
        jr c,2f                ; 12 vs 14 T, adds 2 mod 4 for bit one
        ld a,0
2:
        .if DAC
        jp wait                ; 10 T to balance the fixed cost
        .else
        ld a,0                 ; 7 T to balance the fixed cost
        .endif
        .endif
wait:
        ei                     ; 4+4 to interruptible HALT
        halt
stop:
        halt                   ; zero count ends the one-shot stream
        jr stop

        .if !DAC
plain_control:
        cp 6
        jp z,plain_idle
        cp 7
        jp z,jump_loop
        ld a,(hl)
        select_bank
        ld hl,0x8000
        ld de,0x4000
        jp next                ; 84+10+109+20+10 = 233 (+136 T)
plain_idle:
        .rept 5                ; 67+20+10 = 97
        nop
        .endr
        jp next
        .endif

; A final-slot loop record supplies the bank and little-endian window address.
; Read all three bytes before shifting the latch. Leave the sound chips alone.
jump_loop:
        ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl               ; 3*10 + 2*6 + 4 = 46 T; no INC HL after the high byte
        select_bank
        .if DAC
        jp loop_done           ; 106+46+109+10+10+10 = 291
loop_done:
        .else
        inc de                 ; 84+46+109+6+10+10 = 265 (+168 T)
        .endif
        ld de,0x4000
        jp next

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

        .if EXPORT
finish:
        ld hl,mutes
        ld c,4
3:      ld a,(hl)
        inc hl
        ld (0x7f11),a
        dec c
        jr nz,3b
        .if DAC
        ld a,0x2b
        ld (0x4000),a
        call settle
        xor a
        ld (0x4001),a
        call settle
        .endif
        ld a,0x28
        ld (0x4000),a
        ld c,6
4:      call settle
        ld a,(hl)
        inc hl
        ld (0x4001),a
        dec c
        jr nz,4b
        ld a,1
        ld (0x1ff2),a          ; homebrew status: loaded and ready
        jp stop
settle:
        ld b,8                 ; allow a full YM write rotation
5:      djnz 5b
        ret
mutes:
        .byte 0x9f,0xbf,0xdf,0xff,0,1,2,4,5,6
        .endif
