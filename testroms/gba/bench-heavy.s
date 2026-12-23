@ SPDX-License-Identifier: MPL-2.0
@ Mode 2 with two affine backgrounds, 128 affine sprites, an HBlank DMA into
@ the BG2 matrix, a 32 kHz Direct Sound FIFO fed by DMA1 and a CPU loop in ROM
@ with multiplies and EWRAM traffic.
@
@ With LITERAL defined, each iteration also loads one literal and one ROM
@ table entry, and VBlank enters a handler through the BIOS.
.arm
.syntax unified
.global _start
_start:
    b start
    .space 188
start:
    ldr r12, =0x04000000
    ldr r0, =0x4317
    add r1, r12, #0x200
    strh r0, [r1, #4]          @ WAITCNT: 3/1 wait states, prefetch on
    @ Tiles, maps, palettes: a counting pattern.
    ldr r0, =0x06000000
    ldr r1, =0x01020304
    ldr r3, =0x04040404
    mov r2, #0x18000
1:  str r1, [r0], #4
    add r1, r1, r3
    subs r2, r2, #4
    bne 1b
    ldr r0, =0x05000000
    mov r2, #0x400
2:  str r1, [r0], #4
    add r1, r1, r3
    subs r2, r2, #4
    bne 2b
    @ 128 affine 64x64 sprites with one rotation set each fourth entry.
    ldr r0, =0x07000000
    mov r2, #0
3:  and r4, r2, #127
    orr r4, r4, #0x2100        @ attr0: affine, 256 colours
    strh r4, [r0], #2
    lsl r5, r2, #1
    and r5, r5, #255
    orr r5, r5, #0xC000        @ attr1: size 3, matrix 0
    strh r5, [r0], #2
    mov r6, #0
    strh r6, [r0], #2          @ attr2
    ands r7, r2, #3
    moveq r6, #0xF0
    cmp r7, #1
    moveq r6, #0x20
    cmp r7, #2
    mvneq r6, #0x1F
    cmp r7, #3
    moveq r6, #0xF0
    strh r6, [r0], #2          @ PA, PB, PC, PD
    add r2, r2, #1
    cmp r2, #128
    bne 3b
    @ HBlank table in EWRAM: 16 bytes for each of 228 lines.
    ldr r0, =0x02000000
    mov r2, #0
4:  add r4, r2, #0xC0
    strh r4, [r0], #2
    strh r2, [r0], #2
    rsb r5, r2, #0
    strh r5, [r0], #2
    strh r4, [r0], #2
    lsl r5, r2, #8
    str r5, [r0], #4
    str r5, [r0], #4
    add r2, r2, #1
    cmp r2, #228
    bne 4b
    @ Backgrounds.
    ldr r0, =0x4880            @ BG2: tiles 0, map 8, 512x512
    strh r0, [r12, #0x0C]
    ldr r0, =0x6A80            @ BG3: wrap, map 10, 512x512
    strh r0, [r12, #0x0E]
    mov r0, #0x120
    strh r0, [r12, #0x30]
    strh r0, [r12, #0x36]
    ldr r0, =0x2C44            @ Alpha: BG2 over BG3
    strh r0, [r12, #0x50]
    ldr r0, =0x0808
    strh r0, [r12, #0x52]
    ldr r0, =0x1C42            @ Mode 2, OBJ 1D, BG2, BG3, OBJ
    strh r0, [r12]
    @ Sound: FIFO A at full volume on both sides, timer 0.
    mov r0, #0x80
    strh r0, [r12, #0x84]
    ldr r0, =0x0B04
    strh r0, [r12, #0x82]
    ldr r0, =0x03000000
    str r0, [r12, #0xBC]
    add r1, r12, #0xA0
    str r1, [r12, #0xC0]
    ldr r0, =0xB6400000        @ FIFO, repeat, 32-bit, source steps
    str r0, [r12, #0xC4]
    ldr r0, =0x0080FE00        @ 16777216 / 512
    add r1, r12, #0x100
    str r0, [r1]
.ifdef LITERAL
    adr r0, vblank
    ldr r1, =0x03007FFC
    str r0, [r1]
    mov r0, #8                 @ DISPSTAT: VBlank interrupt
    strh r0, [r12, #4]
    add r1, r12, #0x200
    mov r0, #1
    strh r0, [r1]
    str r0, [r1, #8]           @ IME
.endif
    @ DMA0: one row of the table at each HBlank.
main:
    ldr r0, =0x02000000
    str r0, [r12, #0xB0]
    add r1, r12, #0x20
    str r1, [r12, #0xB4]
    ldr r0, =0xA6600004        @ HBlank, repeat, 32-bit, destination reloads
    str r0, [r12, #0xB8]
    ldr r8, =0x02010000
    ldr r9, =0x00010003
    mov r10, #4096
5:  ldrh r4, [r8]
    mul r5, r9, r10
    mla r6, r5, r4, r9
    eor r9, r6, r9, ror #7
    strh r9, [r8], #2
    ldr r7, [r8, #64]
    adds r9, r9, r7
.ifdef LITERAL
    ldr r0, =0x00030001
    adr r1, table
    and r2, r10, #30
    ldrh r1, [r1, r2]
    add r9, r9, r1
    eor r9, r9, r0
.endif
    bl leaf
    subs r10, r10, #1
    bne 5b
    mov r0, #0
    str r0, [r12, #0xB8]
    ldr r0, =0x03000000        @ Keep the sample pointer inside IWRAM.
    mov r1, #0
    str r1, [r12, #0xC4]
    str r0, [r12, #0xBC]
    ldr r0, =0xB6400000
    str r0, [r12, #0xC4]
    b main
leaf:
    tst r9, #1
    addne r9, r9, r10
    bx lr
.ifdef LITERAL
vblank:                        @ The BIOS passes 0x04000000 in R0.
    add r2, r0, #0x200
    mov r1, #1
    strh r1, [r2, #2]
    bx lr
table:
    .hword 0x0101, 0x0203, 0x0305, 0x0407, 0x0509, 0x060B, 0x070D, 0x080F
    .hword 0x0911, 0x0A13, 0x0B15, 0x0C17, 0x0D19, 0x0E1B, 0x0F1D, 0x101F
.endif
    .ltorg
