| SPDX-License-Identifier: MPL-2.0
| Original authored hardware experiment. No expected result is a pass/fail.
| Hardware basis and exact timing/observation limits: README.md.
.equ DATA, 0xc00000
.equ CTRL, 0xc00004
.equ HV, 0xc00008
.equ DEBUG, 0xc0001c
.equ R, 0xff0000
.equ FRAME, R+4
.equ STAGE, R+8
.equ TEST, R+10
.equ VARIANT, R+12
.equ AGE, R+14
.equ VERSION, R+16
.equ FPS, R+18
.equ DONE, R+20
.equ MODE, R+22
.equ DEBUGVAL, R+24
.equ ORIGIN, R+26
.equ PAGE, R+28
.equ VFLAG, R+30
.equ PADPREV, R+32
.equ LIMIT, R+34
.equ INDEX, 320
.equ SOLID, 576
.equ STRIPE, 577
.equ GRID, 578
.equ RED, 579
.equ GREEN, 580
.equ BLUE, 581
.equ BIG, 60

.section .text
.globl reset
    .long 0x1000000,reset
    .rept 26
    .long fault
    .endr
    .long hint                    | vector 28, level 4
    .long fault
    .long vint                    | vector 30, level 6
    .rept 33
    .long fault
    .endr
    .org 0x100,0x20
    .ascii "SEGA MEGA DRIVE "
    .org 0x110,0x20
    .ascii "(C)TOP  2026.DEC"
    .org 0x120,0x20
    .ascii "TOWER OF POWER VDP DIAGNOSTIC"
    .org 0x150,0x20
    .ascii "TOWER OF POWER VDP DIAGNOSTIC"
    .org 0x180,0x20
    .ascii "GM 00000007-00"
    .org 0x190,0x20
    .ascii "J"
    .org 0x1a0,0x20
    .long 0,0x1ffff,0xff0000,0xffffff
    .org 0x1f0,0x20
    .ascii "JUE"
    .org 0x200,0x20
reset:
    move.w #0x2700,sr
    moveq #0,d0
    move.b 0xa10001,d0
    move.w d0,d7
    andi.b #15,d0
    beq.w 1f
    move.l #0x53454741,0xa14000
1:
    move.w #0x100,0xa11100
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
    move.w d7,VERSION
    move.w #60,FPS
    btst #6,d7
    beq.w 3f
    move.w #50,FPS
3:
    move.b #0x40,0xa10009
    move.b #0x40,0xa10003
    bsr vdp_init
    move.w #0,0xc00018         | explicitly select debug register zero
    move.l #0x48574431,R          | HWD1 ABI
    bsr setup_stage
main:
    move.w #0x2300,sr
1:
    stop #0x2300
    tst.b VFLAG
    beq.w 1b
    move.w #0x2700,sr
    clr.b VFLAG
    addq.l #1,FRAME
    bsr pad_start
    tst.w DONE
    bne.w 5f
    addq.w #1,AGE
    tst.b d0
    bne.w next_stage
    moveq #0,d0                | DIVU needs a zero-extended frame age
    move.w AGE,d0
    cmp.w LIMIT,d0
    bhs.w next_stage
    cmpi.w #5,MODE
    bne.w 5f
    | Four three-second scroll views; low/high index bytes alternate inside.
    moveq #0,d0                | DIVU needs a zero-extended frame age
    move.w AGE,d0
    move.w FPS,d1
    mulu.w #3,d1
    divu.w d1,d0
    andi.w #3,d0
    cmp.w ORIGIN,d0
    bne.w 4f
    moveq #0,d0                | DIVU needs a zero-extended frame age
    move.w AGE,d0
    divu.w FPS,d0
    andi.w #1,d0
    cmp.w PAGE,d0
    beq.w 5f
4:
    bsr plane_view
5:
    bsr counter
    move.w #0x8014,CTRL
    bra.w main
next_stage:
    addq.w #1,STAGE
    bsr setup_stage
    bra.w main
vint:
    move.b #1,VFLAG
    rte
fault:
    stop #0x2700
    bra.w fault

| Start one timed sweep on HINT V=56, then poll HV for every test line.
| Mask HINT during the sweep; servicing 128 separate IRQ prologues would
| consume the short HBlank and shift the anchor. VINT remains enabled.
hint:
    movem.l d0-d3,-(sp)
    moveq #0,d0
    move.b HV,d0
    cmpi.w #6,MODE
    beq.w debug_band
    cmpi.w #1,MODE
    blo.w hint_end
    cmpi.w #4,MODE
    bhi.w hint_end
    cmpi.w #56,d0
    bne.w hint_end
    move.w #0x8004,CTRL
    move.w #0x8124,d3
    move.w #0x8164,d2
    cmpi.w #1,MODE
    beq.w sweep_prepare
    move.w #0x8164,d3
    move.w #0x8124,d2
    cmpi.w #2,MODE
    beq.w sweep_prepare
    move.w #0x8c00,d3
    move.w #0x8c81,d2
    cmpi.w #3,MODE
    beq.w sweep_prepare
    move.w #0x8c81,d3
    move.w #0x8c00,d2
sweep_prepare:
    cmpi.b #64,HV
    bne.w sweep_prepare
    moveq #0,d0
sweep_line:
    move.w d0,d1
    lsr.w #3,d1                 | 16 steps, eight raster lines per step
sweep_right:
    cmpi.b #0xa0,HV+1
    blo.w sweep_right
    move.w d3,CTRL              | initialise near the preceding right edge
sweep_anchor:
    tst.b HV+1
    bmi.w sweep_anchor         | negative H region -> zero after wrap
    | NOP 4 + NOP 4 + DBRA 10 clocks (last DBRA 14).
    | (step+1)*18+4 clocks, excluding polling exit and the port write.
sweep_delay:
    nop
    nop
    dbra d1,sweep_delay
    move.w d2,CTRL
    addq.w #1,d0
    cmpi.w #128,d0
    blo.w sweep_line
sweep_finish:
    cmpi.b #0xa0,HV+1
    blo.w sweep_finish
    move.w #0x8164,CTRL
    move.w #0x8c81,CTRL
    bra.w hint_end
debug_band:
    cmpi.w #64,d0
    bne.w 1f
    move.w DEBUGVAL,DEBUG
    bra.w hint_end
1:
    cmpi.w #192,d0
    bne.w hint_end
    move.w #0,DEBUG
hint_end:
    movem.l (sp)+,d0-d3
    rte

pad_start:
    move.b #0,0xa10003
    nop
    nop
    move.b 0xa10003,d0
    move.b #0x40,0xa10003
    not.b d0
    andi.b #0x20,d0
    move.b PADPREV,d1
    move.b d0,PADPREV
    not.b d1
    and.b d1,d0
    rts

vdp_init:
    move.w CTRL,d0
    lea registers,a0
    moveq #23,d0
1:
    move.w (a0)+,CTRL
    dbra d0,1b
    | VRAM, VSRAM and CRAM power-on contents are unknown; initialise all.
    move.l #0x40000000,CTRL
    move.w #16383,d0
2:
    move.l #0,DATA
    dbra d0,2b
    move.l #0x40000010,CTRL
    moveq #19,d0
3:
    move.l #0,DATA
    dbra d0,3b
    bsr palette
    move.l #0x40200000,CTRL
    lea font_tiles,a0
    move.w #(font_tiles_end-font_tiles)/4-1,d0
4:
    move.l (a0)+,DATA
    dbra d0,4b
    move.l #0x68000000,CTRL      | INDEX*32 = $2800
    lea index_tiles,a0
    move.w #(index_tiles_end-index_tiles)/4-1,d0
5:
    move.l (a0)+,DATA
    dbra d0,5b
    move.l #0x48000001,CTRL      | SOLID*32 = $4800
    lea patterns,a0
    moveq #(patterns_end-patterns)/4-1,d0
6:
    move.l (a0)+,DATA
    dbra d0,6b
    rts
registers:
    .word 0x8004,0x8104,0x8230,0x832c,0x8404,0x8578,0x8600,0x8700
    .word 0x8800,0x8900,0x8a00,0x8b00,0x8c81,0x8d3e,0x8e00,0x8f02
    .word 0x9001,0x9100,0x9208,0x9300,0x9400,0x9500,0x9600,0x9700
palette:
    move.l #0xc0000000,CTRL
    moveq #63,d0
1:
    move.w #0,DATA
    dbra d0,1b
    move.l #0xc0000000,CTRL
    lea colors,a0
    moveq #7,d0
2:
    move.w (a0)+,DATA
    dbra d0,2b
    rts
colors:
    .word 0x000,0xeee,0x00e,0x0e0,0xe00,0x0ee,0xee0,0xe0e

| Set a VRAM byte address d0 (all map addresses are >= $8000).
address:
    move.w d0,d1
    andi.w #0x3fff,d0
    ori.w #0x4000,d0
    lsr.w #8,d1
    lsr.w #6,d1
    move.w d0,CTRL
    move.w d1,CTRL
    rts
| d0=row,d1=column; fixed window table at B000, 64 entries per row.
cursor:
    lsl.w #7,d0
    add.w d1,d1
    add.w d1,d0
    addi.w #0xb000,d0
    bra.w address
text:
    moveq #0,d0
    move.b (a0)+,d0
    beq.w 1f
    subi.w #31,d0
    move.w d0,DATA
    bra.w text
1:
    rts
| d0 = word, prints four hex digits; d2/d3 scratch.
hex4:
    move.w d0,d2
    moveq #3,d3
1:
    rol.w #4,d2
    move.w d2,d0
    andi.w #15,d0
    addi.w #17,d0
    cmpi.w #26,d0
    bls.w 2f
    addq.w #7,d0
2:
    move.w d0,DATA
    dbra d3,1b
    rts
big_text:
    | a0=string,d6=row,d7=column. Tiles are TL,TR,BL,BR.
    moveq #0,d4
    move.b (a0)+,d4
    beq.w 1f
    subi.w #32,d4
    lsl.w #2,d4
    addi.w #BIG,d4
    move.w d6,d0
    move.w d7,d1
    bsr cursor
    move.w d4,DATA
    addq.w #1,d4
    move.w d4,DATA
    move.w d6,d0
    addq.w #1,d0
    move.w d7,d1
    bsr cursor
    addq.w #1,d4
    move.w d4,DATA
    addq.w #1,d4
    move.w d4,DATA
    addq.w #2,d7
    bra.w big_text
1:
    rts
.macro label row,col,name
    moveq #\row,d0
    moveq #\col,d1
    bsr cursor
    lea \name,a0
    bsr text
.endm
.macro large row,col,name
    moveq #\row,d6
    moveq #\col,d7
    lea \name,a0
    bsr big_text
.endm

| Table entry: mode, test number, variant index, seconds.
| mode 0 title/completion, 1..4 raster, 5 sizes, 6 debug, 7 final.
setup_stage:
    move.w #0x8004,CTRL
    move.w #0x8124,CTRL
    move.w #0x8c81,CTRL
    clr.w MODE
    move.w #0,DEBUG
    bsr palette
    move.w #0x9001,CTRL
    move.w #0x8b00,CTRL
    move.w #0x9100,CTRL
    move.w #0x921f,CTRL         | full-screen window for static screens
    move.l #0x70000003,CTRL     | actual SAT F000
    move.l #0,DATA
    move.l #0,DATA
    move.l #0x78000003,CTRL     | zero scroll at F800
    move.l #0,DATA
    move.l #0x40000010,CTRL
    move.l #0,DATA
    move.l #0x40000002,CTRL     | blank all possible B entries 8000..9FFF
    move.w #2047,d0
9:
    move.l #0,DATA
    dbra d0,9b
    move.l #0x70000002,CTRL     | clear window B000..BFFF
    move.w #1023,d0
1:
    move.l #0,DATA
    dbra d0,1b
    move.w STAGE,d0
    lsl.w #3,d0
    lea stages,a2
    adda.w d0,a2
    move.w (a2)+,MODE
    move.w (a2)+,TEST
    move.w (a2)+,VARIANT
    move.w (a2)+,d0
    mulu.w FPS,d0
    move.w d0,LIMIT
    clr.w AGE
    clr.w PAGE
    clr.w ORIGIN
    tst.w STAGE
    beq.w title_screen
    cmpi.w #7,MODE
    beq.w final_screen
    large 1,2,test_text
    moveq #1,d6
    moveq #14,d7
    move.w TEST,d0
    addi.b #48,d0
    move.b d0,R+40
    clr.b R+41
    lea R+40,a0
    bsr big_text
    label 6,2,frame_text
    tst.w MODE
    beq.w completed_screen
    cmpi.w #5,MODE
    beq.w plane_screen
    cmpi.w #6,MODE
    beq.w debug_screen
    label 4,2,display_text
    cmpi.w #1,MODE
    bne.w 2f
    label 4,2,off_on_text
2:
    cmpi.w #2,MODE
    bne.w 3f
    label 4,2,on_off_text
3:
    cmpi.w #3,MODE
    bne.w 4f
    label 4,2,h32_h40_text
4:
    cmpi.w #4,MODE
    bne.w 5f
    label 4,2,h40_h32_text
5:
    bsr staircase
    bra.w stage_ready
completed_screen:
    large 10,2,completed_text
    label 17,2,automatic_text
    bra.w stage_ready
title_screen:
    large 2,2,hardware_text
    large 4,2,diagnostic_text
    large 8,2,tower_text
    label 13,2,record_text
    label 14,2,edges_text
    label 16,2,automatic_text
    label 18,2,skip_text
    label 21,2,region_text
    move.w VERSION,d0
    btst #7,d0
    beq.w 1f
    label 21,9,export_text
    bra.w 2f
1:
    label 21,9,domestic_text
2:
    label 22,2,ntsc_text
    btst #6,VERSION+1
    beq.w 3f
    label 22,2,pal_text
3:
    label 23,2,version_text
    move.w VERSION,d0
    andi.w #15,d0
    bsr hex4
    label 24,2,raw_text
    move.w VERSION,d0
    bsr hex4
    label 26,2,frame_text
    bra.w stage_ready
final_screen:
    large 2,2,end_text
    label 6,2,stop_text
    large 9,2,thanks_text
    label 14,2,summary1
    label 16,2,summary2
    label 18,2,summary3
    label 20,2,summary4
.ifdef HEADLESS_SKIP_PLANE
    label 22,2,validation_text
.endif
    label 26,2,frame_text
    move.w #1,DONE
stage_ready:
    bsr counter
    clr.b VFLAG
    move.w #0x8a00,CTRL
    move.w #0x8014,CTRL
    move.w #0x8164,CTRL
    rts
counter:
    moveq #6,d0
    cmpi.w #0,STAGE
    beq.w 1f
    cmpi.w #7,MODE
    bne.w 2f
1:
    moveq #26,d0
2:
    moveq #9,d1
    bsr cursor
    move.l FRAME,d0
    swap d0
    bsr hex4
    move.l FRAME,d0
    bsr hex4
    rts

staircase:
    move.w #0x9208,CTRL       | top 64 lines window, body A and B
    move.l #0x40000003,CTRL   | C000 plane A, 64x32 cells
    moveq #31,d5
1:
    moveq #0,d4
2:
    move.w #STRIPE,d0
    move.w d4,d1
    andi.w #3,d1
    bne.w 3f
    move.w #SOLID,d0
3:
    cmpi.w #2,d4
    bne.w 4f
    move.w #GRID,d0
4:
    move.w d0,DATA
    addq.w #1,d4
    cmpi.w #64,d4
    blo.w 2b
    dbra d5,1b
    move.l #0x40000002,CTRL   | 8000 B blank
    move.w #1023,d0
5:
    move.l #0,DATA
    dbra d0,5b
    | Fixed ruler: x=0,32,... with 8-pixel checker subdivisions. Marker at x=16.
    label 7,0,ruler_text
    rts

plane_screen:
    label 4,2,plane_text
    move.w VARIANT,d0
    lea sizes,a0
    moveq #0,d4
    move.b (a0,d0.w),d4
    move.w #0x9000,d0
    or.w d4,d0
    move.w d0,CTRL
    move.w d4,d0
    bsr hex4
    label 5,2,byte_low_text
    move.w #0x9208,CTRL
    bsr plane_view
    bra.w stage_ready
plane_view:
    move.w #0x8124,CTRL
    | The plane table covers C000..DFFF. Its contents identify all 4096
    | physical entries, separately by high and low byte. Window is independent.
    moveq #0,d0                | DIVU needs a zero-extended frame age
    move.w AGE,d0
    divu.w FPS,d0
    andi.w #1,d0
    move.w d0,PAGE
    moveq #0,d0                | DIVU needs a zero-extended frame age
    move.w AGE,d0
    move.w FPS,d1
    mulu.w #3,d1
    divu.w d1,d0
    andi.w #3,d0
    move.w d0,ORIGIN
    lsl.w #2,d0
    lea origins,a0
    adda.w d0,a0
    move.w (a0)+,d4
    move.w (a0),d5
    move.l #0x78000003,CTRL
    move.w d4,d0
    lsl.w #3,d0
    neg.w d0
    move.w d0,DATA
    move.w #0,DATA
    move.l #0x40000010,CTRL
    move.w d5,d0
    lsl.w #3,d0
    move.w d0,DATA
    move.w #0,DATA
    label 7,2,origin_text
    move.w d4,d0
    bsr hex4
    label 7,12,y_text
    move.w d5,d0
    bsr hex4
    label 5,2,byte_low_text
    tst.w PAGE
    beq.w 1f
    label 5,2,byte_high_text
1:
    move.l #0x40000003,CTRL
    moveq #0,d4
    move.w #4095,d5
2:
    move.w d4,d0
    tst.w PAGE
    beq.w 3f
    lsr.w #8,d0
3:
    andi.w #255,d0
    addi.w #INDEX,d0
    move.w d0,DATA
    addq.w #1,d4
    dbra d5,2b
    move.w #0x8164,CTRL
    rts

debug_screen:
    label 4,2,debug_text
    move.w VARIANT,d0
    add.w d0,d0
    lea debug_values,a0
    move.w (a0,d0.w),DEBUGVAL
    move.w DEBUGVAL,d0
    bsr hex4
    label 5,2,debug_help
    label 7,2,layer_text
    move.w #0x9208,CTRL
    move.l #0x40000003,CTRL
    move.w #2047,d5
    moveq #0,d4
1:
    moveq #0,d0
    cmpi.w #512,d4
    blo.w 2f
    cmpi.w #1536,d4
    bhs.w 2f
    move.w #RED,d0
    btst #1,d4
    beq.w 2f
    moveq #0,d0
2:
    move.w d0,DATA
    addq.w #1,d4
    dbra d5,1b
    move.l #0x40000002,CTRL
    move.w #2047,d5
    moveq #0,d4
3:
    moveq #0,d0
    cmpi.w #512,d4
    blo.w 6f
    cmpi.w #1536,d4
    bhs.w 6f
    move.w #GREEN,d0
6:
    move.w d0,DATA
    addq.w #1,d4
    dbra d5,3b
    | 16 blue 8x8 sprites across the middle, sharing our BLUE tile.
    move.l #0x70000003,CTRL
    moveq #0,d4
4:
    move.w #240,DATA          | Y=112 + bias 128
    move.w d4,d0
    addq.w #1,d0
    cmpi.w #16,d0
    bne.w 5f
    moveq #0,d0
5:
    move.w d0,DATA
    move.w #BLUE,DATA
    move.w d4,d0
    lsl.w #4,d0
    addi.w #144,d0
    move.w d0,DATA
    addq.w #1,d4
    cmpi.w #16,d4
    blo.w 4b
    bra.w stage_ready

.balign 2
stages:
    .word 0,0,0,8
    .word 1,1,0,12
    .word 2,1,1,12
    .word 0,1,0,2
    .word 3,2,0,12
    .word 4,2,1,12
    .word 0,2,0,2
.ifndef HEADLESS_SKIP_PLANE
    .word 5,3,0,12
    .word 5,3,1,12
    .word 5,3,2,12
    .word 5,3,3,12
    .word 5,3,4,12
    .word 5,3,5,12
    .word 5,3,6,12
    .word 5,3,7,12
    .word 5,3,8,12
    .word 5,3,9,12
    .word 0,3,0,2
.endif
    .word 6,4,0,12
    .word 6,4,1,12
    .word 6,4,2,12
    .word 6,4,3,12
    .word 6,4,4,12
    .word 0,4,0,2
    .word 7,0,0,0
sizes:
    .byte 0x02,0x12,0x13,0x20,0x21,0x22,0x23,0x31,0x32,0x33
.balign 2
origins:
    .word 24,16,56,48,120,80,24,112
debug_values:
    .word 0,0x0040,0x00c0,0x0140,0x01c0
patterns:
    .rept 8
    .long 0x11111111
    .endr
    .rept 8
    .long 0x11551155
    .endr
    .long 0x77777777,0x71111117,0x71111117,0x71111117
    .long 0x71111117,0x71111117,0x71111117,0x77777777
    .long 0x00222200,0x02200220,0x22000022,0x22222222
    .long 0x22000022,0x22000022,0x22000022,0x00000000
    .long 0x33333300,0x33000330,0x33333300,0x33000330
    .long 0x33000330,0x33000330,0x33333300,0x00000000
    .long 0x44444444,0x40000004,0x40444404,0x40400404
    .long 0x40400404,0x40444404,0x40000004,0x44444444
patterns_end:

diagnostic_text: .asciz "DIAGNOSTIC"
hardware_text: .asciz "HARDWARE"
tower_text: .asciz "TOWER OF POWER"
record_text: .asciz "RECORD THE WHOLE SCREEN,"
edges_text: .asciz "KEEP ALL EDGES VISIBLE"
automatic_text: .asciz "TESTS ADVANCE AUTOMATICALLY"
skip_text: .asciz "PAD 1 START SKIPS AHEAD"
region_text: .asciz "REGION"
export_text: .asciz "EXPORT"
domestic_text: .asciz "JAPAN"
ntsc_text: .asciz "NTSC  60 FRAMES PER SECOND"
pal_text: .asciz "PAL   50 FRAMES PER SECOND  "
version_text: .asciz "SYSTEM VERSION   "
raw_text: .asciz "RAW REGISTER   "
frame_text: .asciz "FRAME  "
test_text: .asciz "TEST"
completed_text: .asciz "COMPLETED"
display_text: .asciz "DISPLAY"
off_on_text: .asciz "OFF - ON"
on_off_text: .asciz "ON - OFF"
h32_h40_text: .asciz "WIDTH H32 - H40"
h40_h32_text: .asciz "WIDTH H40 - H32"
ruler_text: .asciz "0   32  64  96  128 160 192 224 256 288"
plane_text: .asciz "ILLEGAL SIZE R10     "
byte_low_text: .asciz "LOW INDEX   00..FF  HEX "
byte_high_text: .asciz "HIGH INDEX  00..0F  HEX "
origin_text: .asciz "X "
y_text: .asciz "Y "
debug_text: .asciz "DEBUG VALUE     "
debug_help: .asciz "ONLY THE CENTER BAND CHANGES"
layer_text: .asciz "A RED      B GREEN  OBJ BLUE"
end_text: .asciz "TESTS FINISHED"
stop_text: .asciz "YOU CAN STOP RECORDING."
thanks_text: .asciz "THANK YOU"
summary1: .asciz "1 MID-LINE DISPLAY"
summary2: .asciz "2 MID-LINE WIDTH"
.ifdef HEADLESS_SKIP_PLANE
summary3: .asciz "3 PENDING IN EMULATOR"
.else
summary3: .asciz "3 ILLEGAL PLANE SIZES"
.endif
summary4: .asciz "4 SAFE LAYER SELECTION"
.ifdef HEADLESS_SKIP_PLANE
validation_text: .asciz "VALIDATION WITHOUT TEST 3"
.endif
.balign 2
.include "assets.inc"
.org 0x20000,0xff
