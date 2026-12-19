; SPDX-License-Identifier: 0BSD
; TopSound Z80 music player for Neo Geo AES / MVS cartridges (M1 ROM).
;
; Clean-room authored for TopEmu. The 68000 drives playback through the sound
; command port ($320000 -> Z80 NMI, read at port $00; replies on port $0C):
;   $20 (CMD_START) -> mute all, reset stream to hdr_ptr/hdr_bank, reply $A0
;   $21 (CMD_TICK)  -> dispatch one field of YM2610 strobes, reply $A1 (or $A2)
;   $22 (CMD_STOP)  -> mute all FM/SSG/ADPCM-A/ADPCM-B voices, reply $A2
;   other bytes     -> echo command as reply (keeps BIOS boot handshake live)
;
; Stream layout (banked via NEO-ZMC 16 KiB window 3 at $8000..$BFFF):
;   Port $0B read selects the 16 KiB bank in bits 15..8 of the I/O address
;   (register A in `in a, (0x0b)`). Each field record stays inside one 16 KiB
;   bank:
;     u16 LE count      ($FFFF = stop record)
;     count * (u8 port, u8 value) for YM2610 ports $04..$07
;     u16 LE next_ptr   (address in $8000..$BFFF)
;     u8     next_bank  (16 KiB bank number 1..15)
;
; Timing: the first OUT lands 114 Z80 T-states after the field marker store at
; $F806 and consecutive OUT instructions are 76 Z80 T-states apart (152 YM2610
; clocks, above the 83-clock register busy wait).

        .module neogeo_player
        .area   _M1 (ABS)

        .equ    PORT_CMD,    0x00
        .equ    PORT_NMION,  0x08
        .equ    PORT_BANK16, 0x0b
        .equ    PORT_REPLY,  0x0c

        .equ    CMD_START,   0x20
        .equ    CMD_TICK,    0x21
        .equ    CMD_STOP,    0x22
        .equ    REPLY_READY, 0xa0
        .equ    REPLY_PLAY,  0xa1
        .equ    REPLY_STOP,  0xa2

        .equ    VAR_CMD,     0xf800
        .equ    VAR_FLAG,    0xf801
        .equ    VAR_STATE,   0xf802
        .equ    VAR_BANK,    0xf803
        .equ    VAR_PTR,     0xf804     ; 2 bytes LE
        .equ    VAR_MARKER,  0xf806     ; incrementing field counter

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

        ; Header patched by crates/top-music/src/rom/neogeo.rs.
        .org    0x0100
hdr_ptr:
        .dw     0x8000
hdr_bank:
        .db     0x01

        .org    0x0110
init:
        ld      sp, #0xfff0
        xor     a
        ld      (VAR_FLAG), a
        ld      (VAR_STATE), a
        ld      (VAR_MARKER), a
        call    mute_all
        xor     a
        out     (PORT_REPLY), a
        out     (PORT_NMION), a

wait:
        ld      a, (VAR_FLAG)
        or      a
        jr      z, wait
        xor     a
        ld      (VAR_FLAG), a
        ld      a, (VAR_CMD)
        cp      #CMD_START
        jr      z, cmd_start
        cp      #CMD_TICK
        jr      z, cmd_tick
        cp      #CMD_STOP
        jr      z, cmd_stop
        out     (PORT_REPLY), a
        jr      wait

cmd_start:
        call    mute_all
        ld      hl, (hdr_ptr)
        ld      (VAR_PTR), hl
        ld      a, (hdr_bank)
        ld      (VAR_BANK), a
        ld      a, #1
        ld      (VAR_STATE), a
        ld      a, #REPLY_READY
        out     (PORT_REPLY), a
        jr      wait

cmd_stop:
        call    mute_all
        xor     a
        ld      (VAR_STATE), a
        ld      a, #REPLY_STOP
        out     (PORT_REPLY), a
        jr      wait

cmd_tick:
        ld      a, (VAR_STATE)
        or      a
        jr      nz, dispatch
        ld      a, #REPLY_STOP
        out     (PORT_REPLY), a
        jr      wait

dispatch:
        ld      a, (VAR_BANK)
        in      a, (PORT_BANK16)        ; select 16 KiB window at $8000..$BFFF
        ld      hl, #VAR_MARKER
        inc     (hl)                    ; field dispatch marker
        ld      hl, (VAR_PTR)           ; 16 T
        ld      e, (hl)                 ;  7 T, count low
        inc     hl                      ;  6 T
        ld      d, (hl)                 ;  7 T, count high
        inc     hl                      ;  6 T
        ld      a, e                    ;  4 T
        and     d                       ;  4 T
        inc     a                       ;  4 T -> Z iff DE == $FFFF
        jr      z, stop_record          ;  7 T not taken
        ld      a, d                    ;  4 T
        or      e                       ;  4 T
        jr      z, field_footer         ;  7 T not taken

slot:
        ld      c, (hl)                 ;  7 T, target YM2610 port ($04..$07)
        inc     hl                      ;  6 T
        ld      a, (hl)                 ;  7 T, value
        inc     hl                      ;  6 T
        out     (c), a                  ; 12 T, strobe (first at +114 T)
        dec     de                      ;  6 T
        ld      a, d                    ;  4 T
        or      e                       ;  4 T
        nop                             ;  4 T
        nop                             ;  4 T
        nop                             ;  4 T
        jr      nz, slot                ; 12 T taken -> 76 T between strobes

field_footer:
        ld      e, (hl)
        inc     hl
        ld      d, (hl)
        inc     hl
        ld      a, (hl)
        ex      de, hl
        ld      (VAR_PTR), hl
        ld      (VAR_BANK), a
        ld      a, #REPLY_PLAY
        out     (PORT_REPLY), a
        jp      wait

stop_record:
        call    mute_all
        xor     a
        ld      (VAR_STATE), a
        ld      a, #REPLY_STOP
        out     (PORT_REPLY), a
        jp      wait

mute_all:
        ld      hl, #mutes
        ld      b, #20
1$:     ld      c, (hl)
        inc     hl
        ld      a, (hl)
        inc     hl
        out     (c), a
        ld      d, #12
2$:     dec     d
        jr      nz, 2$
        djnz    1$
        ret

mutes:
        .db     0x04, 0x28, 0x05, 0x01  ; FM1 key-off
        .db     0x04, 0x28, 0x05, 0x02  ; FM2 key-off
        .db     0x04, 0x28, 0x05, 0x05  ; FM3 key-off
        .db     0x04, 0x28, 0x05, 0x06  ; FM4 key-off
        .db     0x04, 0x07, 0x05, 0x3f  ; SSG mixer: disable all
        .db     0x04, 0x08, 0x05, 0x00  ; SSG1 volume 0
        .db     0x04, 0x09, 0x05, 0x00  ; SSG2 volume 0
        .db     0x04, 0x0a, 0x05, 0x00  ; SSG3 volume 0
        .db     0x06, 0x00, 0x07, 0xbf  ; ADPCM-A: key off all 6 voices
        .db     0x04, 0x10, 0x05, 0x01  ; ADPCM-B: reset voice
