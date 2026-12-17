; SPDX-License-Identifier: MPL-2.0
        cpu 93c141
        maxmode on
        include "layout.inc"
        include "cart-header.inc"

cart_start:
        ldb (MAILBOX),RESULT_PASS
finished:
        jr finished
