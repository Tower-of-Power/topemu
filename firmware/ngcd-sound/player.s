; SPDX-License-Identifier: 0BSD
; TopSound Z80 player for the Neo Geo CD YM2610 (OPNB).
;
; The 68000 loader uploads this image to Z80 RAM, releases the sound CPU
; and posts one mailbox command per field (1 = tick, 2 = stop,
; 3 = restart) to $320000. The command raises the Z80 NMI; the handler at
; $0066 records it and the main loop dispatches one field record:
; a little-endian u16 strobe count, that many (port, value) pairs for
; ports $04-$07, then a little-endian u16 Z80 address of the next record.
; Count $FFFF is the stop record. The player writes a marker byte to
; $FE00 at the start of every field dispatch and posts its state to the
; 68000 through port $0C (0 = stopped, 1 = ready, 2 = playing).
;
; Timing, in Z80 T-states from the marker store to the completing OUT:
; the first strobe lands 159 T after the marker and consecutive strobes
; are 76 T apart (152 YM2610 clocks, above the 83-clock busy wait).
; The slot loop below is 76 T per iteration including the JR NZ taken
; path (7+6+7+6+12+10+8+8+12, IX holds the count); the final
; iteration's untaken jump makes every field path congruent modulo
; four T, matching the HALT polling phase so field timing repeats
; exactly.
        .text
        di
        ld sp,0xfff0
        jp setup

        .equ marker,0xfe00
        .equ marker_count,0xfe01
        .equ tick_pending,0xfe02
        .equ stop_pending,0xfe03
        .equ restart_pending,0xfe04

        .org 0x66
nmi_handler:
        push af
        in a,(0x00)
        out (0x00),a
        cp 1
        jr nz,1f
        ld a,1
        ld (tick_pending),a
        jr nmi_done
1:      cp 2
        jr nz,1f
        ld a,1
        ld (stop_pending),a
        jr nmi_done
1:      cp 3
        jr nz,nmi_done
        ld a,1
        ld (restart_pending),a
nmi_done:
        pop af
        retn

        .org 0x100
stream_start: .word 0x0200     ; Exporter patches the first record address.

setup:
        ; $FE00 (marker) is intentionally untouched here because L2
        ; observers record every write to $FE00 as a field dispatch.
        ld hl,marker_count
        xor a
        ld b,4
1:      ld (hl),a
        inc hl
        djnz 1b
        ld hl,(stream_start)
        xor a
        out (0x00),a           ; clear any stale command
        ld a,1
        out (0x08),a           ; enable the command NMI
        out (0x0c),a           ; READY for the 68000 loader
        jp wait

wait:
        ld a,(restart_pending)
        or a
        jp nz,do_restart
        ld a,(stop_pending)
        or a
        jp nz,do_stop_mute
        ld a,(tick_pending)
        or a
        jp nz,dispatch
        halt
        jp wait                ; 10 T keeps wake-to-halt total 0 mod 4

do_restart:
        xor a
        ld (restart_pending),a
        ld (stop_pending),a
        ld (tick_pending),a
        ld hl,(stream_start)
        ld a,1
        out (0x0c),a           ; READY until the first field dispatches
        jp wait

park:
        ld a,(restart_pending)
        or a
        jp nz,do_restart
        halt
        jp park

dispatch:
        xor a
        ld (tick_pending),a
        ld a,(marker_count)
        inc a
        ld (marker_count),a
        ld (marker),a          ; marker effect completes this store
        ld a,(hl)              ; count low byte
        inc hl
        ld c,a
        ld a,(hl)              ; count high byte
        inc hl
        ld b,a
        cp 0xff
        jr nz,not_stop_record
        ld a,c
        cp 0xff
        jr nz,not_stop_record
        jp do_stop_mute        ; stop record
not_stop_record:
        ld a,b
        or c
        jr z,empty_field
        push bc                ; 11, IX holds the count; C carries ports
        pop ix                 ; 14
        .rept 7                ; marker to first OUT effect: 159 T total
        nop
        .endr
slot:
        ld c,(hl)              ; 7, target I/O port
        inc hl                 ; 6
        ld a,(hl)              ; 7, value
        inc hl                 ; 6
        out (c),a              ; 12, covers the YM2610 busy wait
        dec ix                 ; 10, 16-bit DEC sets no flags
        ld a,ixh               ; 8
        or ixl                 ; 8, so test the count explicitly
        jr nz,slot             ; 12 taken, 7 on the final slot: 76 T apart
field_footer:
        ld e,(hl)              ; 7, next record address, little-endian
        inc hl                 ; 6
        ld d,(hl)              ; 7
        inc hl                 ; 6
        ex de,hl               ; 4
        ld a,2
        out (0x0c),a           ; PLAYING
        jp wait

empty_field:
        djnz 1f                ; 13 T with B=0: keep the HALT phase mod 4
1:      jp field_footer

do_stop_mute:
        xor a
        ld (tick_pending),a
        ld (stop_pending),a
        ld hl,mutes
        ld b,18
mute_loop:
        ld a,(hl)              ; target I/O port
        inc hl
        ld c,a
        ld a,(hl)              ; value
        inc hl
        out (c),a
        ld d,12                ; far beyond the YM2610 busy wait
mute_delay:
        dec d
        jr nz,mute_delay
        djnz mute_loop
        xor a
        out (0x0c),a           ; stopped
        jp park
mutes:  .byte 0x04,0x28, 0x05,0x01   ; FM key-off, bank A register $28
        .byte 0x04,0x28, 0x05,0x02
        .byte 0x04,0x28, 0x05,0x05
        .byte 0x04,0x28, 0x05,0x06
        .byte 0x04,0x07, 0x05,0x3f   ; SSG mixer: all sources disabled
        .byte 0x04,0x08, 0x05,0x00   ; SSG channel volumes to zero
        .byte 0x04,0x09, 0x05,0x00
        .byte 0x04,0x0a, 0x05,0x00
        .byte 0x06,0x00, 0x07,0xbf   ; ADPCM-A: key off all six voices
