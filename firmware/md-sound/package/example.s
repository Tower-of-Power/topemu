| SPDX-License-Identifier: 0BSD
        .include "topsound.inc"
        .text
        .global boot
        .long 0xfffff0,boot
        .rept 62
        .long sleep
        .endr
        .ascii "SEGA MEGA DRIVE "
        .org 0x1f0,0x20
        .byte TOPSOUND_REGION
        .org 0x200,0x20
boot:
        move.w  #0x2700,%sr
        move.b  0xa10001,%d0
        andi.b  #15,%d0
        beq.s   unlocked
        move.l  #0x53454741,0xa14000
unlocked:
        move.w  #0x8134,0xc00004 | MD mode, forced blank, VBlank enabled
        jsr     topsound_init
        jsr     topsound_status
        tst.l   %d0
        bne.s   sleep
        pea     song
        jsr     topsound_load_song
        addq.l  #4,%sp
        tst.l   %d0
        bne.s   sleep
        jsr     topsound_status
        cmpi.l  #TOPSOUND_READY,%d0
        bne.s   sleep
        jsr     topsound_play
        tst.l   %d0
        bne.s   sleep
        jsr     topsound_status
        cmpi.l  #TOPSOUND_PLAYING,%d0
        bne.s   sleep
        move.b  #1,0xff0000
sleep:
        stop    #0x2700
        bra.s   sleep

        .section .song,"a"
song:
        .incbin "song.bin"
