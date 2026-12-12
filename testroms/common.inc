| SPDX-License-Identifier: MPL-2.0
.equ VDP_DATA,    0xc00000
.equ VDP_CTRL,    0xc00004
.equ VDP_HV,      0xc00008
.equ VERSION,     0xa10001
.equ BUSREQ,      0xa11100
.equ ZRESET,      0xa11200
.equ ZRAM,        0xa00000
.equ SRAM_CTRL,   0xa130f1
.equ SRAM_FIRST,  0x200001
.equ SRAM_RECORD, SRAM_FIRST+2       | leave the first logical byte unused

.equ RESULTS,     0xff0000
.equ NEXT_ROW,    0xff0100
.equ BASELINE,    0xff0104
.equ SAMPLES,     0xff0200
.equ RAM_CODE,    0xff1000
.equ WORK_WORD,   0xff4000
.equ STACK_TOP,   0x1000000

.equ TRIALS,      31
.equ ROW_SIZE,    16
.equ SAVE_SIZE,   16+ROW_COUNT*ROW_SIZE
.equ MAGIC,       0x544f5052        | TOPR
.equ BAD_TIMER,   1
.equ BAD_STATE,   2
.equ AUX_SEEN,    4
.equ NO_EDGE,     8
.equ END_CAPTURED_BIT, 15

.macro measure id, body, setup=nop_callback
    moveq #\id,d0
    lea \setup,a3
    lea \body,a4
    bsr collect
.endm

.section .text
.globl reset
    .long STACK_TOP,reset
    .rept 62
    .long fault
    .endr
    .ascii "SEGA MEGA DRIVE "
    .org 0x110,0x20
    .ascii "(C)TOP  2026.NOV"
    .org 0x120,0x20
    .ascii "TOWER OF POWER HARDWARE LAB"
    .org 0x150,0x20
    .ascii "TOWER OF POWER HARDWARE LAB"
    .org 0x180,0x20
    serial
    .org 0x18e,0x20
    .word 0
    .ascii "J"
    .org 0x1a0,0x20
    .long 0,0x7fff,0xff0000,0xffffff
    .ascii "RA"
    .byte 0xf8,0x20
    .long SRAM_FIRST,0x20ffff
    .org 0x1f0,0x20
    .ascii "JUE"
    .org 0x200,0x20

reset:
    move.w #0x2700,sr
    move.l #STACK_TOP,sp
    move.b VERSION,d0
    andi.b #0x0f,d0
    beq.s 1f
    move.w #0x5345,0xa14000
    move.w #0x4741,0xa14002
1:
    bsr vdp_init
    bsr show_running
    bsr z80_acquire
    tst.b d0
    beq bus_error
    move.l #MAGIC,RESULTS
    move.b #1,RESULTS+4
    move.b VERSION,RESULTS+5
    move.w #ROM_ID,RESULTS+6
    move.w #TEST_ID,RESULTS+8
    move.w #SAVE_SIZE,RESULTS+10
    move.w #ROW_COUNT,RESULTS+12
    clr.w RESULTS+14
    move.l #RESULTS+16,NEXT_ROW
    clr.w BASELINE
    bsr probe
    bsr save_results
    bsr show_results
    bra.s fault
bus_error:
    moveq #4,d0
    bsr console_row
    lea z80_failed,a0
    bsr console_text
fault:
    stop #0x2700
    bra.s fault

| Request Z80 bus and release reset so BUSACK is meaningful. d0 = 1 on success.
z80_acquire:
    move.w #0x0100,BUSREQ
    move.w #0x0100,ZRESET
    move.w #0x1fff,d0
1:
    btst #0,BUSREQ
    dbeq d0,1b
    seq d0
    neg.b d0
    rts

| A probe can reset the Z80 while holding BUSREQ, then launch with fresh PC.
z80_reset_held:
    move.w #0,ZRESET
    moveq #31,d0
1:
    dbra d0,1b
    rts

z80_launch:
    move.w #0,BUSREQ
    move.w #0x0100,ZRESET
    rts

nop_callback:
    rts

| d0 is row ID (0 is the harness control). a3 runs before each timed window.
| a4 is timed. Callbacks may use d0-d2 and a0-a2, preserve remaining registers.
| d2 returns flags. BAD_TIMER, BAD_STATE and NO_EDGE reject a trial.
| AUX_SEEN counts the probe-specific observation once per trial.
| A callback can replace d3 with a later HV sample to exclude test setup.
| A callback can return its own end timestamp in d0 with END_CAPTURED_BIT.
collect:
    movea.l NEXT_ROW,a0
    move.w d0,(a0)
    lea VDP_HV,a6
    lea SAMPLES,a5
    moveq #0,d4                 | valid sample count
    moveq #0,d5                 | all flags seen
    moveq #0,d6                 | trials with auxiliary observation
    moveq #TRIALS-1,d7
1:
    moveq #0,d2
    bsr sync_active_line
    tst.w d2
    bne.s 2f
    move.w d7,d0
0:
    dbra d0,0b                   | vary horizontal and arbiter phase
    jsr (a3)
    tst.w d2
    bne.s 2f
    move.w (a6),d3
    jsr (a4)
    move.w (a6),d1
    bclr #END_CAPTURED_BIT,d2
    bne.s 5f
    move.w d1,d0
5:
    bsr hv_delta
2:
    or.w d2,d5
    btst #2,d2
    beq.s 3f
    addq.w #1,d6
3:
    andi.w #BAD_TIMER+BAD_STATE+NO_EDGE,d2
    bne.s 4f
    move.w d0,(a5)+
    addq.w #1,d4
4:
    dbra d7,1b
    movea.l NEXT_ROW,a0
    move.w d4,2(a0)
    move.w BASELINE,10(a0)
    move.w d5,12(a0)
    move.w d6,14(a0)
    clr.l 4(a0)
    clr.w 8(a0)
    tst.w d4
    beq.s 8f

    | Insertion sort in place, then select the lower median for an even count.
    lea SAMPLES,a1
    lea 2(a1),a2
5:
    cmpa.l a5,a2
    beq.s 7f
    move.w (a2),d0
    movea.l a2,a3
6:
    cmpa.l a1,a3
    beq.s 61f
    cmp.w -2(a3),d0
    bhs.s 61f
    move.w -2(a3),(a3)
    subq.l #2,a3
    bra.s 6b
61:
    move.w d0,(a3)
    addq.l #2,a2
    bra.s 5b
7:
    subq.w #1,d4
    andi.w #0xfffe,d4
    move.w (a1,d4.w),d0
    move.w (a1),d1
    move.w -(a5),d2
    move.w BASELINE,d3
    sub.w d3,d1
    sub.w d3,d0
    sub.w d3,d2
    move.w d1,4(a0)
    move.w d0,6(a0)
    move.w d2,8(a0)
    tst.w (a0)
    bne.s 8f
    move.w d0,BASELINE
8:
    lea ROW_SIZE(a0),a0
    move.l a0,NEXT_ROW
    rts

| Synchronize on entry into reported V=$20, away from frame discontinuities.
| Each pass is bounded even if the counter has stopped.
sync_active_line:
    move.w #0xffff,d0
1:
    move.w (a6),d1
    andi.w #0xff00,d1
    cmpi.w #0x2000,d1
    dbne d0,1b
    beq.s 3f
    move.w #0xffff,d0
2:
    move.w (a6),d1
    andi.w #0xff00,d1
    cmpi.w #0x2000,d1
    dbeq d0,2b
    bne.s 3f
    rts
3:
    ori.w #BAD_TIMER,d2
    rts

| H32 normal clock. V increments at H=$85, while H wraps at $ff.
| d0=end, d3=start. Accept only windows within linear V=$20..$cf.
hv_delta:
    move.w d3,-(sp)
    bsr hv_linear
    move.w d0,d1
    move.w (sp)+,d0
    bsr hv_linear
    sub.w d0,d1
    move.w d1,d0
    bpl.s 1f
    ori.w #BAD_TIMER,d2
1:
    rts

hv_linear:
    moveq #0,d3
    move.b d0,d3
    lsr.w #8,d0
    cmpi.w #0x20,d0
    blo.s 2f
    cmpi.w #0xcf,d0
    bhi.s 2f
    cmpi.w #0x85,d3
    blo.s 1f
    subq.w #1,d0
    cmpi.w #0x94,d3
    blo.s 1f
    cmpi.w #0xe9,d3
    blo.s 2f
    subi.w #0x55,d3
1:
    mulu.w #171,d0
    add.w d3,d0
    rts
2:
    ori.w #BAD_TIMER,d2
    moveq #0,d0
    rts

.include "save-results.inc"

vdp_init:
    lea VDP_CTRL,a0
    lea VDP_DATA,a1
    move.w (a0),d0                | clear a possible partial command
    lea vdp_registers,a2
    moveq #23,d0
1:
    move.w (a2)+,(a0)
    dbra d0,1b

    move.l #0x40000000,(a0)
    move.w #32767,d0
2:
    move.w #0,(a1)
    dbra d0,2b
    move.l #0x40000010,(a0)       | VSRAM, zero scroll on both planes
    move.w #0,(a1)
    move.w #0,(a1)
    move.l #0xc0000000,(a0)
    move.w #0,(a1)
    move.w #0x0eee,(a1)

    | ASCII space starts at tile 1; tile 0 stays blank.
    move.l #0x40200000,(a0)
    lea font,a2
    move.w #font_end-font-1,d1
3:
    move.b (a2)+,d0
    moveq #0,d2
    moveq #7,d3
4:
    lsl.l #4,d2
    add.b d0,d0
    bcc.s 5f
    addq.l #1,d2
5:
    dbra d3,4b
    move.l d2,(a1)
    dbra d1,3b
    rts

vdp_registers:
    .word 0x8004,0x8104,0x8230,0x833c,0x8407,0x8578,0x8600,0x8700
    .word 0x8800,0x8900,0x8aff,0x8b00,0x8c00,0x8d3f,0x8e00,0x8f02
    .word 0x9000,0x9100,0x9200,0x9300,0x9400,0x9500,0x9600,0x9700

| d0 = row, start column 1 of plane A ($c000). Console only uses 32 columns.
console_row:
    lsl.w #6,d0
    addq.w #2,d0
    ori.w #0x4000,d0
    move.w d0,VDP_CTRL
    move.w #3,VDP_CTRL
    rts

console_text:
1:
    move.b (a0)+,d0
    beq.s 2f
    bsr console_char
    bra.s 1b
2:
    rts

console_char:
    andi.w #0x00ff,d0
    subi.w #31,d0
    move.w d0,VDP_DATA
    rts

console_hex:
    move.w d0,d1
    moveq #3,d2
1:
    rol.w #4,d1
    move.w d1,d0
    andi.w #15,d0
    addi.b #'0',d0
    cmpi.b #'9',d0
    bls.s 2f
    addq.b #7,d0
2:
    bsr console_char
    dbra d2,1b
    rts

show_running:
    moveq #2,d0
    bsr console_row
    lea probe_title,a0
    bsr console_text
    moveq #4,d0
    bsr console_row
    lea running,a0
    bsr console_text
    move.w #0x8144,VDP_CTRL
    rts

show_results:
    move.b d0,d7
    move.w #0x8104,VDP_CTRL
    moveq #4,d0
    bsr console_row
    lea save_failed,a0
    tst.b d7
    beq.s 1f
    lea save_ok,a0
1:
    bsr console_text
    moveq #6,d0
    bsr console_row
    lea result_labels,a0
    bsr console_text
    lea RESULTS+16,a1
    moveq #ROW_COUNT-1,d7
    moveq #8,d6
2:
    move.w d6,d0
    bsr console_row
    moveq #4,d5
3:
    move.w (a1)+,d0
    bsr console_hex
    moveq #' ',d0
    bsr console_char
    dbra d5,3b
    addq.w #1,d6
    move.w d6,d0
    bsr console_row
    lea extra_labels,a0
    bsr console_text
    moveq #2,d5
4:
    move.w (a1)+,d0
    bsr console_hex
    moveq #' ',d0
    bsr console_char
    dbra d5,4b
    addq.w #2,d6
    dbra d7,2b
    move.w #0x8144,VDP_CTRL
    rts

running:       .asciz "MEASURING..."
z80_failed:    .asciz "Z80 BUS GRANT FAILED"
save_failed:   .asciz "SRAM VERIFY FAILED"
save_ok:       .asciz "SAVED TO SRAM     "
result_labels: .asciz "ID   N    MIN  MED  MAX"
extra_labels:  .asciz "BASE FLAG AUX "
probe_title:
    title
.even
.include "font.inc"
