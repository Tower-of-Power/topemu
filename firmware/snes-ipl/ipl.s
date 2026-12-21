; SPDX-License-Identifier: MPL-2.0
; TopEmu open IPL, derived from the public S-SMP protocol in top-spc700.
.MEMORYMAP
    DEFAULTSLOT 0
    SLOTSIZE $0040
    SLOT 0 $FFC0
.ENDME

.ROMBANKMAP
    BANKSTOTAL 1
    BANKSIZE $0040
    BANKS 1
.ENDRO

.BANK 0 SLOT 0
.ORGA $FFC0

reset:
    mov x, #$EF
    mov sp, x
    mov x, #0
    mov a, x
    mov y, #120
clear:
    mov (x)+, a
    mov (x)+, a
    dbnz y, clear
    mov $F4, #$AA
    mov $F5, #$BB
kick:
    cmp $F4, #$CC
    bne kick

header:
    movw ya, $F6
    movw $00, ya
    mov y, #0
    mov x, $F5
    mov $F4, $F4
    beq execute
first:
    cmp y, $F4
    bne first
receive:
    mov a, $F5
    mov [$00]+y, a
    mov $F4, y
    inc y
    bne poll
    inc $01
poll:
    cmp y, $F4
    beq receive
    bpl poll
    bra header
execute:
    .DB $1F                    ; JMP [$0000+X]
    .DW $0000

.ORGA $FFFE
    .DW reset
