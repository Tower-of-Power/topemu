; SPDX-License-Identifier: MPL-2.0
        cpu 93c141
        maxmode on
        include "layout.inc"

        org 0ff0000h
reset:
        di
        ld xsp,STACK_TOP
        ; Set up the chip selects before reading the cartridge header.
        ldb (03ch),020h             ; CS0 base and mask
        ldb (03dh),0ffh
        ldb (03eh),080h             ; CS1 base and mask
        ldb (03fh),07fh
        ldb (05ch),0ffh             ; CS2 base and mask
        ldb (05dh),0ffh
        ldb (068h),017h             ; CS0/CS1 enabled, byte bus, no waits
        ldb (069h),017h
        ldb (06ah),010h             ; Keep the CS2 reset mapping
        ldb (MAILBOX),RESULT_PENDING
        ld xwa,(CART_ENTRY)
        jp (xwa)

        org 0ffff00h
        dd reset                   ; Three reset PC bytes, followed by zero padding
