; SPDX-License-Identifier: MPL-2.0
; Synthetic Neo Geo cartridge, M1 ROM (Z80 program).
;
; Authored for TopEmu from the public Neo Geo developer documentation. The 68000
; sends a command byte through the sound port. This program reads it in the
; NMI handler and answers with the command XOR 0x5a. Command 2 also starts
; ADPCM-A channel 0 on the first 256 bytes of the V ROM. Port numbers follow
; community documentation and are not yet qualified against an oracle.
;
;   in  (0x00)   command from the 68000, read clears the pending latch
;   out (0x04..0x07) YM2610 address/data, A1:A0 = port & 3
;   out (0x08)   enable NMI
;   out (0x0c)   reply to the 68000

        .module sound
        .area   _M1 (ABS)

        .equ    PORT_CMD,   0x00
        .equ    PORT_PA,    0x06        ; YM2610 address, ADPCM bank
        .equ    PORT_PD,    0x07        ; YM2610 data, ADPCM bank
        .equ    PORT_NMION, 0x08
        .equ    PORT_REPLY, 0x0c
        .equ    VAR_CMD,    0xf800
        .equ    VAR_FLAG,   0xf801
        .equ    NREGS,      7

        .org    0x0000
        di
        jp      init

        .org    0x0038
        ei
        reti

        .org    0x0066
nmi:
        push    af
        in      a, (PORT_CMD)
        ld      (VAR_CMD), a
        ld      a, #1
        ld      (VAR_FLAG), a
        pop     af
        retn

        .org    0x0100
init:
        ld      sp, #0xffff
        xor     a
        ld      (VAR_FLAG), a
        out     (PORT_NMION), a
main:
        ld      a, (VAR_FLAG)
        or      a
        jr      z, main
        xor     a
        ld      (VAR_FLAG), a
        ld      a, (VAR_CMD)
        ld      b, a
        xor     #0x5a
        out     (PORT_REPLY), a
        ld      a, b
        cp      #2
        jr      nz, main
        call    play
        jr      main

; Key on ADPCM-A channel 0: total level, channel level and pan, start and
; end in 256-byte units (one block), then key on.
play:
        ld      hl, #regs
        ld      b, #NREGS
1$:     ld      a, (hl)
        inc     hl
        out     (PORT_PA), a
        ld      a, (hl)
        inc     hl
        out     (PORT_PD), a
        nop
        nop
        nop
        nop
        djnz    1$
        ret

regs:
        .db     0x01, 0x3f              ; total level
        .db     0x08, 0xdf              ; channel 0: left and right, level 31
        .db     0x10, 0x00              ; start, low
        .db     0x18, 0x00              ; start, high
        .db     0x20, 0x00              ; end, low
        .db     0x28, 0x00              ; end, high
        .db     0x00, 0x01              ; key on channel 0
