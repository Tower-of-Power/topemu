! SPDX-License-Identifier: MPL-2.0
! Shared SDRAM image. Only the SH boot code copies this image to SDRAM.
.include "layout.inc"

    .rept 256
    .long master_fault
    .endr
    .rept 256
    .long slave_fault
    .endr

    .org SH_ENTRY_M-SH_VECTORS_M
master:
    mov.l m_comm,r8
master_wait_clear:
    mov.w @r8,r0
    tst r0,r0
    bf master_wait_clear
    mov.w @(2,r8),r0
    tst r0,r0
    bf master_wait_clear
    mov.l m_results,r9
    mov.l m_sentinel,r0
    mov.l r0,@r9
    stc vbr,r0
    mov.l r0,@(8,r9)

    mov.l dma_registers,r1
    mov #0,r0
    mov.l r0,@(48,r1)             ! DMAOR
    mov.l drcr0,r2
    mov.b r0,@r2
    mov.l fifo_source,r0
    mov.l r0,@r1                  ! SAR0
    mov.l dma_buffer,r0
    mov.l r0,@(4,r1)              ! DAR0
    mov #STREAM_WORDS,r0
    mov.l r0,@(8,r1)              ! TCR0
    mov.l dma_control,r0
    mov.l r0,@(12,r1)             ! CHCR0
.ifdef DIFFERENTIAL
    mov.w armed,r0
    mov.w r0,@(8,r8)
wait_group:
    mov.w @(12,r8),r0
    cmp/eq #1,r0
    bf wait_group
.endif
    mov #1,r0
    mov.l r0,@(48,r1)             ! DMAOR.DME
    mov.w armed,r0
    mov.w r0,@(8,r8)
.ifdef DIFFERENTIAL
wait_drain:
    mov.l @(8,r1),r0
    cmp/eq #STREAM_WORDS-4,r0
    bf wait_drain
    mov #2,r0
    mov.w r0,@(12,r8)
.endif
wait_dma:
    mov.l @(12,r1),r0
    tst #2,r0                     ! CHCR0.TE
    bt wait_dma

    mov.l dma_buffer,r1           ! cache-through reads of DMA stores
    mov #STREAM_WORDS,r2
    mov #0,r3
checksum:
    mov.w @r1+,r0
    extu.w r0,r0
    add r3,r0
    add r3,r3
    add r0,r3                     ! sum = 3*sum + unsigned word (mod 2^32)
    dt r2
    bf checksum
    mov.l r3,@(16,r9)
    mov r3,r0
    swap.w r0,r0
    mov.w r0,@r8
    mov r3,r0
    mov.w r0,@(2,r8)
.ifdef DIFFERENTIAL
    mov.l dma_buffer,r1
    mov.w @r1,r0                  ! echo the first numbered word after TE
    mov.w r0,@(12,r8)
.endif
    mov.w done,r0
    mov.w r0,@(10,r8)
master_fault:
    bra master_fault
    nop

armed:         .word DMA_ARMED
done:          .word DMA_DONE
    .balign 4
m_comm:        .long 0x20004020
m_results:     .long SH_RESULTS
m_sentinel:    .long 0x4d415354    ! "MAST"
dma_registers: .long 0xffffff80
drcr0:         .long 0xfffffe71
fifo_source:   .long 0x20004012
dma_buffer:    .long SH_DMA_BUFFER
dma_control:   .long 0x44e1       ! rising DREQ0, fixed source, increment, word, DE

    .org SH_ENTRY_S-SH_VECTORS_M
slave:
    mov.l s_comm,r8
slave_wait_clear:
    mov.w @(4,r8),r0
    tst r0,r0
    bf slave_wait_clear
    mov.w @(6,r8),r0
    tst r0,r0
    bf slave_wait_clear
    mov.l s_results,r9
    mov.l s_sentinel,r0
    mov.l r0,@(4,r9)
    stc vbr,r0
    mov.l r0,@(12,r9)
    mov.w entered,r0
    mov.w r0,@(14,r8)
slave_fault:
    bra slave_fault
    nop

entered:     .word SLAVE_ENTERED
    .balign 4
s_comm:      .long 0x20004020
s_results:   .long SH_RESULTS
s_sentinel:  .long 0x534c4156     ! "SLAV"
    .org SH_LENGTH
