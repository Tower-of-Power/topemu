| SPDX-License-Identifier: 0BSD
| TopSound 68000 routines. The public entry points use the m68k C ABI.
        .include "topsound.inc"
        .text

        .equ BUSREQ,0xa11100
        .equ RESET,0xa11200
        .equ ZRAM,0xa00000
        .equ STATE,ZRAM+0x1ff2
        .equ PSG,0xc00011

        .global topsound_init,topsound_load_song,topsound_play
        .global topsound_stop,topsound_status

topsound_init:
        bsr.w   topsound_stop
        clr.b   STATE
        rts

topsound_load_song:
        movea.l 4(%sp),%a0
        cmpa.l  #TOPSOUND_SONG_ADDRESS,%a0
        bne.s   invalid
        cmpi.l  #0x54530100+TOPSOUND_DRIVER_DAC,(%a0) | "TS", ABI 1, mode
        bne.s   invalid
        bsr.w   topsound_stop
        lea     driver(%pc),%a0
        lea     ZRAM,%a1
        move.w  #driver_end-driver-1,%d0
1:      move.b  (%a0)+,(%a1)+
        dbra    %d0,1b
        move.b  #TOPSOUND_READY,STATE
        moveq   #0,%d0
        rts

topsound_play:
        bsr.w   claim
        cmpi.b  #TOPSOUND_PLAYING,STATE
        beq.s   playing
        cmpi.b  #TOPSOUND_READY,STATE
        bne.s   invalid
        bsr.w   mute_psg
        move.b  #TOPSOUND_PLAYING,STATE
        move.w  #0,RESET
        move.w  #0,BUSREQ
        move.w  #0x100,RESET
        moveq   #0,%d0
        rts
playing:
        move.w  #0,BUSREQ
invalid:
        moveq   #-1,%d0
        rts

topsound_stop:
        bsr.w   claim
        tst.b   STATE
        beq.s   2f
        move.b  #TOPSOUND_READY,STATE
2:      bsr.w   mute_psg
        | RESET resets the YM2612 as well as the Z80. Keep BUSREQ granted
        | while stopped so the CPU stays at reset until play releases it.
        move.w  #0,RESET
        nop
        nop
        move.w  #0x100,RESET
        rts

topsound_status:
        bsr.w   claim
        moveq   #0,%d0
        move.b  STATE,%d0
        cmpi.b  #TOPSOUND_PLAYING,%d0
        bne.s   3f
        move.w  #0,BUSREQ
3:      rts

claim:
        move.w  #0x100,BUSREQ
        move.w  #0x100,RESET
4:      btst    #0,BUSREQ
        bne.s   4b
        rts

mute_psg:
        move.b  #0x9f,PSG
        move.b  #0xbf,PSG
        move.b  #0xdf,PSG
        move.b  #0xff,PSG
        rts

driver:
        .incbin "driver.bin"
driver_end:
