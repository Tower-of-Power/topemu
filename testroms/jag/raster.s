| SPDX-License-Identifier: MPL-2.0
| Cartridge that checks the video setup left by a boot ROM. It writes only an
| object list in DRAM and OLP, leaving VMODE, CLUT and all timing registers as
| the boot ROM set them. A 16-bit CRY rectangle must appear in both NTSC and
| PAL.

    .equ RESULT,  0x100000
    .equ VC,      0xF00006
    .equ OLP,     0xF00020
    .equ LIST,    0x2000
    .equ BITMAP,  0x10000
    .equ LINK,    (LIST+16)/8
    .equ PHRASES, 4               | 16 pixels wide (4 phrases of 4 CRY words)
    .equ LINES,   32              | 32 lines tall
    .equ YPOS,    166             | inside the active window in NTSC and PAL
    .equ XPOS,    16
    .equ WHITE,   0x88FF

    .text
base:
    .fill 0x400, 1, 0xFF          | no startup block
    .long 0x04040404              | 32-bit ROM
    .long 0x00802000              | entry
    .long 0x00000001              | short start
    .fill base+0x2000-., 1, 0xFF

    | Fill the 16-bit CRY bitmap in DRAM.
    lea     BITMAP,%a0
    move.w  #(LINES*PHRASES*2)-1,%d0
    move.l  #(WHITE<<16)+WHITE,%d1
1:  move.l  %d1,(%a0)+
    dbra    %d0,1b

    | STOP object behind the bitmap.
    clr.l   LIST+16.w
    move.l  #4,LIST+20.w

    | Install OLP at the top of a field and keep rebuilding the bitmap object
    | each field as the Object Processor consumes it.
    bsr.s   rebuild
    move.l  #LIST<<16,OLP
    clr.l   RESULT+4
    move.l  #0x4A544F4B,RESULT    | "JTOK"
2:  bsr.s   rebuild
    bra.s   2b

rebuild:
3:  move.w  VC,%d0
    and.w   #0x7FF,%d0
    cmp.w   #0x1F0,%d0
    bcs.s   3b
4:  move.w  VC,%d0
    and.w   #0x7FF,%d0
    cmp.w   #0x1F0,%d0
    bcc.s   4b
    lea     LIST.w,%a0
    move.l  #((BITMAP/8)<<11)+(LINK>>8),(%a0)+
    move.l  #((LINK&0xFF)<<24)+(LINES<<14)+(YPOS<<3),(%a0)+
    move.l  #(PHRASES>>4),(%a0)+
    move.l  #((PHRASES&15)<<28)+(PHRASES<<18)+(1<<15)+(4<<12)+XPOS,(%a0)
    rts
