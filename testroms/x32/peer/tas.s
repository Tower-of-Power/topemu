! SPDX-License-Identifier: MPL-2.0
! Both SHs start from ROM and issue TAS on the same initial zero byte.
! Publish 0x40 | T, so an unfinished processor cannot look like the loser.
.long start,0x0603f000,start,0x0603f000
start:
    mov.l lock,r1
    nop
    nop                         ! split the TAS phases across the ten-clock turn
    tas.b @r1
    movt r2
    mov #0x40,r0
    or r2,r0
    mov.l result,r1
    mov.w r0,@r1
    sleep
    nop
.balign 4
lock: .long 0x26003140
.ifdef SLAVE
result: .long 0x20004022
.else
result: .long 0x20004020
.endif
