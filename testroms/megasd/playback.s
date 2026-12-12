| SPDX-License-Identifier: MPL-2.0
| Authored from docs/specs/md/megasd-mdplus.md, no third-party source.
.equ DATA, 0xc00000
.equ CTRL, 0xc00004
.equ R, 0xff0000
.equ STAGE, R+6
.equ SCREEN, R+0x1000
.equ KEY, 0x3f7fa
.equ CMD, 0x3f7fe
.equ RESP, 0x3f7fc
.equ SHARED, 0x3f800
.section .text
.globl reset
    .long 0x1000000,reset
    .rept 24
    .long fault
    .endr
    .long fault                   | level 2 autovector, vector 26
    .rept 37
    .long fault
    .endr
    .org 0x100,0x20
    .ascii "SEGA MEGA DRIVE "
    .org 0x110,0x20
    .ascii "(C)TOP  2026.DEC"
    .org 0x120,0x20
    .ascii "MD+ PCM PLAYBACK"
    .org 0x150,0x20
    .ascii "MD+ PCM PLAYBACK"
    .org 0x180,0x20
    .ascii "GM 00000007-00"
    .org 0x190,0x20
    .ascii "JG"
    .org 0x1a0,0x20
    .long 0,0x3ffff,0xff0000,0xffffff
    .org 0x1f0,0x20
    .ascii "JUE"
    .org 0x200,0x20
reset:
    move.w #0x2700,sr
    move.b 0xa10001,d0
    andi.b #15,d0
    beq.w tmss_ready
    move.l #0x53454741,0xa14000
tmss_ready:
    move.w #0x100,0xa11100
    move.w #0,0xa11200
    move.b #0x9f,0xc00011
    move.b #0xbf,0xc00011
    move.b #0xdf,0xc00011
    move.b #0xff,0xc00011
    lea R,a0
    move.w #2047,d0
1:
    clr.l (a0)+
    dbra d0,1b
    bsr vdp_init
    moveq #1,d0
    moveq #2,d1
    bsr cursor
    lea title,a0
    bsr text
    move.w #0x8144,CTRL
    moveq #3,d6
    move.w #0xcd54,KEY
    move.w #1,STAGE
    move.w #0x1101,d0
    bsr command
    bsr wait_end
    lea once_label,a2
    bsr stopped
    move.w #2,STAGE
    move.w #0x1202,d0
    bsr command
    moveq #3,d7
    bsr frames
    lea loop_label,a2
    bsr playing
    move.w #3,STAGE
    move.l #1,SHARED
    move.w #0x1a02,d0
    bsr command
    moveq #3,d7
    bsr frames
    lea offset_label,a2
    bsr playing
    move.w #4,STAGE
    move.l #150,SHARED
    move.l #153,SHARED+4
    move.l #151,SHARED+8
    move.w #0x1b01,d0
    bsr command
    moveq #3,d7
    bsr frames
    lea range_label,a2
    bsr playing
    move.w #5,STAGE
    move.w #0x1103,d0
    bsr command
    moveq #3,d7
    bsr frames
    lea cue_loop_label,a2
    bsr playing
    move.w #6,STAGE
    move.w #0x1204,d0
    bsr command
    bsr wait_end
    lea cue_once_label,a2
    bsr stopped
    move.w #0x1202,d0
    bsr command
    moveq #1,d7
    bsr frames
    move.w #7,STAGE
    move.w #0x1300,d0
    bsr command
    moveq #2,d7
    bsr frames
    lea pause_label,a2
    bsr stopped
    move.w #8,STAGE
    move.w #0x1400,d0
    bsr command
    moveq #2,d7
    bsr frames
    lea resume_label,a2
    bsr playing
    move.w #9,STAGE
    move.w #0x1580,d0
    bsr command
    moveq #1,d7
    bsr frames
    lea volume_label,a2
    bsr playing
    move.w #10,STAGE
    move.w #0x1500,d0
    bsr command
    moveq #1,d7
    bsr frames
    lea mute_label,a2
    bsr playing
    move.w #0x15ff,d0
    bsr command
    move.w #11,STAGE
    move.w #0x1303,d0
    bsr command
    bsr wait_end
    lea fade_label,a2
    bsr stopped
    move.w #12,STAGE
    move.w #0x1400,d0
    bsr command
    moveq #2,d7
    bsr frames
    lea fade_resume_label,a2
    bsr playing
    move.w #0x1300,d0
    bsr command
    move.w #13,STAGE
    move.l #0x4d445033,R
idle:
    bra.w idle
command:
    addq.w #1,R+8
    move.w d0,CMD
2:
    tst.b CMD
    bne.w 2b
    rts
wait_end:
    move.w #0x1600,d0
    bsr command
    tst.w RESP
    bne.w wait_end
    rts
playing:
    move.w #0x1600,d0
    bsr command
    move.w RESP,d0
    moveq #1,d1
    bra.w check
stopped:
    move.w #0x1600,d0
    bsr command
    move.w RESP,d0
    moveq #0,d1
    bra.w check
frames:
3:
    move.w CTRL,d0
    btst #3,d0
    bne.w 3b
4:
    move.w CTRL,d0
    btst #3,d0
    beq.w 4b
    dbra d7,3b
    rts
check:
    cmp.w d1,d0
    beq.w 6f
    addq.w #1,R+4
    lea fail,a3
    bra.w 7f
6:
    lea pass,a3
7:
    move.w d6,d0
    moveq #2,d1
    bsr cursor
    movea.l a2,a0
    bsr text
    move.w d6,d0
    moveq #29,d1
    bsr cursor
    movea.l a3,a0
    bsr text
    addq.w #1,d6
    rts
fault:
    move.l #0x4641494c,R
    stop #0x2700
    bra.w fault

vdp_init:
    move.w CTRL,d0
    lea registers,a0
    moveq #23,d0
1:
    move.w (a0)+,CTRL
    dbra d0,1b
    move.l #0x40000000,CTRL
    move.w #32767,d0
2:
    move.w #0,DATA
    dbra d0,2b
    move.l #0x40000010,CTRL
    move.w #0,DATA
    move.w #0,DATA
    move.l #0xc0000000,CTRL
    move.w #0x0200,DATA        | dark blue backdrop
    move.w #0x0eee,DATA        | white text
    move.w #0x000e,DATA        | red crosshair / trail
    move.l #0x40200000,CTRL    | tile zero remains transparent
    lea font_tiles,a0
    move.w #(font_tiles_end-font_tiles)/4-1,d0
3:
    move.l (a0)+,DATA
    dbra d0,3b
    rts
registers:
    .word 0x8004,0x8104,0x8230,0x833c,0x8407,0x8578,0x8600,0x8700
    .word 0x8800,0x8900,0x8aff,0x8b08,0x8c81,0x8d3f,0x8e00,0x8f02
    .word 0x9001,0x9100,0x9200,0x9300,0x9400,0x9500,0x9600,0x9700

| Cursor d0=row, d1=column, plane A at $C000, 64 cells per row.
cursor:
    lsl.w #7,d0
    add.w d1,d1
    add.w d1,d0
    lea SCREEN,a1
    adda.w d0,a1
    ori.w #0x4000,d0
    move.w d0,CTRL
    move.w #3,CTRL
    rts
text:
    moveq #0,d0
    move.b (a0)+,d0
    beq.w 1f
    subi.w #31,d0
    move.w d0,(a1)+
    move.w d0,DATA
    bra.w text
1:
    rts
title: .asciz "MD+ PCM PLAYBACK"
pass: .asciz "PASS"
fail: .asciz "FAIL"
once_label: .asciz "ONE-SHOT END"
loop_label: .asciz "TRACK LOOP"
offset_label: .asciz "SECTOR OFFSET"
range_label: .asciz "SECTOR RANGE"
cue_loop_label: .asciz "CUE FORCE LOOP"
cue_once_label: .asciz "CUE FORCE ONCE"
pause_label: .asciz "PAUSE"
resume_label: .asciz "RESUME"
volume_label: .asciz "HALF VOLUME"
mute_label: .asciz "MUTE"
fade_label: .asciz "FADE TO PAUSE"
fade_resume_label: .asciz "FADE RESUME"
.balign 2
.include "font.inc"
.org 0x3f7f6,0xff
.word 0x6a35,0x9c72
.org 0x40000,0xff
