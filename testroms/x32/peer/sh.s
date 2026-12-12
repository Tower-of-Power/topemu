! SPDX-License-Identifier: MPL-2.0
! Both firmware slots execute the same relocator. All PC-relative literals
! move with the code. Test data and flags occupy separate SDRAM cache lines.
.ifdef SLAVE
.set CODE,0x06002000
.else
.set CODE,0x06001000
.endif
image: .long boot,0x0603f000,boot,0x0603f000
boot:
    mov #0,r1
    mov.l destination,r2
    mov.l length,r3
1:  mov.l @r1+,r0
    mov.l r0,@r2
    add #4,r2
    dt r3
    bf 1b
    mov.l ram_entry,r0
    jmp @r0
    nop
.balign 4
destination: .long CODE
length:      .long (end-image)/4
ram_entry:   .long CODE+entry

entry:
    mov.l ccr,r1
    mov #1,r0
    mov.b r0,@r1
    mov.l comm,r8
    mov.l flags,r9
    mov.l cached,r10
    mov.l direct,r11
    mov.l results,r12
    mov.l purge,r13

! Wait on a cache-through flag. The other SH holds the value until the
! reader acknowledges it or no longer needs it.
.macro wait_flag offset,value
1:  mov.l @(\offset,r9),r0
    cmp/eq #\value,r0
    bf 1b
.endm
.ifdef SLAVE
wait_start:
    mov.w @r8,r0
    cmp/eq #1,r0
    bf wait_start
    mov.l @r10,r0              ! allocate the original zero
    mov.l r0,@(0,r12)
    mov #1,r0
    mov.l r0,@r9
    wait_flag 4,1
    mov.l @r10,r0
    mov.l r0,@(4,r12)          ! stale after peer publication
    mov.l @r11,r0
    mov.l r0,@(8,r12)          ! through alias sees the publication
    mov.l r0,@r13              ! local associative purge
    mov.l @r10,r0
    mov.l r0,@(12,r12)         ! refill sees the same backing word
    mov #0x35,r0
    mov.b r0,@(5,r8)           ! low byte of COMM2
    mov #1,r0
    mov.l r0,@(8,r9)
    mov.l lock,r1
    tas.b @r1
    movt r0
    mov.l r0,@(20,r12)
    mov #1,r0
    mov.l r0,@(12,r9)
    bra idle
    nop
.else
    mov #0,r0
    mov.l r0,@r9
    mov.l r0,@(4,r9)
    mov.l r0,@(8,r9)
    mov.l r0,@(12,r9)
    mov.l r0,@r11
    mov.l lock,r1
    mov.b r0,@r1
    mov #0x5a,r0
    mov.b r0,@(4,r8)           ! high byte of COMM2
    mov #1,r0
    mov.w r0,@r8               ! release slave after initialization
    wait_flag 0,1
    mov.l pattern,r0
    mov.l r0,@r11
    mov #1,r0
    mov.l r0,@(4,r9)
    wait_flag 8,1
    mov.l lock,r1
    tas.b @r1
    movt r0
    mov.l r0,@(16,r12)
    wait_flag 12,1
    mov.b @r1,r0
    extu.b r0,r0
    mov.l r0,@(24,r12)
    mov.w @(4,r8),r0
    extu.w r0,r0
    mov.l r0,@(28,r12)

! Stale source and destination CPU lines surround two incrementing DMAC
! longs. Through writes seed the backing source after the CPU allocates it.
    mov #0,r0
    mov.l r0,@(16,r11)
    mov.l r0,@(32,r11)
    mov.l @(16,r10),r0
    mov.l @(32,r10),r0
    mov.l pattern,r0
    mov.l r0,@(16,r11)
    not r0,r0
    mov.l r0,@(20,r11)
    mov.l dma,r1
    mov r10,r0
    add #16,r0
    mov.l r0,@r1
    add #16,r0
    mov.l r0,@(4,r1)
    mov #2,r0
    mov.l r0,@(8,r1)
    mov.l control,r0
    mov.l r0,@(12,r1)
    mov #1,r0
    mov.l r0,@(48,r1)          ! DMAOR.DME
dma_wait:
    mov.l @(12,r1),r0
    tst #2,r0
    bt dma_wait
    and #2,r0
    mov.l r0,@(32,r12)
    mov.l @(8,r1),r0
    mov.l r0,@(36,r12)
    mov.l @(32,r10),r0
    mov.l r0,@(40,r12)
    mov.l @(32,r11),r0
    mov.l r0,@(44,r12)
    mov.l @(36,r11),r0
    mov.l r0,@(48,r12)
    mov.l r0,@(32,r13)
    mov.l @(32,r10),r0
    mov.l r0,@(52,r12)

! Direct latency: execute exactly the same warm loop over the same word.
! Read the FRC high byte first to latch the low byte, then subtract mod 256.
    mov.l frc,r5
    mov r10,r4
    bsr timed_reads             ! warm code and data
    nop
    bsr timed_reads
    nop
    mov.l r0,@(56,r12)
    mov r11,r4
    bsr timed_reads
    nop
    mov.l r0,@(60,r12)
    mov #1,r0
    mov.w r0,@(6,r8)           ! COMM3: result block complete

! Export the 16 result longs as 32 big-endian words. The MD acknowledges
! each sequence number before the SH reuses COMM4.
    mov #1,r3
export_word:
    mov.w @r12+,r0
    mov.w r0,@(8,r8)
    mov r3,r0
    mov.w r0,@(10,r8)
wait_ack:
    mov.w @(12,r8),r0
    cmp/eq r3,r0
    bf wait_ack
    add #1,r3
    mov r3,r0
    cmp/eq #33,r0
    bf export_word
    bra idle
    nop

.balign 16
timed_reads:
    mov #32,r2
    mov.b @r5,r0
    mov.b @(1,r5),r0
    mov r0,r6
read_word:
    mov.w @r4,r1
    dt r2
    bf read_word
    mov.b @r5,r0
    mov.b @(1,r5),r0
    sub r6,r0
    rts
    extu.b r0,r0
.endif
idle:
    bra idle
    nop
.balign 4
ccr:     .long 0xfffffe92
comm:    .long 0x20004020
flags:   .long 0x26003000
lock:    .long 0x26003010
cached:  .long 0x06003100
direct:  .long 0x26003100
purge:   .long 0x46003100
results: .long 0x26003200
pattern: .long 0x11223344
dma:     .long 0xffffff80
control: .long 0x5a01
frc:     .long 0xfffffe12
end:
