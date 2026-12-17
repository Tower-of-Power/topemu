; SPDX-License-Identifier: MPL-2.0
; Data-only WD bank: the bank number in the first byte, and again at offset
; $80 so a window shows it past the 128 bytes the RAM ports overlay.
.segment "CODE"
    .byte BANKID
    .res $7F, $EA
    .byte BANKID
