; SPDX-License-Identifier: MPL-2.0
; Include after layout.inc. The fixture supplies cart_start.
        org CART_BASE
        db " LICENSED BY SNK CORPORATION"
        dd cart_start
        dw 0                   ; Development catalogue ID
        db 0,10h               ; Revision, Color flag
        db "TOPEMU HELLO"      ; 12-byte title
        db 16 dup (0)
