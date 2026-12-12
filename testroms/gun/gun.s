| SPDX-License-Identifier: MPL-2.0
| Authored diagnostic, implemented only from this project's specs.
| See README.md for confidence, protocol choices and the debugger RAM ABI.
.equ DATA,       0xc00000
.equ CTRL,       0xc00004
.equ HV,         0xc00008
.equ PORT,       0xa10005
.equ DIR,        0xa1000b
.equ R,          0xff0000
.equ FRAME,      R+4
.equ SHOTS,      R+8
.equ RELOADS,    R+12
.equ EVENTFRAME, R+16
.equ HV1,        R+20
.equ HV2,        R+22
.equ X,          R+24
.equ Y,          R+26
.equ MODE,       R+28
.equ M3,         R+29
.equ PULSE,      R+30
.equ BUTTONS,    R+31
.equ PREV,       R+32
.equ PADPREV,    R+33
.equ RAW_HI,     R+34
.equ RAW_LO,     R+35
.equ RAW_KEYS,   R+36
.equ EVENT,      R+37
.equ HITS,       R+38
.equ HEAD,       R+39
.equ IRQ_FLAG,   R+40
.equ IRQ_HV1,    R+42
.equ IRQ_HV2,    R+44
.equ MANUAL,     R+46
.equ TRAIL,      R+64
.equ LASTX,      R+96
.equ LASTY,      R+98
.equ EVENTX,     R+100
.equ EVENTY,     R+102
.equ LIVE,       R+104
.equ PAINTED,    R+108
.equ SCREEN,     R+0x1000
.equ BIG,        60
.equ CROSS,      296
.equ DOT,        297

.section .text
.globl reset
    .long 0x1000000,reset
    .rept 24
    .long fault
    .endr
    .long gun_irq                 | level 2 autovector, vector 26
    .rept 37
    .long fault
    .endr
    .org 0x100,0x20
    .ascii "SEGA MEGA DRIVE "
    .org 0x110,0x20
    .ascii "(C)TOP  2026.DEC"
    .org 0x120,0x20
    .ascii "LIGHT GUN TEST"
    .org 0x150,0x20
    .ascii "LIGHT GUN TEST"
    .org 0x180,0x20
    .ascii "GM 00000006-00"
    .org 0x190,0x20
    .ascii "JG"
    .org 0x1a0,0x20
    .long 0,0x7fff,0xff0000,0xffffff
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
    move.w #0x100,0xa11100       | park Z80, no audio program
    move.w #0,0xa11200
    move.b #0x9f,0xc00011
    move.b #0xbf,0xc00011
    move.b #0xdf,0xc00011
    move.b #0xff,0xc00011
    lea R,a0
    move.w #127,d0
2:
    clr.l (a0)+
    dbra d0,2b
    lea SCREEN,a0
    move.w #1023,d0
5:
    clr.l (a0)+
    dbra d0,5b
    move.b #1,M3
    move.b #1,MANUAL          | default Menacer is a fallback, not an ID
    bsr vdp_init
    move.b #0x40,0xa10009
    move.b #0x40,0xa10003
    bsr raw_probe
    | Released Justifier signature. Otherwise default Menacer; Start overrides.
    move.b RAW_HI,d0
    andi.b #0x7f,d0
    cmpi.b #0x70,d0
    bne.w 3f
    move.b RAW_LO,d0
    andi.b #0x7c,d0
    cmpi.b #0x30,d0
    bne.w 3f
    move.b #1,MODE
    clr.b MANUAL
3:
    bsr static_text
    move.w #0x8144,CTRL        | H40 / V28 in both NTSC and PAL
    move.l #0x47554e31,R       | GUN1, ABI version 1
    bsr arm
    move.w #0x2000,sr
main:
    move.w CTRL,d0
    btst #3,d0
    bne.w main
wait_blank:
    move.w CTRL,d0
    btst #3,d0
    beq.w wait_blank
    move.w #0x2700,sr
    addq.l #1,FRAME
    move.b IRQ_FLAG,PULSE
    tst.b IRQ_FLAG
    beq.w 4f
    move.w IRQ_HV1,HV1
    move.w IRQ_HV2,HV2
4:
    clr.b IRQ_FLAG
    bsr raw_probe
    bsr poll_buttons
    bsr events
    bsr pad_controls
    bsr arm
    clr.b IRQ_FLAG            | exclude our own blanking-time direction changes
    move.w #0x2000,sr
    bsr dynamic_text
    bsr sprites
    bra main

| An IRQ is evidence of a TH/HL pulse, even if M3 is disabled. Read twice.
| No VDP control/data accesses here: an interrupted text write stays intact.
gun_irq:
    move.w HV,IRQ_HV1
    move.w HV,IRQ_HV2
    move.b #1,IRQ_FLAG
    rte
fault:
    stop #0x2700
    bra.w fault

| Raw ID phases with /HL gated off. These are not optical TH samples.
raw_probe:
    move.b #0x40,DIR
    move.b #0x40,PORT
    nop
    nop
    move.b PORT,RAW_HI
    move.b #0,PORT
    nop
    nop
    move.b PORT,RAW_LO
    move.b #0x40,PORT
    rts

poll_buttons:
    clr.b BUTTONS
    move.b PORT,RAW_KEYS
    cmpi.b #3,MODE
    beq.w 9f
    move.b #0xb0,DIR          | /HL enabled, TR and TL outputs, TH input
    tst.b MODE
    bne.w just_buttons
    | Menacer long command. Duration is diagnostic policy, NOT calibrated.
    move.b #0x30,PORT
    move.b #0x10,PORT
    .rept 32
    nop
    .endr
    move.b #0x30,PORT
    move.b PORT,RAW_KEYS
    move.b RAW_KEYS,d0
    andi.b #15,d0
    move.b d0,BUTTONS         | native Menacer B,A/trigger,C,Start bits
    rts
just_buttons:
    moveq #0,d0
    cmpi.b #2,MODE
    bne.w 1f
    moveq #0x20,d0
1:
    move.b d0,PORT
    nop
    nop
    move.b PORT,RAW_KEYS
    move.b RAW_KEYS,d0
    not.b d0
    andi.b #3,d0
    move.b d0,BUTTONS         | native Justifier trigger,Start bits
9:
    rts

arm:
    move.w #0x8004,CTRL
    tst.b M3
    beq.w 1f
    move.w #0x8006,CTRL
1:
    cmpi.b #3,MODE
    beq.w raw_arm
    move.b #0xb0,DIR
    tst.b MODE
    bne.w just_arm
    | Menacer short reset: TL=0 on the falling TR edge, then release TR.
    move.b #0x20,PORT
    move.b #0,PORT
    .rept 4
    nop
    .endr
    move.b #0x20,PORT
    rts
just_arm:
    moveq #0,d0
    cmpi.b #2,MODE
    bne.w 2f
    moveq #0x20,d0
2:
    move.b d0,d1
    ori.b #0x10,d1
    move.b d1,PORT
    nop
    nop
    move.b d0,PORT
    rts
raw_arm:
    move.b #0x80,DIR          | passive inputs, no invented gun protocol
    rts

events:
    | Derive the approximate active coordinates; raw HV stays visible.
    tst.b PULSE
    beq.w 1f
    moveq #0,d0
    move.b HV1+1,d0
    add.w d0,d0
    subi.w #0x1a,d0
    move.w d0,X
    moveq #0,d0
    move.b HV1,d0
    move.w d0,Y
1:
    move.b BUTTONS,d0
    move.b PREV,d1
    not.b d1
    and.b d0,d1               | rising button edges, held trigger counts once
    move.b d0,PREV
    cmpi.b #3,MODE
    beq done_events
    tst.b MODE
    beq.w men_edges
    btst #1,d1
    beq.w 2f
    bsr start_event
2:
    btst #0,d1
    beq done_events
    bra.w trigger_event
men_edges:
    btst #3,d1
    beq.w 3f
    bsr start_event
3:
    btst #1,d1
    beq done_events
trigger_event:
    move.l FRAME,EVENTFRAME
    tst.b PULSE
    beq.w reload_event
    addq.l #1,SHOTS
    move.b #1,EVENT
    move.w X,EVENTX
    move.w Y,EVENTY
    move.w X,LASTX
    move.w Y,LASTY
    moveq #0,d0
    move.b HEAD,d0
    lsl.w #2,d0
    lea TRAIL,a0
    move.w X,(a0,d0.w)
    move.w Y,2(a0,d0.w)
    addq.b #1,HEAD
    andi.b #7,HEAD
    cmpi.b #8,HITS
    bhs.w done_events
    addq.b #1,HITS
    rts
reload_event:
    addq.l #1,RELOADS
    move.b #2,EVENT
    rts
start_event:
    move.l FRAME,EVENTFRAME
    move.b #3,EVENT
 done_events:
    rts

pad_controls:
    move.b #0,0xa10003
    nop
    nop
    move.b 0xa10003,d0
    not.b d0
    andi.b #0x30,d0
    move.b PADPREV,d1
    move.b d0,PADPREV
    not.b d1
    and.b d0,d1
    move.b #0x40,0xa10003
    btst #5,d1
    beq.w 1f
    addq.b #1,MODE
    andi.b #3,MODE
    move.b #1,MANUAL
    clr.b PREV
    clr.b PULSE
    clr.b BUTTONS
1:
    btst #4,d1
    beq.w 2f
    eori.b #1,M3
    clr.b PULSE
2:
    rts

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
hex4:
    move.w d0,d2
    moveq #3,d3
hex_loop:
    rol.w #4,d2
    move.w d2,d0
    andi.w #15,d0
    addi.w #17,d0             | tile for ASCII '0'
    cmpi.w #26,d0
    bls.w 2f
    addq.w #7,d0
2:
    move.w d0,(a1)+
    move.w d0,DATA
    dbra d3,hex_loop
    rts
hex8:
    move.l d0,d2
    moveq #7,d3
1:
    rol.l #4,d2
    move.w d2,d0
    andi.w #15,d0
    addi.w #17,d0
    cmpi.w #26,d0
    bls.w 2f
    addq.w #7,d0
2:
    move.w d0,(a1)+
    move.w d0,DATA
    dbra d3,1b
    rts
hex2:
    move.w d0,d2
    lsl.w #8,d2
    moveq #1,d3
    bra.w hex_loop
bit:
    andi.w #1,d0
    addi.w #17,d0
    move.w d0,(a1)+
    move.w d0,DATA
    rts

.macro label row,col,name
    moveq #\row,d0
    moveq #\col,d1
    bsr cursor
    lea \name,a0
    bsr text
.endm
.macro number row,col,addr
    moveq #\row,d0
    moveq #\col,d1
    bsr cursor
    move.w \addr,d0
    bsr hex4
.endm
static_text:
    label 1,10,title
    label 3,2,help
    label 7,2,raw_label
    label 8,2,pin_label
    label 10,2,button_label
    label 12,2,hv_label
    label 13,2,hv_samples
    label 15,2,shot_label
    label 15,22,reload_label
    label 19,2,xy_label
    label 21,2,no_event
    label 22,2,frame_label
    label 24,2,trail_label
    label 25,2,unknown_label
    label 26,2,hex_label
    rts

dynamic_text:
    label 5,2,mode_label
    moveq #0,d0
    move.b MODE,d0
    lsl.w #5,d0
    lea modes,a0
    adda.w d0,a0
    bsr text
    label 5,34,auto_label
    tst.b MANUAL
    beq.w 10f
    label 5,34,manual_label
10:
    moveq #7,d0
    moveq #13,d1
    bsr cursor
    moveq #0,d0
    move.b RAW_HI,d0
    bsr hex2
    moveq #7,d0
    moveq #21,d1
    bsr cursor
    moveq #0,d0
    move.b RAW_LO,d0
    bsr hex2
    moveq #7,d0
    moveq #32,d1
    bsr cursor
    moveq #0,d0
    move.b RAW_KEYS,d0
    bsr hex2
    lea pin_columns,a2
    moveq #6,d5
    move.b RAW_KEYS,d4
1:
    moveq #9,d0
    moveq #0,d1
    move.b (a2)+,d1
    bsr cursor
    move.b d4,d0
    lsr.b d5,d0
    bsr bit
    dbra d5,1b
    lea button_columns,a2
    lea men_shifts,a3
    tst.b MODE
    beq.w 2f
    lea just_shifts,a3
    cmpi.b #3,MODE
    bne.w 2f
    lea raw_shifts,a3
2:
    moveq #4,d5
    move.b BUTTONS,d4
3:
    moveq #10,d0
    moveq #0,d1
    move.b (a2)+,d1
    bsr cursor
    move.b (a3)+,d6
    bmi.w 4f
    move.b d4,d0
    lsr.b d6,d0
    bsr bit
    bra.w 5f
4:
    move.w #14,(a1)+
    move.w #14,DATA
5:
    dbra d5,3b
    moveq #12,d0
    moveq #5,d1
    bsr cursor
    move.b M3,d0
    bsr bit
    moveq #12,d0
    moveq #14,d1
    bsr cursor
    move.b PULSE,d0
    bsr bit
    moveq #12,d0
    moveq #19,d1
    bsr cursor
    moveq #0,d0
    move.b HV1+1,d0
    bsr hex2
    moveq #12,d0
    moveq #25,d1
    bsr cursor
    moveq #0,d0
    move.b HV1,d0
    bsr hex2
    number 13,6,HV1
    number 13,16,HV2
    number 19,9,X
    number 19,20,Y
    moveq #22,d0
    moveq #9,d1
    bsr cursor
    move.l FRAME,d0
    bsr hex8
    moveq #22,d0
    moveq #27,d1
    bsr cursor
    move.l EVENTFRAME,d0
    bsr hex8
    move.l EVENTFRAME,d0
    cmp.l PAINTED,d0
    beq.w 8f
    move.l d0,PAINTED
    label 21,2,empty_event
    moveq #21,d0
    moveq #2,d1
    bsr cursor
    lea no_event,a0
    cmpi.b #1,EVENT
    bne.w 5f
    lea shot_event,a0
    bsr text
    move.w EVENTX,d0
    bsr hex4
    move.w #13,(a1)+
    move.w #13,DATA
    move.w EVENTY,d0
    bsr hex4
    bra.w 8f
5:
    cmpi.b #2,EVENT
    bne.w 6f
    lea reload_event_text,a0
6:
    cmpi.b #3,EVENT
    bne.w 7f
    lea start_event_text,a0
7:
    bsr text
8:
    move.w HV,LIVE
    number 13,31,LIVE
    moveq #16,d6
    moveq #2,d7
    move.l SHOTS,d4
    bsr big_hex
    moveq #16,d6
    moveq #22,d7
    move.l RELOADS,d4
    bsr big_hex
    rts

| Eight large hex digits (16x16), d4=value, d6=row, d7=column.
big_hex:
    moveq #7,d5
1:
    rol.l #4,d4
    move.w d4,d0
    andi.w #15,d0
    addi.w #16,d0             | ASCII 0 relative to space
    cmpi.w #25,d0
    bls.w 2f
    addq.w #7,d0
2:
    lsl.w #2,d0
    addi.w #BIG,d0
    move.w d0,-(sp)
    move.w d6,d0
    move.w d7,d1
    bsr cursor
    move.w (sp),d0
    move.w d0,(a1)+
    move.w d0,DATA
    addq.w #1,d0
    move.w d0,(a1)+
    move.w d0,DATA
    move.w d6,d0
    addq.w #1,d0
    move.w d7,d1
    bsr cursor
    move.w (sp)+,d0
    addq.w #2,d0
    move.w d0,(a1)+
    move.w d0,DATA
    addq.w #1,d0
    move.w d0,(a1)+
    move.w d0,DATA
    addq.w #2,d7
    dbra d5,1b
    rts

sprites:
    move.l #0x70000003,CTRL    | SAT at $F000
    lea TRAIL,a0
    moveq #0,d4
    move.b HITS,d4
    beq.w 4f
    subq.w #1,d4
    moveq #0,d5
1:
    move.w 2(a0),d0
    addi.w #125,d0
    move.w d0,DATA
    addq.w #1,d5
    move.w d5,DATA            | 1x1 tile, next sprite
    move.w #DOT+0x8000,DATA
    move.w (a0),d0
    addi.w #125,d0
    move.w d0,DATA
    addq.l #4,a0
    dbra d4,1b
    move.w LASTY,d0
    addi.w #125,d0
    move.w d0,DATA
    move.w #0,DATA               | final sprite
    move.w #CROSS+0x8000,DATA
    move.w LASTX,d0
    addi.w #125,d0
    move.w d0,DATA
    rts
4:
    move.l #0,DATA
    move.l #0,DATA
    rts

title:             .asciz "LIGHT GUN TEST"
help:              .asciz "PAD1  START MODE   A LATCH M3"
auto_label:        .asciz "AUTO"
manual_label:      .asciz "MAN "
mode_label:        .asciz "MODE  "
raw_label:         .asciz "PORT 2 TH1     TH0     DATA "
pin_label:         .asciz "TH   TR   TL   D3   D2   D1   D0"
button_label:      .asciz "TRG   A   B   C   START"
hv_label:          .asciz "M3    PULSE    H     V"
hv_samples:        .asciz "HV1       HV2       NOW  "
shot_label:        .asciz "SHOTS"
reload_label:      .asciz "RELOADS"
xy_label:          .asciz "AIM  X         Y"
frame_label:       .asciz "FRAME            EVENT "
trail_label:       .asciz "LAST 8 SHOTS TRAIL"
unknown_label:     .asciz "UNCALIBRATED HV   U0014"
hex_label:         .asciz "HEXADECIMAL VALUES"
empty_event:       .asciz "                                    "
no_event:          .asciz "WAITING FOR SHOT"
shot_event:        .asciz "SHOT AT "
reload_event_text: .asciz "OFF SCREEN    RELOAD"
start_event_text:  .asciz "START"
pin_columns:       .byte 2,7,12,17,22,27,32
button_columns:    .byte 6,10,14,18,26
men_shifts:        .byte 1,1,0,2,3
just_shifts:       .byte 0,-1,-1,-1,1
raw_shifts:        .byte -1,-1,-1,-1,-1
.balign 32,0
modes:
    .asciz "MENACER                 "
    .balign 32,0
    .asciz "JUSTIFIER BLUE          "
    .balign 32,0
    .asciz "JUSTIFIER PINK          "
    .balign 32,0
    .asciz "RAW    NO PROTOCOL      "
    .balign 2
.include "font.inc"
.org 0x8000
