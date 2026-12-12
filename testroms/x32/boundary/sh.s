! SPDX-License-Identifier: MPL-2.0
! All observations are written on the through alias, in 16-bit guest order.
.long boot,0x0603f000,boot,0x0603f000
.org 68*4
.long handler
.org 0x120
boot:
.ifdef access
.ifdef master
    ! Fixed-length, uncached SDRAM sleds make each extra NOP one charged
    ! interpreter clock. The reset/copy path is identical at all 50 phases.
    mov #0,r1
    mov.l ram_base,r2
    mov.l image_len,r3
1:  mov.l @r1+,r0
    mov.l r0,@r2
    add #4,r2
    dt r3
    bf 1b
    mov.l ram_entry,r0
    jmp @r0
    nop
.balign 4
ram_base: .long 0x26001000
ram_entry: .long 0x26001000+entry
image_len: .long (image_end-boot+0x120)/4
.endif
.endif
entry:
    mov.l comm,r8
    mov.l results,r9
    mov.l io,r10
    mov.l status,r11
    mov.l palette_word,r12
    mov.l backing,r13
.ifdef slave
1:  mov.w @r8,r0
    cmp/eq #1,r0
    bf 1b
.ifdef access
2:  mov.w @(2,r8),r0
    cmp/eq #2,r0
    bf 2b
    mov #0x37,r0
    mov.w r0,@(4,r10)
    mov.b r0,@(5,r8)
.endif
.ifdef cut
    mov #0x6a,r0
    mov.w r0,@(8,r8)
.endif
    bra idle
    nop
.else
    mov #0,r0
    mov.w r0,@r13
1:  mov.w @r8,r0
    cmp/eq #1,r0
    bf 1b
    mov #2,r0
    mov.w r0,@(2,r8)
.ifdef access
    ! Competing writers run before, within or after this first observation.
    mov.l first_sled,r1
    jmp @r1
    nop
    .rept 49
    nop
    .endr
first_sample:
    mov.w @(4,r8),r0
    mov.w r0,@r9
    mov.w @(4,r10),r0
    mov.w r0,@(2,r9)
    .rept 70                    ! place the two MD effects inside the phase sweep
    nop
    .endr
    mov.w @r11,r0
    and #1,r0
    mov.w r0,@(4,r9)
    .rept 45
    nop
    .endr
    mov.w @(18,r10),r0
    mov.w r0,@(6,r9)
.endif
2:  mov.w @(10,r8),r0
    cmp/eq #3,r0
.ifdef restart
    bt ready
    cmp/eq #5,r0
.endif
    bf 2b
ready:
.ifdef access
    mov.l second_sled,r1
    jmp @r1
    nop
    .rept 49
    nop
    .endr
second_sample:
.else
    .rept pad
    nop
    .endr
.endif
.ifdef access
    mov.w @(4,r8),r0
    mov.w r0,@(8,r9)
    mov.w @(4,r10),r0
    mov.w r0,@(10,r9)
    mov.w @r11,r0
    and #1,r0
    mov.w r0,@(12,r9)
    mov.w @(18,r10),r0
    mov.w r0,@(14,r9)
.endif
.ifdef restart
    mov.w @(10,r8),r0
    cmp/eq #5,r0
    bt fresh
    mov #4,r0
    mov.w r0,@(2,r8)
    mov.l cart_word,r1
    mov.l @r1,r2
    mov #77,r0
    mov.w r0,@(4,r8)
    bra idle
    nop
fresh:
    mov.w @(12,r8),r0
    mov.w r0,@r9
    mov.w @(4,r8),r0
    mov.w r0,@(2,r9)
    mov.l cart_word,r1
    mov.l @r1,r2
    mov.l r2,@(4,r9)
.endif
.ifdef rv
    mov #4,r0
    mov.w r0,@(2,r8)
    mov.l cart_word,r1
    mov.l @r1,r2
    mov.l r2,@r9
    mov #0x2a,r0
    mov.w r0,@(4,r8)
3:  mov.w @(10,r8),r0
    cmp/eq #5,r0
    bf 3b
    mov.w @(12,r8),r0
    mov.w r0,@(4,r9)
    mov.w @(14,r8),r0
    mov.w r0,@(6,r9)
.endif
.ifdef fifo
    mov.w @(18,r10),r0
    mov.w r0,@r9
    mov #4,r0
    mov.w r0,@(2,r8)
3:  mov.w @(10,r8),r0
    cmp/eq #5,r0
    bf 3b
    mov.w @(18,r10),r0
    mov.w r0,@(2,r9)
.endif
.ifdef palette
    mov.l pen,r1
3:  mov.w @r11,r0
    tst r1,r0
    bf 3b                       ! palette unavailable on the active line
    mov.w r0,@r9
    mov.w @r12,r0               ! FM stays with SH until this blocked read returns
    mov.w r0,@(2,r9)
    mov.w @r11,r0
    and r1,r0
    mov.w r0,@(8,r9)            ! PEN at the return, before the next active line
7:  mov.w @r11,r0
    tst r1,r0
    bf 7b
    mov #4,r0
    mov.w r0,@(2,r8)
    mov.w @r12,r0               ! race the MD ownership change
    mov.w r0,@(4,r9)
4:  mov.w @(10,r8),r0
    cmp/eq #5,r0
    bf 4b
    mov.w @r12,r0
    mov.w r0,@(6,r9)
.endif
.ifdef irq
    mov.w @r13,r0
    mov.w r0,@r9                 ! CMD is pending but masked
    mov #0,r0
    ldc r0,sr
    mov #2,r0
    mov #0x26,r3
    bra after_slot
    mov.b r0,@(1,r10)           ! enable the pending CMD in the branch delay slot
    nop
after_slot:
5:  mov.w @r13,r0
    tst r0,r0
    bt 5b
    mov.w r0,@(2,r9)
    mov r3,r0
    mov.w r0,@(4,r9)
.endif
.ifdef cut
    mov.l @(4,r8),r0
    mov.l r0,@r9                 ! high and low halves of one external read
6:  mov.w @(8,r8),r0
    cmp/eq #0x6a,r0
    bf 6b
    mov.w r0,@(4,r9)
.endif
    mov #0x5a,r0
    mov.w r0,@(16,r9)           ! positive completion, distinct from zero samples
.endif
idle:
    bra idle
    nop
handler:
.ifdef irq
.ifdef master
    mov.l @r15,r0               ! PC the guest will return to
    mov.l target_pc,r1
    sub r1,r0
    mov.w r0,@(6,r9)
.endif
.endif
    mov #1,r0
    mov.w r0,@r13
    mov.w r0,@(26,r10)
    rte
    nop
.balign 4
.ifdef irq
.ifdef master
target_pc: .long after_slot
.endif
.endif
.ifdef access
.ifdef master
first_sled: .long 0x26001000+first_sample-2*pad
second_sled: .long 0x26001000+second_sample-2*pad
.endif
.endif
comm: .long 0x20004020
io: .long 0x20004000
status: .long 0x2000410a
palette_word: .long 0x20004202
results: .long 0x26003e00
backing: .long 0x26003f00
cart_word: .long 0x22000300
pen: .long 0x2000

.balign 4
image_end:
