; SPDX-License-Identifier: MPL-2.0
; TopEmu 5200 monitor. README.md defines the cartridge ABI.
.setcpu "6502"

IRQ_SHADOW  = $00
FRAME_HI    = $01
FRAME_LO    = $02
CRITICAL    = $03
ATTRACT     = $04
LIST_LO     = $05
LIST_HI     = $06
DMA_SHADOW  = $07
COLORS      = $08
POTS        = $11
CLEAR_PTR   = POTS             ; startup borrows two pot shadows

VIRQ        = $0200
VVBI        = $0202
VDEFERRED   = $0204
VDLI        = $0206
VKEY        = $0208
VKEY_CONT   = $020A
VBREAK      = $020C
VBRK        = $020E
VSER_IN     = $0210
VSER_NEED   = $0212
VSER_DONE   = $0214
VTIMER1     = $0216
VTIMER2     = $0218
VTIMER4     = $021A

GTIA        = $C000
COLPM0      = GTIA + $12
COLPF0      = GTIA + $16

ANTIC       = $D400
DMACTL      = ANTIC + $00
DLISTL      = ANTIC + $02
DLISTH      = ANTIC + $03
CHBASE      = ANTIC + $09
WSYNC       = ANTIC + $0A
NMIEN       = ANTIC + $0E
NMIST       = ANTIC + $0F
NMIRES      = ANTIC + $0F

POKEY       = $E800
KBCODE      = POKEY + $09
POTGO       = POKEY + $0B
IRQST       = POKEY + $0E
IRQEN       = POKEY + $0E
SKCTL       = POKEY + $0F

CART_TITLE  = $BFE8
CART_YEAR   = $BFFC
CART_START  = $BFFE
SCREEN_LIST = $2000
BITMAP      = $3000
TITLE_ROW   = $3C80
CAPTION_ROW = $3C94
BITMAP_STRIDE = 40
ART_WIDTH   = 8                ; packed bytes per row
ART_HEIGHT  = 20
ART_LEFT    = (BITMAP_STRIDE - ART_WIDTH) / 2
ART_LAST    = BITMAP + (ART_HEIGHT - 1) * BITMAP_STRIDE + ART_LEFT

.include "font.inc"

.segment "IRQ"
irq:
    jmp (VIRQ)

; IRQST is active low. BIT makes serial input, BREAK and keyboard
; available from a single read. Serial complete is a live status bit.
irq_dispatch:
    pha
    lda #$20
    bit IRQST
    beq serial_in
    bpl break_key
    bvc keyboard
    lda #$10
    bit IRQST
    beq serial_need
    lda #$08
    bit IRQ_SHADOW
    beq timers
    bit IRQST
    beq serial_done
timers:
    lda IRQST
    lsr a
    bcc timer1
    lsr a
    bcc timer2
    lsr a
    bcc timer4
    jmp brk_or_spurious

.macro acknowledge keep, vector
    lda IRQ_SHADOW
    and #keep
    sta IRQEN
    lda IRQ_SHADOW
    sta IRQEN
    jmp (vector)
.endmacro

serial_in:   acknowledge $DF, VSER_IN
break_key:   acknowledge $7F, VBREAK
keyboard:    acknowledge $BF, VKEY
serial_need: acknowledge $EF, VSER_NEED
serial_done: acknowledge $F7, VSER_DONE
timer1:      acknowledge $FE, VTIMER1
timer2:      acknowledge $FD, VTIMER2
timer4:      acknowledge $FB, VTIMER4

.segment "MONITOR"
exit_yxa:
    pla
    tay
exit_xa:
    pla
    tax
exit_a:
    pla
exit_rti:
    rti

vbi:
    pha
    txa
    pha
    tya
    pha
vbi_saved:
    inc FRAME_LO
    bne @check_critical
    inc ATTRACT
    inc FRAME_HI
@check_critical:
    lda CRITICAL
    bne exit_yxa
    lda LIST_HI
    sta DLISTH
    lda LIST_LO
    sta DLISTL
    lda DMA_SHADOW
    sta DMACTL

    ldx #8
    lda ATTRACT
    bpl @color
    jmp attract_colors
@color:
    lda COLORS,x
    sta COLPM0,x
    dex
    bpl @color

vbi_pots:
    ldx #7
@pot:
    lda POKEY,x
    sta POTS,x
    dex
    bpl @pot
    sta POTGO
    jmp (VDEFERRED)

; Normal software reset can enter with video active. Disable NMIs before
; clearing the memory used by the old handlers. The diagnostic path skips this.
normal_reset:
    lda #0
    sta NMIEN
    jmp clear_prepare

    .res $FD02 - $FCB2 - (* - exit_yxa), $FF
keypad:
    txa
    pha
    tya
    pha
    lda KBCODE
    and #$1E
    lsr a
    tax
    lda key_table,x
    jmp (VKEY_CONT)
key_table:
    .byte $FF, 11, 0, 10, 14, 9, 8, 7, 13, 6, 5, 4, 12, 3, 2, 1

reset:
    sei
    cld
    ldx #$FF
    txs
    lda CART_YEAR+1
    cmp #$FF
    bne normal_reset
    jmp (CART_START)

; Cartridges relocate these routines. Branches inside the copied ranges are
; relative, and subroutine calls go to ROM outside the copied ranges.
clear_prepare:
    inx
    txa
@clear:
    sta ANTIC,x
    sta GTIA,x
    sta POKEY,x
    sta $00,x
    inx
    bne @clear

prepare_screen:
    lda #>font
    jsr prepare_video
    ldx #11
@vectors:
    lda default_vectors,x
    sta VIRQ,x
    dex
    bpl @vectors
    lda #$3C                  ; clear_prepare + $21
    sta CLEAR_PTR+1
    lda #0
    sta CLEAR_PTR
    ldx #$0C                  ; clear_prepare + $29
    tay                       ; A is still zero, both the fill value and initial Y
@clear_page:
    sta (CLEAR_PTR),y
    iny
    bne @clear_page
    dec CLEAR_PTR+1
    dex
    bpl @clear_page

; clear_prepare + $35 can be replaced with RTS to end before drawing.
draw_screen:
    cld
    ldx #display_list_end-display_list-1
@list:
    lda display_list,x
    sta SCREEN_LIST,x
    dex
    bpl @list
    bmi draw_art              ; X = $FF after copying the list
    .res $A0 - (* - prepare_screen), $EA

draw_art:
    lda #<ART_LAST
    sta CLEAR_PTR
    lda #>ART_LAST
    sta CLEAR_PTR+1
    ldx #ART_WIDTH*ART_HEIGHT-1
@art_row:
    ldy #ART_WIDTH-1
@art_byte:
    lda boot_art,x
    sta (CLEAR_PTR),y
    dex
    dey
    bpl @art_byte
    cpx #$FF
    beq @art_done
    sec
    lda CLEAR_PTR
    sbc #BITMAP_STRIDE
    sta CLEAR_PTR
    bcs @art_row
    dec CLEAR_PTR+1
    bcc @art_row

@art_done:
    lda #<SCREEN_LIST
    sta LIST_LO
    lda #>SCREEN_LIST
    sta LIST_HI
    lda #$22
    sta DMA_SHADOW
    bne copy_titles
    .res $121 - (* - prepare_screen), $EA

copy_titles:
    ldx #19
@row:
    lda caption,x             ; prepare_screen + $124 holds this operand
    sta CAPTION_ROW,x
    lda CART_TITLE,x
    sta TITLE_ROW,x
    dex
    bpl @row

copy_year:                   ; prepare_screen + $132 through $13D
    lda CART_YEAR
    sta CAPTION_ROW+12
    lda CART_YEAR+1
    sta CAPTION_ROW+13
    lda #$0F
    sta COLORS+5
    lda #$C0
    sta NMIEN
    lda #$02
    sta SKCTL
@wait:
    cpx FRAME_LO              ; X = $FF from the title copy
    bne @wait
hand_off:
    jmp (CART_START)

.segment "DEFAULTS"
default_vectors:
    .word irq_dispatch, vbi, exit_yxa, dli, keypad, exit_yxa

.segment "DLI"
dli:
    pha
    txa
    pha
    tya
    pha
    ldx COLORS
    ldy #114
@line:
    cpx #$10
    bcs @draw_line
    ldx #$FE
@draw_line:
    stx WSYNC
    stx COLPF0
    dex
    dex
    dey
    bne @line
    inc COLORS
    lda COLORS
    cmp #$11
    bcs @done
    lda #$10
    sta COLORS
@done:
    jmp exit_yxa

.segment "SUPPORT"
; No extra stack traffic. These paths take 16 and 17 cycles respectively
; from the hardware target to the first instruction of the RAM handler.
nmi:
    bit NMIST
    sta NMIRES
    bmi @display
    bvc @done
    jmp (VVBI)
@display:
    jmp (VDLI)
@done:
    rti

brk_or_spurious:
    txa
    pha
    tsx
    inx
    inx
    inx
    lda $0100,x              ; saved processor status, wrapping in page one
    and #$10
    beq @spurious
    jmp (VBRK)
@spurious:
    jmp exit_xa

attract_colors:
    lda #$80
    sta ATTRACT
@color:
    lda COLORS,x
    eor FRAME_HI
    and #$F6
    sta COLPM0,x
    dex
    bpl @color
    jmp vbi_pots

prepare_video:
    ldx #0
    stx NMIEN
    stx DMACTL
    sta CHBASE
    rts

display_list:
    .byte $70, $F0             ; second blank mode line requests DLI
    .byte $70, $70, $70, $70
    .byte $4D                  ; 40-byte, four-color bitmap, doubled scanlines
    .word BITMAP
    .repeat ART_HEIGHT-1
        .byte $0D
    .endrepeat
    .byte $70, $70
    .byte $47                  ; two doubled-height text rows
    .word TITLE_ROW
    .byte $07
    .byte $41
    .word SCREEN_LIST
display_list_end:

caption:
    .repeat 20, column
        .byte .strat("  TOPEMU    00      ", column) - $20 + $40
    .endrepeat

.include "art.inc"

.segment "TRAILER"
    .byte $00
    .word nmi, reset, irq

.assert irq_dispatch = $FC03, lderror, "IRQ dispatcher moved"
.assert exit_xa = $FCB4, lderror, "X/A interrupt exit moved"
.assert exit_a = $FCB6, lderror, "A interrupt exit moved"
.assert exit_rti = $FCB7, lderror, "RTI entry moved"
.assert vbi = $FCB8, lderror, "VBI entry moved"
.assert vbi_saved = $FCBD, lderror, "VBI saved-register entry moved"
.assert keypad = $FD02, lderror, "keypad entry moved"
.assert key_table = $FD13, lderror, "keypad table moved"
.assert reset = $FD23, lderror, "reset entry moved"
.assert clear_prepare = $FD32, lderror, "clear/prepare moved"
.assert prepare_screen = $FD42, lderror, "prepare/screen moved"
.assert draw_screen = $FD67, lderror, "clear/prepare patch point moved"
.assert copy_titles = $FE63, lderror, "caption operand moved"
.assert copy_year = $FE74, lderror, "year patch region moved"
.assert hand_off = $FE92, lderror, "cartridge jump moved"
