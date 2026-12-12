! SPDX-License-Identifier: MPL-2.0
.ifdef SLAVE
.set STACK,0x0603e000
.set VECTORS,0x06000400
.set MAILBOX,0x20004024
.set SIGNATURE,0x5332
.else
.set STACK,0x0603f000
.set VECTORS,0x06000000
.set MAILBOX,0x20004020
.set SIGNATURE,0x4d31
.endif

.section .boot,"ax"
.long start,STACK,start,STACK
start:
    mov.l vector_base,r0
    ldc r0,vbr
    mov.l entry,r0
    jmp @r0
    nop
.balign 4
vector_base: .long VECTORS
entry: .long payload

.section .payload,"ax"
payload:
    mov.l mailbox,r1
    mov.w signature,r0
    extu.b r0,r2
    shlr8 r0
    add r0,r2
    mov r2,r0
    mov.b r0,@(3,r1)
    mov.w signature,r0
    mov.w r0,@r1
wait:
    bra wait
    nop
.balign 4
mailbox: .long MAILBOX
signature: .word SIGNATURE
.section .vectors,"a"
.rept 256
.long trap
.endr
.section .payload,"ax"
trap:
    bra trap
    nop
