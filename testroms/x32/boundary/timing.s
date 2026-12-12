! SPDX-License-Identifier: MPL-2.0
! Both CPUs copy exactly 1 KiB and execute through SDRAM. Only the
! explicitly addressed test lines may allocate in the unified cache.
.ifdef master
.set ram,0x26001000
.else
.set ram,0x26002000
.endif
.long boot,0x2603f000,boot,0x2603f000
.org 0x40
boot:
    mov #0,r1
    mov.l base,r2
    mov #64,r3
    shll2 r3
1:  mov.l @r1+,r0
    mov.l r0,@r2
    add #4,r2
    dt r3
    bf 1b
    mov.l start,r0
    jmp @r0
    nop
.balign 4
base: .long ram
start: .long ram+entry

entry:
    mov.l results,r9
    mov.l ccr,r10
    mov.l line,r11
    mov.l backing,r12
    mov.l mailbox,r13
    mov.l array,r14
    mov #17,r0
    mov.b r0,@r10
.ifdef slave
1:  mov.w @r13,r0
    cmp/eq #1,r0
    bf 1b
.ifdef patch
    mov.l replacement,r0
    mov.w r0,@r12
    mov #2,r0
    mov.w r0,@r13
.endif
.ifdef charge
    mov #0,r0
2:  add #1,r0
    mov.w r0,@r12
    mov.w r0,@(2,r13)
    cmp/eq #120,r0
    bf 2b
.endif
.else

! Overlap by one long. A staged copy yields 21,22,23,24 while
! alternating reads and writes propagate the first value four times.
.ifdef block
    mov #21,r0
    .irp off,0,4,8,12
    mov.l r0,@(\off,r12)
    add #1,r0
    .endr
    mov.l dma,r1
    mov.l r11,@r1
    mov r11,r0
    add #4,r0
    mov.l r0,@(4,r1)
    mov #4-2*pad,r0
    mov.l r0,@(8,r1)
    mov.l blockctl,r0
    mov.l r0,@(12,r1)
    mov #0,r2
    mov #1,r0
    mov.l r0,@(48,r1)
    mov.l r2,@(48,r1)          ! bound the short-count wrap to one unit
    mov.l @(8,r1),r0
    mov.l r0,@r9
    mov.l @(12,r1),r0
    and #2,r0
    mov.w r0,@(4,r9)
    .irp off,4,8,12,16
    mov.l @(\off,r12),r0
    mov.w r0,@(4+\off/2,r9)
    .endr
.endif

.ifdef ways
    mov.l stride,r4
    mov r11,r1
    mov r12,r2
    mov #10,r3
    .rept 4
    mov.w r3,@r2
    mov.w @r1,r0
    add #40,r3
    mov.w r3,@r2               ! stale local value identifies the victim
    add #-39,r3
    add r4,r1
    add r4,r2
    .endr
    .if pad==0
    mov.w @r11,r0               ! move way 3 to newest
    .else
    mov #9,r0                   ! TW alone, no CP
    mov.b r0,@r10
    .endif
    mov.l @r14,r0
    mov.l r0,@r9
    mov.w @r1,r0                ! fifth conflict
    mov #5,r0                   ! data replacement inhibit
    mov.b r0,@r10
    mov r11,r1
    .irp off,4,6,8,10
    mov.w @r1,r0
    mov.w r0,@(\off,r9)
    add r4,r1
    .endr
    mov.l raw,r1
    mov.l recency,r0
    mov.l r0,@r1
    mov.l @r1,r0
    mov.l r0,@(12,r9)
.endif

.ifdef code
    mov.l program,r0
    mov.l r0,@r12
    mov.l tailword,r0
    mov.w r0,@(4,r12)
    mov.l stride,r4
    mov r11,r1
    mov r12,r2
    mov #10,r3
    .rept 4
    mov.w @r1,r0
    mov.w r3,@r2
    add #1,r3
    add r4,r1
    add r4,r2
    .endr
    .if pad
    jsr @r11                     ! fetch hit protects the oldest line
    nop
    mov.w r0,@r9
    .endif
    mov.w @r1,r0
    mov #5,r0
    mov.b r0,@r10
    mov r11,r1
    .irp off,2,4,6,8
    mov.w @r1,r0
    mov.w r0,@(\off,r9)
    add r4,r1
    .endr
.endif

.ifdef patch
    mov.l program,r0
    mov.l r0,@r12
    mov.l tailword,r0
    mov.w r0,@(4,r12)
    jsr @r11
    nop
    mov.w r0,@r9
    mov #1,r0
    mov.w r0,@r13
1:  mov.w @r13,r0
    cmp/eq #2,r0
    bf 1b
    jsr @r11
    nop
    mov.w r0,@(2,r9)
    jsr @r12
    nop
    mov.w r0,@(4,r9)
    mov.l purge,r1
    mov.l r0,@r1
    jsr @r11
    nop
    mov.w r0,@(6,r9)
    ! Taken BT near the end of a new line. A discarded fetch of the
    ! following line would leave a valid entry in way 3 of its set.
    mov #-63,r0
    mov.b r0,@r10
    mov.l branch_pc,r1
    sett
    jsr @r1
    nop
    mov.w r0,@(8,r9)
    mov.l skipped,r1
    mov.l @r1,r0
    mov.l r0,@(12,r9)
.endif

.ifdef pipeline
    mov.l tcr,r1
    mov #3,r0
    mov.b r0,@r1                ! reference divisor 1
    mov.l frc,r5
    mov #3,r0
    mov.w r0,@r12
    mov.w @r11,r2
    mov.b @r5,r6
    mov #0,r3
    .balignw 4,0x0009
    .if pad
    nop
    .endif
    .rept 8
    mov.w @r11,r2
    add r2,r3
    .endr
    mov.b @r5,r0
    sub r6,r0
    extu.b r0,r0
    mov.w r0,@r9
    mov r3,r0
    mov.w r0,@(2,r9)
    clrmac
    mov r11,r2
    mov r11,r3
    mov.b @r5,r6
    mac.w @r2+,@r3+
    .rept pad
    nop
    .endr
    sts macl,r1
    mov.b @r5,r0
    sub r6,r0
    extu.b r0,r0
    mov.w r0,@(4,r9)
    mov r1,r0
    mov.w r0,@(6,r9)
    mov.l divu,r1
    mov #7,r0
    mov.l r0,@r1
    mov #43,r0
    mov.l r0,@(4,r1)
    mov.l @(4,r1),r0
    mov.w r0,@(8,r9)
    mov.l @(16,r1),r0
    mov.w r0,@(10,r9)
    mov.l return_pc,r1
    stc sr,r0
    mov.l r0,@-r15
    mov.l r1,@-r15
    mov.b @r5,r6
    rte
    mov #42,r3
returned:
    mov.b @r5,r0
    sub r6,r0
    extu.b r0,r0
    mov.w r0,@(12,r9)
    mov r3,r0
    mov.w r0,@(14,r9)
.endif

.ifdef charge
    mov.l cart,r4
    mov.l sled,r1
    mov #1,r0
    mov.w r0,@r13
    jmp @r1
    nop
    .rept 19
    nop
    .endr
sample:
    mov.w @(2,r13),r0
    mov.w r0,@r9
    mov.w @r4,r2                ! +6
    mov.w @(2,r13),r0
    mov.w r0,@(2,r9)
    mov.w @r11,r3               ! snapshot, +12
    mov.w @(2,r13),r0
    mov.w r0,@(4,r9)
    mov r3,r0
    mov.w r0,@(6,r9)
    mov.w @r11,r0
    mov.w r0,@(8,r9)
    mov.w @r12,r0
    mov.w r0,@(10,r9)
    mov.l @r4,r0                ! high and low cart words
    mov.l r0,@(12,r9)
.endif
    mov #0x5a,r0
    mov.w r0,@(16,r9)
.endif
idle:
    bra idle
    nop
.balign 4
results: .long 0x26003e00
ccr: .long 0xfffffe92
line: .long 0x06008000
backing: .long 0x26008000
mailbox: .long 0x26003f00
array: .long 0x60000000
stride: .long 0x400
raw: .long 0x66008004
recency: .long 0x540
program: .long 0xe011000b
tailword: .long 0x0009
replacement: .long 0xe022
purge: .long 0x46008000
tcr: .long 0xfffffe16
frc: .long 0xfffffe13
divu: .long 0xffffff00
dma: .long 0xffffff80
blockctl: .long 0x5e01
cart: .long 0x22000300
.ifdef master
.ifdef charge
sled: .long ram+sample-2*pad
.endif
.ifdef pipeline
return_pc: .long ram+returned
.endif
.ifdef patch
branch_pc: .long ram-0x20000000+redirect
skipped: .long 0x60000000+discard
.balign 16
.space 12
.if pad
    nop
.endif
redirect:
    bt landing
.if pad==0
    nop
.endif
discard:
.space 16
landing:
    rts
    mov #51,r0
.endif
.endif
