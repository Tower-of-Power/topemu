| SPDX-License-Identifier: MPL-2.0
| TopEmu open boot ROM for the Atari Jaguar, cartridges only.
| README.md holds the contract and the choices. Register values that a
| cartridge depends on come from docs/specs/jag/cartridge-handoff.md.

    .equ MEMCON1, 0xF00000
    .equ MEMCON2, 0xF00002
    .equ VC,      0xF00006
    .equ OLP,     0xF00020
    .equ VMODE,   0xF00028
    .equ BG,      0xF00058
    .equ INT1,    0xF000E0
    .equ INT2,    0xF000E2
    .equ CLUT,    0xF00400
    .equ G_FLAGS, 0xF02100
    .equ G_END,   0xF0210C
    .equ G_CTRL,  0xF02114
    .equ A1_BASE, 0xF02200
    .equ A1_FLAGS,0xF02204
    .equ A1_PIXEL,0xF0220C
    .equ A2_FLAGS,0xF02228
    .equ B_CMD,   0xF02238
    .equ B_COUNT, 0xF0223C
    .equ B_PATD,  0xF02268
    .equ B_STOP,  0xF02278
    .equ GPU_RAM, 0xF03000
    .equ JPIT1,   0xF10000
    .equ CLK2,    0xF10012
    .equ CLK3,    0xF10014
    .equ JINTCTRL,0xF10020
    .equ JOYSTICK,0xF14000
    .equ JOYBUTS, 0xF14002
    .equ D_FLAGS, 0xF1A100
    .equ D_END,   0xF1A10C
    .equ D_CTRL,  0xF1A114
    .equ SAMPLES, 0xF1A148
    .equ SCLK,    0xF1A150
    .equ SMODE,   0xF1A154
    .equ DSP_RAM, 0xF1B000

    .equ ROM_BUS, 0x1861          | 8-bit ROM at the slowest speed
    .equ CART,    0x800000
    .equ CART_LAST, 0xDFFFFC
    .equ CART_CODE, CART+0x2000   | where Atari has every program start
    .equ CART_BUS, 0x1865         | 32-bit ROM at the slowest speed

    .equ RESIDENT, 0x400          | DRAM home of the code between `resident` marks
    .equ STOPLIST, 0x1000
    .equ LIST,     0x2000
    .equ STACK,    0x4000
    .equ BITMAP,   0x10000
    .equ ROW,      40             | bytes in a bitmap line
    .equ LINES,    96

    .text
image:
    .long STACK
    .long start
    .ascii "TopEmu open boot ROM for Jaguar, version 3"
    .balign 4

start:
    move.w  #ROM_BUS,MEMCON1      | ends the reset overlay
    move.w  #0x35CC,MEMCON2
    move    #0x2700,%sr

    | Processors and interrupts off.
    moveq   #0,%d0
    move.l  %d0,G_CTRL
    move.l  %d0,D_CTRL
    move.l  %d0,G_FLAGS
    move.l  %d0,D_FLAGS
    move.l  #0x00070007,G_END
    move.l  #0x00070007,D_END
    move.w  #0x1F00,INT1
    move.w  #0x3F00,JINTCTRL
    move.l  %d0,JPIT1
    move.l  %d0,JPIT1+4

    | Fixed contents for all memory, before the stack is used.
    | Tom's blitter fills 2 MiB of DRAM in 32 phrase-mode strips of 64 KiB
    | (16384 32-bit pixels = 8192 phrases per strip), then stays idle.
    move.l  %d0,B_STOP
    move.l  %d0,B_PATD
    move.l  %d0,B_PATD+4
    move.l  #0x00004828,A1_FLAGS  | PITCH1 | PIXEL32 | WID512 | XADDPHR
    move.l  %d0,A2_FLAGS
    lea     0.w,%a0
    moveq   #31,%d1               | 32 x 64 KiB = 2 MiB
1:  move.l  %a0,A1_BASE
    move.l  %d0,A1_PIXEL
    move.l  #0x00014000,B_COUNT   | 1 line x 16384 32-bit pixels (64 KiB)
    move.l  #0x00010000,B_CMD     | PATDSEL
15: move.l  B_CMD,%d2
    btst    #0,%d2
    beq.s   15b
    add.l   #0x10000,%a0
    dbra    %d1,1b
    move.l  #0x00003E00,G_FLAGS   | clear any GPU blitter-done IRQ latch
    lea     GPU_RAM,%a0
    move.w  #0x1000/4-1,%d1
2:  move.l  %d0,(%a0)+
    dbra    %d1,2b
    lea     DSP_RAM,%a0
    move.w  #0x2000/4-1,%d1
3:  move.l  %d0,(%a0)+
    dbra    %d1,3b

    | Resident code, then the vectors that lead to it.
    lea     resident(%pc),%a0
    lea     RESIDENT.w,%a1
    move.w  #(resident_end-resident)/2-1,%d1
4:  move.w  (%a0)+,(%a1)+
    dbra    %d1,4b
    lea     0.w,%a0
    move.w  #255,%d1
5:  move.l  #RESIDENT+fault-resident,(%a0)+
    dbra    %d1,5b
    lea     0x60.w,%a0            | spurious and the seven autovectors
    moveq   #7,%d1
6:  move.l  #RESIDENT+service-resident,(%a0)+
    dbra    %d1,6b
    moveq   #15,%d1               | the sixteen traps follow
7:  move.l  #RESIDENT+ignore-resident,(%a0)+
    dbra    %d1,7b
    move.l  #RESIDENT+service-resident,0x100.w

    | Raster for the region of this console.
    moveq   #4,%d6                | offset of the PAL column
    move.w  JOYBUTS,%d1
    btst    #4,%d1
    beq.s   8f
    moveq   #2,%d6
8:  lea     raster(%pc),%a0
    lea     MEMCON1,%a1
9:  move.w  (%a0),%d1
    beq.s   10f
    move.w  (%a0,%d6.w),%d2
    move.w  %d2,(%a1,%d1.l)
    addq.l  #6,%a0
    bra.s   9b
10: move.w  #0x00B5,%d1           | video clock divider
    cmp.w   #2,%d6
    beq.s   20f
    move.w  #0x00E2,%d1
20: move.w  %d1,CLK2
    move.w  #0x0004,CLK3
    move.l  #4,STOPLIST+4.w       | a STOP object
    move.l  #STOPLIST<<16,OLP
    move.w  #0x06C1,VMODE

    | Sound path open and silent.
    move.l  %d0,SAMPLES
    move.l  %d0,SAMPLES+4
    move.l  #0x13,SCLK
    move.l  #0x15,SMODE
    move.w  #0x8107,JOYSTICK

    | The header, read by DRAM code at the width that the cartridge asks for.
    moveq   #0x1E,%d7
    and.b   CART+0x400,%d7
    or.w    #ROM_BUS,%d7
    jsr     RESIDENT+probe-resident
    tst.w   %d4
    bne.s   refuse
    btst    #0,%d5
    bne.s   leave

    lea     title(%pc),%a2
    bsr     show
    moveq   #90-1,%d3             | 1.5 seconds in either region
    cmp.w   #2,%d6
    beq.s   11f
    moveq   #75-1,%d3
11: bsr     field
    dbra    %d3,11b
    bsr     hide

leave:
    bsr     field
    lea     LIST.w,%a1            | the stack and everything below it
    move.w  #(STACK-LIST)/4-1,%d1
    moveq   #0,%d0
12: move.l  %d0,(%a1)+
    dbra    %d1,12b
    move.w  #0x1F00,INT1          | clear pending VI latched during boot
    jmp     RESIDENT+launch-resident

refuse:
    lea     nothing(%pc),%a2
    subq.w  #1,%d4
    beq.s   13f
    lea     no_start(%pc),%a2
    subq.w  #1,%d4
    beq.s   13f
    lea     gpu_only(%pc),%a2
13: bsr     show
14: bsr     field
    bra.s   14b

| Draw the tower and the three strings at A2, then switch the list on.
show:
    lea     BITMAP+18,%a1
    lea     art(%pc),%a0
    moveq   #31,%d1
1:  move.l  (%a0)+,(%a1)
    lea     ROW(%a1),%a1
    dbra    %d1,1b
    lea     BITMAP+ROW*44,%a3
    moveq   #2,%d2
2:  move.l  %a2,%a0               | centre the line
    moveq   #ROW,%d1
3:  tst.b   (%a0)+
    beq.s   4f
    subq.w  #1,%d1
    bra.s   3b
4:  lsr.w   #1,%d1
    lea     (%a3,%d1.w),%a1
5:  moveq   #0,%d1
    move.b  (%a2)+,%d1
    beq.s   7f
    sub.w   #0x20,%d1
    lsl.w   #3,%d1
    lea     font(%pc),%a0
    add.w   %d1,%a0
    move.l  %a1,%a4
    moveq   #7,%d1
6:  move.b  (%a0)+,(%a4)
    lea     ROW(%a4),%a4
    dbra    %d1,6b
    addq.l  #1,%a1
    bra.s   5b
7:  lea     ROW*16(%a3),%a3
    dbra    %d2,2b
    move.w  #0x88FF,CLUT+2        | white
    move.l  #4,LIST+20.w          | a STOP object behind the bitmap
    bsr.s   field
    move.l  #LIST<<16,OLP
    rts

| Back to the empty list; leave no trace of the screen.
hide:
    bsr.s   field
    move.l  #STOPLIST<<16,OLP
    bsr.s   field
    clr.w   CLUT+2
    lea     BITMAP,%a0
    move.w  #ROW*LINES/4-1,%d1
1:  clr.l   (%a0)+
    dbra    %d1,1b
    rts

| Wait for the top of the next field and rebuild the bitmap object, which the
| Object Processor uses up as it draws. At the end of a field it still runs,
| and would take lines from a fresh object there.
    .equ LINK, (LIST+16)/8
    .equ PHRASES, ROW/8
field:
    move.w  #166,%d0              | first line of the picture
    cmp.w   #2,%d6
    beq.s   1f
    move.w  #222,%d0
1:  move.w  VC,%d1                | below the picture
    and.w   #0x7FF,%d1
    cmp.w   #0x1F4,%d1
    bcs.s   1b
2:  move.w  VC,%d1                | back at the top
    and.w   #0x7FF,%d1
    cmp.w   #0x1F4,%d1
    bcc.s   2b
    lea     LIST.w,%a0
    move.l  #((BITMAP/8)<<11)+(LINK>>8),(%a0)+
    ext.l   %d0
    lsl.l   #3,%d0
    or.l    #((LINK&0xFF)<<24)+(LINES<<14),%d0
    move.l  %d0,(%a0)+
    move.l  #0x8000+(PHRASES>>4),(%a0)+
    move.l  #((PHRASES&15)<<28)+(PHRASES<<18)+(1<<15),(%a0)
    rts

| ---------------------------------------------------------------------------
| Copied to DRAM. Position independent. The console ROM is out of reach while
| MEMCON1 holds a cartridge's width.
resident:

| D7 = MEMCON1 for the cartridge. Returns A5 = entry, D5 = flags and
| D4 = 0 start, 1 nothing there, 2 no program at the entry, 3 GPU block only.
| A header that is $FF throughout says nothing, so the 32-bit bus and the
| standard entry address apply, and D7 changes to match. An image from a
| cartridge with a narrower ROM would read wrong from its first instruction,
| and nothing here can tell. The way out is the whole image, whose header
| gives the width (U-2833).
probe:
    move.w  #CART_BUS,MEMCON1
    moveq   #-1,%d2
    cmp.b   CART,%d2
    bne.s   4f
    cmp.l   CART+0x400,%d2
    bne.s   4f
    cmp.l   CART+0x404,%d2
    bne.s   4f
    cmp.l   CART+0x408,%d2
    bne.s   4f
    move.w  #CART_BUS,%d7
    lea     CART_CODE,%a5
    moveq   #0,%d5
    moveq   #1,%d4
    cmp.l   (%a5),%d2
    beq.s   3f
    moveq   #0,%d4
    bra.s   3f
4:  move.w  %d7,MEMCON1
    move.l  CART+0x404,%d1
    move.l  CART+0x408,%d5
    move.b  CART,%d3
    move.l  %d1,%a5
    moveq   #0,%d4
    btst    #0,%d1
    bne.s   1f
    cmp.l   #CART,%d1
    bcs.s   1f
    cmp.l   #CART_LAST,%d1
    bhi.s   1f
    moveq   #-1,%d2
    cmp.l   (%a5),%d2
    bne.s   3f
1:  moveq   #3,%d4
    cmp.b   #0xF7,%d3
    bcs.s   2f
    cmp.b   #0xFF,%d3
    bne.s   3f
2:  moveq   #1,%d4
    tst.l   %d1
    beq.s   3f
    addq.l  #1,%d1
    beq.s   3f
    moveq   #2,%d4
3:  move.w  #ROM_BUS,MEMCON1
    rts

| The state of the 68000 at the first cartridge instruction.
launch:
    move.w  %d7,MEMCON1
    move.l  %a5,%a0
    lea     STACK.w,%sp
    moveq   #0,%d0
    move.l  %d0,%d1
    move.l  %d0,%d2
    move.l  %d0,%d3
    move.l  %d0,%d4
    move.l  %d0,%d5
    move.l  %d0,%d6
    move.l  %d0,%d7
    move.l  %d0,%a1
    move.l  %d0,%a2
    move.l  %d0,%a3
    move.l  %d0,%a4
    move.l  %d0,%a5
    move.l  %d0,%a6
    move.l  %a1,%usp
    move    #0x2000,%sr
    jmp     (%a0)

| Interrupts nobody claimed. Enables cannot be read back, so the sources that
| are pending are cleared and enabled again.
service:
    move.w  %d0,-(%sp)
    move.w  INT1,%d0
    and.w   #0x1F,%d0
    move.w  %d0,-(%sp)
    lsl.w   #8,%d0
    or.w    (%sp)+,%d0
    move.w  %d0,INT1
    move.w  #0,INT2
    move.w  (%sp)+,%d0
ignore:
    rte

| A crashed cartridge: blue background, then nothing more.
fault:
    move.w  #0x0080,BG
1:  stop    #0x2700
    bra.s   1b
    .balign 4
resident_end:

| Offset from $F00000, NTSC, PAL.
raster:
    .word 0x002E, 0x034C, 0x0352  | HP
    .word 0x0030, 0x06B1, 0x06AF  | HBB
    .word 0x0032, 0x007D, 0x009E  | HBE
    .word 0x0034, 0x06CD, 0x06D5  | HS
    .word 0x0036, 0x028B, 0x0259  | HVS
    .word 0x0054, 0x030E, 0x0313  | HEQ
    .word 0x003E, 0x020B, 0x026F  | VP
    .word 0x0040, 0x01F4, 0x0258  | VBB
    .word 0x0042, 0x0018, 0x0022  | VBE
    .word 0x0044, 0x0205, 0x026A  | VS
    .word 0x004A, 0x01FF, 0x0265  | VEB
    .word 0x004C, 0x0006, 0x0006  | VEE
    .word 0x0038, 0x00CB, 0x00CB  | HDB1
    .word 0x003A, 0x00CB, 0x00CB  | HDB2
    .word 0x003C, 0x0681, 0x0681  | HDE
    .word 0x0046, 0x0026, 0x0026  | VDB
    .word 0x0048, 0xFFFF, 0xFFFF  | VDE
    .word 0x004E, 0x0207, 0x0207  | VI
    .word 0x002A, 0, 0            | border
    .word 0x002C, 0, 0
    .word 0x0058, 0, 0            | background
    .word 0

title:
    .asciz "TOPEMU"
    .asciz "OPEN BOOT ROM"
    .asciz "VERSION 3"
nothing:
    .asciz "TOPEMU OPEN BOOT ROM"
    .asciz "NO CARTRIDGE FOUND"
    .asciz ""
no_start:
    .asciz "TOPEMU OPEN BOOT ROM"
    .asciz "THIS CARTRIDGE HAS NO PROGRAM"
    .asciz "AT ITS START ADDRESS"
gpu_only:
    .asciz "TOPEMU OPEN BOOT ROM"
    .asciz "THIS CARTRIDGE NEEDS"
    .asciz "AN ORIGINAL BOOT ROM"
    .balign 4
art:
    .include "art.inc"
font:
    .include "font.inc"
