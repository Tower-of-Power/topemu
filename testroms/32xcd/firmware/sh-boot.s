! SPDX-License-Identifier: MPL-2.0
! Authored SH reset doubles for the fixture's aligned disc and cart headers.
.include "layout.inc"
.ifdef SLAVE
.equ SH_STACK, 0x0603e000
.equ ROM_SIZE, 0x400
.else
.equ SH_STACK, 0x0603f000
.equ ROM_SIZE, 0x800
.endif

    .long boot,SH_STACK,boot,SH_STACK
boot:
    mov.l sh_status,r6
    mov.l sh_comm,r8
wait_aden:
    mov.b @r6,r0
    tst #2,r0
    bt wait_aden
    tst #1,r0
    bt cart

    mov.w token_high,r1
    mov.w token_low,r2
wait_disc:
    mov.w @r8,r0
    cmp/eq r1,r0
    bf wait_disc
    mov.w @(2,r8),r0
    cmp/eq r2,r0
    bf wait_disc
    mov.l disc_parameters,r4
.ifdef SLAVE
    mov.w seen,r0
    mov.w r0,@(12,r8)
    bra wait_ready
    nop
.else
    mov.w seen,r1
wait_slave_seen:
    mov.w @(12,r8),r0
    cmp/eq r1,r0
    bf wait_slave_seen
    mov.w fm,r0
    mov.w r0,@r6
wait_fm:
    mov.b @r6,r0
    tst #0x80,r0
    bt wait_fm
    mov r4,r5
    add #0x20,r5                  ! draw page $38 minus parameter base $18
    bra copy
    nop
.endif

cart:
    mov.l cart_parameters,r4
.ifndef SLAVE
    mov.l rom_base,r5
    mov.l @r4,r0           ! first cart parameter is the source offset
    add r0,r5
    add #4,r4                    ! remaining layout matches the CD parameters
copy:
    mov.l @r4,r1
    mov.l @(4,r4),r2
    shlr2 r2
copy_long:
    mov.l @r5+,r0
    mov.l r0,@r1
    add #4,r1
    dt r2
    bf copy_long
.else
    add #4,r4
wait_ready:
    mov.w master_high,r1
    mov.w ok_low,r2
wait_master:
    mov.w @r8,r0
    cmp/eq r1,r0
    bf wait_master
    mov.w @(2,r8),r0
    cmp/eq r2,r0
    bf wait_master
.endif

enter:
.ifdef SLAVE
    mov.l @(12,r4),r3
    mov.l @(20,r4),r0
    ldc r0,vbr
    mov.w slave_high,r0
    mov.w r0,@(4,r8)
    mov.w ok_low,r0
    mov.w r0,@(6,r8)
.else
    mov.l @(8,r4),r3
    mov.l @(16,r4),r0
    ldc r0,vbr
    mov.w master_high,r0
    mov.w r0,@r8
    mov.w ok_low,r0
    mov.w r0,@(2,r8)
.endif
    jmp @r3
    nop

token_high:  .word CD_TOKEN >> 16
token_low:   .word CD_TOKEN & 0xffff
master_high: .word M_OK >> 16
slave_high:  .word S_OK >> 16
ok_low:      .word M_OK & 0xffff
seen:        .word SLAVE_SEEN
fm:          .word 0x8000
    .balign 4
sh_status:       .long 0x20004000
sh_comm:         .long 0x20004020
disc_parameters: .long 0x24000018
cart_parameters: .long 0x220003d4
rom_base:        .long 0x22000000
    .org ROM_SIZE
