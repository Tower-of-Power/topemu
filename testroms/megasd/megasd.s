| SPDX-License-Identifier: MPL-2.0
| Authored from docs/specs/md/megasd-mdplus.md, no third-party source.
.equ DATA, 0xc00000
.equ CTRL, 0xc00004
.equ R, 0xff0000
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
    .ascii "MEGASD MD+ TEST"
    .org 0x150,0x20
    .ascii "MEGASD MD+ TEST"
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
    beq.w 1f
    move.l #0x53454741,0xa14000
1:
    move.w #0x100,0xa11100
    move.w #0,0xa11200
    lea R,a0
    move.w #2047,d0
2:
    clr.l (a0)+
    dbra d0,2b
    bsr vdp_init
    moveq #1,d0
    moveq #2,d1
    bsr cursor
    lea title,a0
    bsr text
    moveq #3,d6
    | Closed window must return authored ROM marker.
    lea passthrough,a2
    move.w 0x3f7f6,d0
    move.w #0x6a35,d1
    bsr check
    move.b #0xcd,KEY
    move.b #0x54,KEY+1
    lea byte_unlock,a2
    move.w 0x3f7f6,d0
    move.w #0x6a35,d1
    bsr check
    move.w #0xcd54,KEY
    lea word_unlock,a2
    move.w 0x3f7f6,d0
    move.w #0x4241,d1
    bsr check
    lea second_id,a2
    move.w 0x3f7f8,d0
    move.w #0x5445,d1
    bsr check
    move.w #0,KEY
    lea close_test,a2
    move.w 0x3f7f6,d0
    move.w #0x6a35,d1
    bsr check
    move.w #0xcd54,KEY
    lea reopen,a2
    move.w 0x3f7f6,d0
    move.w #0x4241,d1
    bsr check
    | Fill all 2 KiB. Preserve across close/reopen and all audio commands.
    lea SHARED,a0
    move.w #1023,d0
3:
    move.w #0x5aa5,(a0)+
    dbra d0,3b
    move.w #0,KEY
    move.w #0xcd54,KEY
    move.w #0x1000,d0
    bsr command
    lea version_name,a2
    move.w SHARED,d0
    move.w #0x4d45,d1
    bsr check
    lea version_number,a2
    move.w SHARED+6,d0
    move.w #0x0104,d1
    bsr check
    move.w #0x1101,d0
    bsr command
    move.w #0x1600,d0
    bsr command
    lea once_test,a2
    move.w RESP,d0
    moveq #1,d1
    bsr check
    move.w #0x1201,d0
    bsr command
    move.w #0x1300,d0
    bsr command
    move.w #0x1600,d0
    bsr command
    lea pause_test,a2
    move.w RESP,d0
    moveq #0,d1
    bsr check
    move.w #0x1400,d0
    bsr command
    move.w #0x155a,d0
    bsr command
    move.w #0x1600,d0
    bsr command
    lea ready_playing,a2
    move.w CMD,d0
    andi.w #0xff00,d0
    or.w RESP,d0
    moveq #1,d1
    bsr check
    move.w #0x1396,d0
    bsr command
    move.l #12,SHARED
    move.w #0x1a01,d0
    bsr command
    move.l #150,SHARED
    move.l #240,SHARED+4
    move.l #160,SHARED+8
    move.w #0x1b01,d0
    bsr command
    | Check every byte after the version/parameter block.
    lea SHARED+16,a0
    move.w #1015,d2
    moveq #0,d0
4:
    move.w (a0)+,d1
    eori.w #0x5aa5,d1
    or.w d1,d0
    dbra d2,4b
    lea shared_test,a2
    moveq #0,d1
    bsr check
    move.w #0x1600,d0
    bsr command
    lea range_test,a2
    move.w RESP,d0
    moveq #1,d1
    bsr check
    move.w #0x8144,CTRL
    move.l #0x4d445032,R       | MDP2: results and screen are complete
idle:
    bra.w idle

| A command log in RAM, not an emulator-only port. Poll only the documented
| high-byte ready predicate; do not assume a particular busy value/duration.
command:
    lea R+0x100,a0
    move.w R+8,d1
    add.w d1,d1
    move.w d0,0(a0,d1.w)
    addq.w #1,R+8
    move.w d0,CMD
5:
    tst.b CMD
    bne.w 5b
    rts

| Each row prints a label and PASS/FAIL and logs the mismatch count.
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
title: .asciz "MEGASD MD+ P2 DIAGNOSTIC"
pass: .asciz "PASS"
fail: .asciz "FAIL"
passthrough: .asciz "CLOSED ROM"
byte_unlock: .asciz "BYTE UNLOCK REFUSED"
word_unlock: .asciz "WORD UNLOCK"
second_id: .asciz "SECOND ID"
close_test: .asciz "CLOSE"
reopen: .asciz "REOPEN"
version_name: .asciz "VERSION NAME"
version_number: .asciz "VERSION 1.04"
once_test: .asciz "PLAY ONCE"
pause_test: .asciz "PAUSE STATUS"
ready_playing: .asciz "READY IS STILL PLAYING"
shared_test: .asciz "SHARED PRESERVED"
range_test: .asciz "RANGE PLAYING"
.balign 2
.include "font.inc"
.org 0x3f7f6,0xff
.word 0x6a35,0x9c72
.org 0x40000,0xff
