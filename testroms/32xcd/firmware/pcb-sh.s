! SPDX-License-Identifier: MPL-2.0
! C9a SH double. Both external reads must wait while Main holds RV.
    .long entry,0x06008000,entry,0x06008000
    .org 0x100
entry:
    mov.l control,r1
    ! Inspect CART and ADEN in the upper byte.
check:
    mov.w @r1,r0
    shlr8 r0
    and #3,r0
    cmp/eq #3,r0
    bf check
    mov.l cart,r1
    mov.w @r1,r0
    mov #-1,r2
    mov.w r2,@r1                   ! the board ignores SH stores
    mov.l comm,r1
    mov.w r0,@r1
idle:
    bra idle
    nop
    .align 2
control: .long 0x20004000
.ifdef SLAVE
cart:    .long 0x23c00040          ! cache-through cart mirror
comm:    .long 0x20004022
    .org 0x400
.else
cart:    .long 0x02000040          ! cached area
comm:    .long 0x20004020
    .org 0x800
.endif
