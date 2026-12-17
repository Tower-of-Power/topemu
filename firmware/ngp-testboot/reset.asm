; SPDX-License-Identifier: MPL-2.0
        cpu 93c141
        maxmode on
        include "layout.inc"

        org 0ff0000h
reset:
        di
        ld xsp,STACK_TOP
        ldb (MAILBOX),RESULT_PENDING
        ld xwa,(CART_ENTRY)
        jp (xwa)

        org 0ffff00h
        dd reset                   ; Three reset PC bytes, followed by zero padding
