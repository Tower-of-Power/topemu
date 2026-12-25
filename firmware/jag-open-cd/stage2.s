| SPDX-License-Identifier: MPL-2.0
|
| DRAM stage of the TopEmu open Jaguar CD expansion ROM, linked at $3A00.
|
| Runs from $3A00-$3DFF (below $3E00 err_flag, above $3000-$39EF resident BIOS,
| untouched $2404 Memory Track, untouched $4000+ disc load space).
| Follows docs/specs/jag/cd-boot.md.

        .equ    MEMCON1,   0xf00000
        .equ    OLP,       0xf00020
        .equ    VMODE,     0xf00028
        .equ    BORD1,     0xf0002a
        .equ    BORD2,     0xf0002c
        .equ    HDB1,      0xf00038
        .equ    HDB2,      0xf0003a
        .equ    HDE,       0xf0003c
        .equ    VDB,       0xf00046
        .equ    VDE,       0xf00048
        .equ    VI,        0xf0004e
        .equ    BG,        0xf00058
        .equ    INT1,      0xf000e0
        .equ    INT2,      0xf000e2
        .equ    G_FLAGS,   0xf02100
        .equ    G_END,     0xf0210c
        .equ    G_PC,      0xf02110
        .equ    G_CTRL,    0xf02114
        .equ    JPIT1,     0xf10000
        .equ    JPIT3,     0xf10004
        .equ    JINTCTRL,  0xf10020
        .equ    JOYSTICK,  0xf14000
        .equ    D_FLAGS,   0xf1a100
        .equ    D_END,     0xf1a10c
        .equ    D_CTRL,    0xf1a114
        .equ    SCLK,      0xf1a150
        .equ    SMODE,     0xf1a154
        .equ    BUTCH,     0xdfff00

        .equ    CD_MODE,   0x3006
        .equ    CD_JERI,   0x3012
        .equ    CD_STOP,   0x301e
        .equ    CD_READ,   0x303c
        .equ    CD_UREAD,  0x3042
        .equ    CD_SETUP,  0x3048
        .equ    CD_PTR,    0x304e
        .equ    CD_GETOC,  0x305a
        .equ    CD_INITM,  0x3060

        .equ    TOC_BUF,   0x2c00
        .equ    STOPLIST,  0x3af0
        .equ    HDR_BUF,   0x1800       | 40-byte boot header staging buffer
        .equ    GPU_IDLE,  0xf03050
        .equ    GPU_BLK,   0xf03200
        .equ    ROM_REFUSE,0x802004     | refusal screen entry in expansion ROM

        .equ    STACK_TOP, 0x200000
        .equ    MAX_ADDR,  0x1ff000
        .equ    MIN_ADDR,  0x004000
        .equ    SYNC_WAIT, 80000        | poll iterations waiting for ATRI sync
        .equ    STEP_WAIT, 40000        | poll iterations without ptr progress

        .text
start:
        move.w  #0x1875,MEMCON1         | 32-bit ROM speed 2 (cd-boot.md)
        moveq   #0,%d0
        move.w  %d0,BORD1
        move.w  %d0,BORD2
        move.w  %d0,BG
        move.w  #0xffff,VI
        move.w  #0x1f00,INT1
        move.w  #0x3f00,JINTCTRL
        move.l  #STOPLIST<<16,OLP
        move.l  #service,0x100.w
        bra.w   main

| ---- helper: pack D0.B(M), D1.B(S), D2.B(F) into D0.L ($00MMSSFF) ----
pack_msf:
        andi.l  #0xff,%d0
        swap    %d0                     | MM in bits 23..16
        andi.w  #0xff,%d1
        lsl.w   #8,%d1
        move.b  %d2,%d1
        or.w    %d1,%d0
        rts

| ---- helper: wait until CD_ptr >= D3 or error/timeout ----
| Input: D3 = target last-written ptr, D4 = initial sync timeout.
| Output: D0 = 0 on success, 1 on read error or timeout.
| Clobbers: D0-D2, D7, A0-A1.
wait_ptr:
        move.l  %d4,%d7                 | current timeout counter
        moveq   #0,%d2                  | last observed A0
1:      jsr     CD_PTR
        move.l  %a1,%d0
        bne.s   2f                      | CIRC read error reported
        cmpa.l  %d3,%a0
        bcc.s   3f                      | A0 >= target: done!
        cmpa.l  %d2,%a0
        beq.s   4f
        move.l  %a0,%d2                 | progress made: reset stall timeout
        move.l  #STEP_WAIT,%d7
4:      subq.l  #1,%d7
        bne.s   1b
2:      moveq   #1,%d0
        rts
3:      moveq   #0,%d0
        rts

| ---- helper: refuse with code D0 (0..3) and never enter disc code ----
| Re-enables CD ROM on the bus (BUTCH bit 18) and 8-bit MEMCON1 before
| jumping back into ROM to display the refusal screen.
refuse:
        moveq   #0,%d1
        move.l  %d1,G_CTRL
        move.l  %d1,G_FLAGS
        move.l  %d1,D_CTRL
        move.l  %d1,D_FLAGS
        move.w  #0x1f00,INT1
        move.w  #0x3f00,JINTCTRL
        move.l  #0x001c0000,BUTCH       | ROM_SELECT=1, drive not reset, no IRQs
        move.w  #0x1861,MEMCON1         | 8-bit ROM at slowest speed
        jmp     ROM_REFUSE

header_magic:
        .ascii  "ATARI APPROVED DATA HEADER ATRI"
        .balign 2

| ---- fixed resident area ($3AF0-$3B2F) kept after handoff ----
        .org    0xf0                    | $3AF0: STOP object list (phrase-aligned)
stoplist:
        .long   0, 4, 0, 4

        .org    0x100                   | $3B00: resident default interrupt handler
service:
        move.w  %d0,-(%sp)
        move.w  INT1,%d0
        andi.w  #0x001f,%d0
        move.w  %d0,-(%sp)
        lsl.w   #8,%d0
        or.w    (%sp)+,%d0
        move.w  %d0,INT1
        move.w  #0,INT2
        move.w  (%sp)+,%d0
        rte

main:
        | Set up drive and read the table of contents to $2C00.
        jsr     CD_SETUP
        moveq   #3,%d0                  | 2x data mode ($150A)
        jsr     CD_MODE

        | Briefly retry CD_getoc in case the mechanism is still spinning up
        | right after power-on (e.g. under a short synthetic console ROM).
        moveq   #15,%d6
1:      lea     TOC_BUF.w,%a0
        jsr     CD_GETOC
        cmpi.w  #-1,TOC_BUF.w
        bne.s   2f
        move.w  #30000,%d0
11:     dbra    %d0,11b
        dbra    %d6,1b
        moveq   #0,%d0                  | 0: no disc / unreadable TOC
        bra.w   refuse

2:      cmpi.b  #2,TOC_BUF+4.w          | at least two sessions?
        bcc.s   3f
        moveq   #1,%d0                  | 1: single-session audio disc
        bra.w   refuse

        | Find the first track of session 1 (the boot track).
3:      lea     TOC_BUF+8.w,%a3
        moveq   #126,%d7
4:      tst.b   (%a3)                   | track 0 ends the table
        beq.s   5f
        cmpi.b  #1,4(%a3)               | session == 1?
        beq.s   6f
        addq.l  #8,%a3
        dbra    %d7,4b
5:      moveq   #2,%d0                  | 2: no boot track
        bra.w   refuse

        | Compute boot_msf (D5) and boot_msf - 6 frames (D6).
6:      move.b  1(%a3),%d0
        move.b  2(%a3),%d1
        move.b  3(%a3),%d2
        bsr.w   pack_msf
        move.l  %d0,%d5                 | D5 = exact boot track start MSF

        move.b  1(%a3),%d0
        move.b  2(%a3),%d1
        move.b  3(%a3),%d2
        subq.b  #6,%d2
        bcc.s   7f
        addi.b  #75,%d2
        subq.b  #1,%d1
        bcc.s   7f
        addi.b  #60,%d1
        subq.b  #1,%d0
        bcc.s   7f
        moveq   #0,%d0
        moveq   #0,%d1
        moveq   #0,%d2
7:      bsr.w   pack_msf
        move.l  %d0,%d6                 | D6 = boot track start - 6 frames

        | Install CD_initm handler in GPU RAM and start the GPU idle loop.
        lea     GPU_BLK,%a0
        jsr     CD_INITM
        move.l  #GPU_IDLE,G_PC
        move.l  #1,G_CTRL

        | Up to 5 attempts to read and validate the boot track.
        | Attempt 0 seeks 6 frames early (standard disc); attempts 1..4
        | alternate with exact track start (handles minimal synthetic gaps)
        | and run the 1x -> 2x speed recovery between retries.
        moveq   #0,%d4                  | attempt index 0..4
attempt:
        cmpi.w  #5,%d4
        bcc.w   read_failed
        tst.w   %d4
        beq.s   1f
        moveq   #2,%d0                  | recovery: 1x data then 2x data
        jsr     CD_MODE
        moveq   #3,%d0
        jsr     CD_MODE
1:      move.l  %d6,%d0                 | attempt 0, 2, 4: boot_msf - 6
        btst    #0,%d4
        beq.s   2f
        move.l  %d5,%d0                 | attempt 1, 3: exact boot_msf
2:      move.l  %d0,%a4                 | save chosen seek MSF in A4

        | Phase A: read 40 bytes after 'ATRI'x16 into HDR_BUF ($1800).
        lea     HDR_BUF.w,%a0
        lea     HDR_BUF+40.w,%a1
        move.l  #0x41545249,%d1         | 'ATRI'
        moveq   #0,%d2                  | linear buffer
        jsr     CD_READ
        move.l  #HDR_BUF+36,%d3
        move.l  %d4,-(%sp)
        move.l  #SYNC_WAIT,%d4
        bsr.w   wait_ptr
        move.l  (%sp)+,%d4
        move.l  %d0,-(%sp)
        jsr     CD_UREAD
        moveq   #1,%d0
        jsr     CD_STOP
        move.l  (%sp)+,%d0
        bne.w   next_attempt

        | Check 31-byte structural header + trailing ' ' or '!'.
        lea     HDR_BUF.w,%a0
        lea     header_magic(%pc),%a1
        moveq   #30,%d0
3:      cmpm.b  (%a0)+,(%a1)+
        bne.w   next_attempt
        dbra    %d0,3b
        move.b  (%a0)+,%d0
        cmpi.b  #' ',%d0
        beq.s   4f
        cmpi.b  #'!',%d0
        bne.w   next_attempt

4:      move.l  (%a0)+,%a5              | A5 = load_addr
        move.l  (%a0)+,%d1              | D1 = byte length
        move.l  %a5,%d0
        btst    #0,%d0                  | must be even
        bne.s   next_attempt
        cmpi.l  #MIN_ADDR,%d0           | must be >= $4000
        bcs.s   next_attempt
        tst.l   %d1                     | must be > 0
        beq.s   next_attempt
        move.l  %d1,%d2
        addq.l  #3,%d2
        andi.l  #-4,%d2                 | D2 = long-aligned length
        move.l  %d0,%d3
        add.l   %d2,%d3
        bcs.s   next_attempt
        addi.l  #128,%d3                | room for 40-byte header + 64-byte overshoot
        bcs.s   next_attempt
        cmpi.l  #MAX_ADDR,%d3
        bhi.s   next_attempt

        | Phase B: read (40 + aligned_length) bytes into load_addr, then
        | shift the payload down by 40 bytes in-place.
        move.l  %d2,-(%sp)              | save aligned_length
        movea.l %a5,%a0
        lea     40(%a5,%d2.l),%a1       | end = load_addr + 40 + aligned_length
        move.l  %a1,%d3
        subq.l  #4,%d3                  | target last-written ptr
        move.l  %a4,%d0                 | seek MSF
        move.l  #0x41545249,%d1         | 'ATRI'
        moveq   #0,%d2
        jsr     CD_READ
        move.l  %d4,-(%sp)
        move.l  #SYNC_WAIT,%d4
        bsr.w   wait_ptr
        move.l  (%sp)+,%d4
        move.l  %d0,-(%sp)
        jsr     CD_UREAD
        moveq   #1,%d0
        jsr     CD_STOP
        move.l  (%sp)+,%d0
        move.l  (%sp)+,%d2              | restore aligned_length
        tst.l   %d0
        beq.s   loaded

next_attempt:
        addq.w  #1,%d4
        bra.w   attempt

read_failed:
        moveq   #3,%d0                  | 3: boot track unreadable
        bra.w   refuse

loaded:
        | Shift aligned_length bytes down by 40 bytes (dst < src: forward copy).
        lea     40(%a5),%a0
        movea.l %a5,%a1
        move.l  %d2,%d0
        lsr.l   #2,%d0
1:      move.l  (%a0)+,(%a1)+
        subq.l  #1,%d0
        bne.s   1b
        | Zero the 104-byte tail (shifted header + up to 64 bytes overshoot)
        | and the staging buffer at HDR_BUF.
        moveq   #25,%d0
2:      clr.l   (%a1)+
        dbra    %d0,2b
        lea     HDR_BUF.w,%a0
        moveq   #31,%d0
3:      clr.l   (%a0)+
        dbra    %d0,3b

        | ---- Entry state of the boot track (docs/specs/jag/cd-boot.md) ----
        moveq   #0,%d0
        move.l  %d0,G_CTRL
        move.l  %d0,G_FLAGS
        move.l  #0x00070007,G_END
        move.l  %d0,D_CTRL
4:      btst    #0,D_CTRL+3             | wait until DSP is stopped
        bne.s   4b
        move.l  %d0,D_FLAGS
        move.l  #0x00070007,D_END
        move.w  #0x3f00,JINTCTRL

        | Turn off CD serial route to Jerry and FIFO feed.
        moveq   #0,%d0
        jsr     CD_JERI
        jsr     CD_UREAD

        | Audio, Jerry timers and display registers per cd-boot.md.
        move.l  #0x13,SCLK
        move.l  #0x14,SMODE
        move.w  #0x0000,JOYSTICK
        move.l  #0,JPIT1
        move.l  #0xffffffff,JPIT3

        move.w  #0x007b,HDB1
        move.w  #0x007b,HDB2
        move.w  #0x06bf,HDE
        move.w  #0x0026,VDB
        move.w  #0xffff,VDE
        move.w  #0x06c1,VMODE
        move.w  #0x0000,BORD1
        move.w  #0x0000,BORD2
        move.w  #0x0000,BG
        move.l  #STOPLIST<<16,OLP
        move.w  #0xffff,VI
        move.w  #0x0101,INT1            | video IRQ enabled, pending cleared
        move.w  #0x1875,MEMCON1

        | Enter the boot track with A0 = load address, SSP = $200000, SR = $2000.
        movea.l %a5,%a0
        lea     STACK_TOP,%sp
        move    #0x2000,%sr
        jmp     (%a0)
