| SPDX-License-Identifier: MPL-2.0
|
| TopEmu open Jaguar CD expansion ROM, linked at $800000 (256 KiB socket).
|
| Starts behind TopEmu's open console ROM (firmware/jag-open) through the
| standard cartridge header at $800400, copies the resident CD BIOS 4.05 to
| $3000 and the DRAM loader stage to $3A00, installs a small GPU idle loop
| at $F03050, and hands control to the DRAM stage.
|
| No disc authentication is performed or claimed.

        .equ    VC,       0xf00006
        .equ    OLP,      0xf00020
        .equ    VMODE,    0xf00028
        .equ    BG,       0xf00058
        .equ    CLUT,     0xf00400
        .equ    G_FLAGS,  0xf02100
        .equ    G_END,    0xf0210c
        .equ    G_CTRL,   0xf02114
        .equ    GPU_RAM,  0xf03000
        .equ    GPU_IDLE, 0xf03050
        .equ    JOYBUTS,  0xf14002
        .equ    D_FLAGS,  0xf1a100
        .equ    D_END,    0xf1a10c
        .equ    D_CTRL,   0xf1a114

        .equ    BIOS_DST, 0x3000
        .equ    STG2_DST, 0x3a00
        .equ    STACK_TOP,0x200000
        .equ    LIST,     0x2000
        .equ    BITMAP,   0x10000
        .equ    ROW,      40
        .equ    LINES,    96

        .text
        | $800000-$8003FF: blank startup area ($FF).
        .fill   0x400, 1, 0xff

        | $800400-$80040B: cartridge-format header (docs/specs/jag/cd-boot.md).
        .long   0x00000000              | 8-bit ROM at slowest speed (MEMCON1=$1861)
        .long   0x00802000              | entry address
        .long   0x00000001              | flags bit 0: skip console startup screen
        .ascii  "TopEmu open Jaguar CD ROM, version 1"
        .byte   0

        .org    0x2000, 0xff
        bra.w   rom_entry               | $802000: cold boot entry
        bra.w   refuse_rom              | $802004: refusal screen entry from DRAM

rom_entry:
        move    #0x2700,%sr
        lea     STACK_TOP,%sp

        | Stop GPU and DSP and set big-endian mode.
        moveq   #0,%d0
        move.l  %d0,G_CTRL
        move.l  %d0,D_CTRL
        move.l  %d0,G_FLAGS
        move.l  %d0,D_FLAGS
        move.l  #0x00070007,G_END
        move.l  #0x00070007,D_END

        | Copy resident CD BIOS 4.05 to $3000.
        lea     bios_img(%pc),%a0
        lea     BIOS_DST.w,%a1
        move.w  #(bios_img_end-bios_img)/4-1,%d1
1:      move.l  (%a0)+,(%a1)+
        dbra    %d1,1b

        | Copy DRAM loader stage to $3A00.
        lea     stage2_img(%pc),%a0
        lea     STG2_DST.w,%a1
        move.w  #(stage2_img_end-stage2_img)/4-1,%d1
2:      move.l  (%a0)+,(%a1)+
        dbra    %d1,2b

        | Fill GPU vectors $F03000-$F0304F with NOPs and copy GPU idle loop to $F03050.
        lea     GPU_RAM,%a1
        moveq   #19,%d1
        move.l  #0xe400e400,%d0
3:      move.l  %d0,(%a1)+
        dbra    %d1,3b
        lea     gpu_idle(%pc),%a0
        lea     GPU_IDLE,%a1
        move.w  #(gpu_idle_end-gpu_idle)/4-1,%d1
4:      move.l  (%a0)+,(%a1)+
        dbra    %d1,4b

        jmp     STG2_DST.w

| ---- Refusal screen (entered with D0 = 0..3, MEMCON1=$1861, ROM_SELECT=1) ----
| Never claims that an authentication check failed, because none runs.
refuse_rom:
        lea     STACK_TOP,%sp
        move.w  #0x0040,BG              | calm dark blue (never Atari red)
        move.w  #0x06c1,VMODE

        | Clear bitmap buffer.
        lea     BITMAP,%a0
        move.w  #ROW*LINES/4-1,%d1
1:      clr.l   (%a0)+
        dbra    %d1,1b

        | Select 2-line message by reason code in D0.
        lea     msg_nodisc(%pc),%a2
        tst.w   %d0
        beq.s   2f
        lea     msg_audio(%pc),%a2
        subq.w  #1,%d0
        beq.s   2f
        lea     msg_noboot(%pc),%a2
        subq.w  #1,%d0
        beq.s   2f
        lea     msg_unreadable(%pc),%a2

2:      | Draw two centred text lines using the 8x8 TopEmu font.
        lea     BITMAP+ROW*32,%a3
        moveq   #1,%d2
3:      movea.l %a2,%a0
        moveq   #ROW,%d1
4:      tst.b   (%a0)+
        beq.s   5f
        subq.w  #1,%d1
        bra.s   4b
5:      lsr.w   #1,%d1
        lea     (%a3,%d1.w),%a1
6:      moveq   #0,%d1
        move.b  (%a2)+,%d1
        beq.s   8f
        subi.w  #0x20,%d1
        lsl.w   #3,%d1
        lea     font(%pc),%a0
        adda.w  %d1,%a0
        movea.l %a1,%a4
        moveq   #7,%d1
7:      move.b  (%a0)+,(%a4)
        lea     ROW(%a4),%a4
        dbra    %d1,7b
        addq.l  #1,%a1
        bra.s   6b
8:      lea     ROW*16(%a3),%a3
        dbra    %d2,3b

        move.w  #0x88ff,CLUT+2
        move.l  #4,LIST+20.w
        moveq   #4,%d6                  | PAL
        move.w  JOYBUTS,%d1
        btst    #4,%d1
        beq.s   9f
        moveq   #2,%d6                  | NTSC
9:      bsr.s   field
        move.l  #LIST<<16,OLP
10:     bsr.s   field
        bra.s   10b

        .equ    LINK, (LIST+16)/8
        .equ    PHRASES, ROW/8
field:
        move.w  #166,%d0
        cmpi.w  #2,%d6
        beq.s   1f
        move.w  #222,%d0
1:      move.w  VC,%d1
        andi.w  #0x7ff,%d1
        cmpi.w  #0x1f4,%d1
        bcs.s   1b
2:      move.w  VC,%d1
        andi.w  #0x7ff,%d1
        cmpi.w  #0x1f4,%d1
        bcc.s   2b
        lea     LIST.w,%a0
        move.l  #((BITMAP/8)<<11)+(LINK>>8),(%a0)+
        ext.l   %d0
        lsl.l   #3,%d0
        ori.l   #((LINK&0xff)<<24)+(LINES<<14),%d0
        move.l  %d0,(%a0)+
        move.l  #0x8000+(PHRASES>>4),(%a0)+
        move.l  #((PHRASES&15)<<28)+(PHRASES<<18)+(1<<15),(%a0)
        rts

msg_nodisc:
        .asciz  "TOPEMU OPEN CD ROM"
        .asciz  "NO DISC FOUND"
msg_audio:
        .asciz  "TOPEMU OPEN CD ROM"
        .asciz  "NOT A BOOTABLE DISC"
msg_noboot:
        .asciz  "TOPEMU OPEN CD ROM"
        .asciz  "NO BOOT TRACK FOUND"
msg_unreadable:
        .asciz  "TOPEMU OPEN CD ROM"
        .asciz  "BOOT TRACK UNREADABLE"
        .balign 4

        .include "gpu_idle.inc"
font:
        .include "../jag-open/font.inc"

        .balign 4
bios_img:
        .incbin "bios.bin"
        .balign 4
bios_img_end:

stage2_img:
        .incbin "stage2.bin"
        .balign 4
stage2_img_end:
