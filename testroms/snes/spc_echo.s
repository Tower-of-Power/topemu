; SPDX-License-Identifier: MPL-2.0
; Minimal SPC700 fixture template assembled by wla-spc700 + wlalink (-b).
; Uploaded to ARAM $0200 by the 65C816 host template through the S-SMP IPL
; protocol ($2140-$2143) and executed from $0200.
;
; Contract with the 65C816 host:
;   - Computes $17 + $43 = $5A and writes $5A to APUIO1 ($F5).
;   - Publishes sentinel $A5 to APUIO0 ($F4) after $F5 is written.
;   - Parks in an infinite branch loop.

.MEMORYMAP
    DEFAULTSLOT 0
    SLOTSIZE $0100
    SLOT 0 $0200
.ENDME

.ROMBANKMAP
    BANKSTOTAL 1
    BANKSIZE $0100
    BANKS 1
.ENDRO

.BANK 0 SLOT 0
.ORGA $0200

spc_entry:
    clrp                        ; Direct page = $0000.
    mov x, #$EF
    mov sp, x                   ; Reset stack pointer to top of page 1.
    mov a, #$17
    clrc
    adc a, #$43                 ; A = $5A.
    mov $F5, a                  ; Publish computed byte on APUIO1 ($2141).
    mov a, #$A5
    mov $F4, a                  ; Publish completion echo on APUIO0 ($2140).
spc_halt:
    bra spc_halt
