; SPDX-License-Identifier: MPL-2.0
.setcpu "6502"

boot_flag = $09
dosini    = $0c
status    = $30
coldst    = $0244
runad     = $02e0
initad    = $02e2
dcb       = $0300
dstats    = dcb + 3
sio       = $e459
buffer    = $0780
sentinel  = $ffff

.segment "BOOT"
    .byte 0, 3                  ; Disk boot flag and sector count
    .word $0600, load           ; Load address and DOSINI
    clc                         ; OS boot continuation at load address + 6
    rts

load:
    cld
    tsx
    stx boot_sp
    lda #0
    sta coldst
    lda boot_flag
    ora #1
    sta boot_flag
    lda #<return
    sta dosini
    lda #>return
    sta dosini+1

    lda #<sentinel
    sta runad
    sta runad+1
    sta initad
    sta initad+1

segment:
    jsr next_byte
    sta put_byte+1
    jsr next_byte
    sta put_byte+2
    jsr next_byte
    sta end_address
    jsr next_byte
    sta end_address+1
    jsr next_byte
    sta last_segment

    lda runad
    and runad+1
    cmp #<sentinel
    bne copy
    lda put_byte+1
    sta runad
    lda put_byte+2
    sta runad+1

copy:
    jsr next_byte
put_byte:
    sta $ffff                   ; Operand is the current destination
    lda put_byte+1
    cmp end_address
    bne advance
    lda put_byte+2
    cmp end_address+1
    beq copied
advance:
    inc put_byte+1
    bne copy
    inc put_byte+2
    jmp copy

copied:
    lda initad
    and initad+1
    cmp #<sentinel
    beq next_segment
    ldy #1
    lda last_segment
    beq init
    ldy #3
init:
    ldx #$10
    lda #$03
    pha
    lda #0
    plp
    jsr call_init
    cld
    lda #<sentinel
    sta initad
    sta initad+1

next_segment:
    lda last_segment
    bne run
    jmp segment
run:
    lda #1
    sta status
    ldx #$20
    ldy #3
    lda #$03
    pha
    plp
    jmp (runad)

call_init:
    jmp (initad)

next_byte:
    ldx cursor
    bpl buffered
    ldx #11
request:
    lda read_dcb,x
    sta dcb,x
    dex
    bpl request
    jsr sio
    lda dstats
    bmi failed
    inc sector
    bne sector_ready
    inc sector+1
sector_ready:
    ldx #0
buffered:
    lda buffer,x
    inx
    stx cursor
return:
    rts

failed:
    ldx boot_sp
    txs
    sec
    rts

boot_sp:      .byte 0
cursor:       .byte 128
last_segment: .byte 0
end_address:  .word 0
read_dcb:
    .byte $31, 1, $52, $40     ; Disk, unit 1, read, peripheral-to-host
    .word buffer
    .byte $0f, 0               ; Timeout and reserved byte
    .word 128
sector:
    .word 4                    ; Boot occupies sectors 1–3
