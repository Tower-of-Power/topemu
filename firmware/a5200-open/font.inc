; SPDX-License-Identifier: MPL-2.0
; Original six-pixel lettering, centered in eight-pixel ANTIC cells.
; The six row masks start one row down. The extra row is for descenders.
.macro letter r1, r2, r3, r4, r5, r6, descent
    .byte 0, r1 << 1, r2 << 1, r3 << 1, r4 << 1, r5 << 1, r6 << 1
    .ifblank descent
        .byte 0
    .else
        .byte descent << 1
    .endif
.endmacro

.segment "FONT"
font:
    ; $00–$0F
    letter $00,$00,$00,$00,$00,$00   ; space
    letter $0C,$0C,$0C,$0C,$00,$0C   ; !
    letter $1B,$1B,$12,$00,$00,$00   ; "
    letter $12,$3F,$12,$12,$3F,$12   ; #
    letter $0C,$1F,$38,$1E,$07,$3E,$0C ; $
    letter $31,$32,$04,$08,$13,$23   ; %
    letter $1C,$36,$1C,$33,$36,$1B   ; &
    letter $0C,$0C,$08,$00,$00,$00   ; '
    letter $06,$0C,$18,$18,$0C,$06   ; (
    letter $18,$0C,$06,$06,$0C,$18   ; )
    letter $0C,$2D,$1E,$2D,$0C,$00   ; *
    letter $00,$0C,$0C,$3F,$0C,$0C   ; +
    letter $00,$00,$00,$00,$0C,$0C,$08 ; ,
    letter $00,$00,$00,$3F,$00,$00   ; -
    letter $00,$00,$00,$00,$0C,$0C   ; .
    letter $03,$06,$0C,$18,$30,$20   ; /

    ; $10–$20
    letter $1E,$33,$37,$3B,$33,$1E   ; 0
    letter $0C,$1C,$0C,$0C,$0C,$3F   ; 1
    letter $1E,$33,$06,$0C,$18,$3F   ; 2
    letter $3E,$03,$0E,$03,$33,$1E   ; 3
    letter $06,$0E,$1E,$36,$3F,$06   ; 4
    letter $3F,$30,$3E,$03,$33,$1E   ; 5
    letter $0F,$18,$3E,$33,$33,$1E   ; 6
    letter $3F,$03,$06,$0C,$18,$18   ; 7
    letter $1E,$33,$1E,$33,$33,$1E   ; 8
    letter $1E,$33,$33,$1F,$06,$3C   ; 9
    letter $00,$0C,$0C,$00,$0C,$0C   ; :
    letter $00,$0C,$0C,$00,$0C,$0C,$08 ; ;
    letter $06,$0C,$18,$30,$18,$0C   ; <
    letter $00,$00,$3F,$00,$3F,$00   ; =
    letter $18,$0C,$06,$03,$06,$0C   ; >
    letter $1E,$33,$06,$0C,$00,$0C   ; ?
    letter $1E,$33,$3B,$3B,$30,$1F   ; @

    ; $21–$3F
    letter $0C,$1E,$33,$3F,$33,$33   ; A
    letter $3E,$33,$3E,$33,$33,$3E   ; B
    letter $1F,$30,$30,$30,$30,$1F   ; C
    letter $3C,$36,$33,$33,$36,$3C   ; D
    letter $3F,$30,$3E,$30,$30,$3F   ; E
    letter $3F,$30,$3E,$30,$30,$30   ; F
    letter $1F,$30,$37,$33,$33,$1F   ; G
    letter $33,$33,$3F,$33,$33,$33   ; H
    letter $3F,$0C,$0C,$0C,$0C,$3F   ; I
    letter $0F,$03,$03,$03,$33,$1E   ; J
    letter $33,$36,$3C,$3C,$36,$33   ; K
    letter $30,$30,$30,$30,$30,$3F   ; L
    letter $33,$3F,$3F,$33,$33,$33   ; M
    letter $33,$3B,$3B,$37,$37,$33   ; N
    letter $1E,$33,$33,$33,$33,$1E   ; O
    letter $3E,$33,$33,$3E,$30,$30   ; P
    letter $1E,$33,$33,$33,$36,$1F   ; Q
    letter $3E,$33,$33,$3E,$36,$33   ; R
    letter $1F,$30,$1E,$03,$03,$3E   ; S
    letter $3F,$0C,$0C,$0C,$0C,$0C   ; T
    letter $33,$33,$33,$33,$33,$1E   ; U
    letter $33,$33,$33,$33,$1E,$0C   ; V
    letter $33,$33,$33,$3F,$3F,$12   ; W
    letter $33,$33,$1E,$1E,$33,$33   ; X
    letter $33,$33,$1E,$0C,$0C,$0C   ; Y
    letter $3F,$03,$06,$0C,$18,$3F   ; Z
    letter $1E,$18,$18,$18,$18,$1E   ; [
    letter $30,$18,$0C,$06,$03,$01   ; backslash
    letter $1E,$06,$06,$06,$06,$1E   ; ]
    letter $0C,$1E,$33,$00,$00,$00   ; ^
    letter $00,$00,$00,$00,$00,$00,$3F ; _

    ; $40–$5F. Line graphics extend to cell boundaries.
    .byte $00,$66,$FF,$FF,$7E,$3C,$18,$00 ; heart
    .byte $18,$18,$18,$1F,$1F,$18,$18,$18 ; tee right
    .byte $03,$03,$03,$03,$03,$03,$03,$03 ; right edge
    .byte $18,$18,$18,$F8,$F8,$00,$00,$00 ; bottom-right corner
    .byte $18,$18,$18,$F8,$F8,$18,$18,$18 ; tee left
    .byte $00,$00,$00,$F8,$F8,$18,$18,$18 ; top-right corner
    .byte $01,$03,$06,$0C,$18,$30,$60,$C0 ; rising diagonal
    .byte $80,$C0,$60,$30,$18,$0C,$06,$03 ; falling diagonal
    .byte $01,$03,$07,$0F,$1F,$3F,$7F,$FF ; lower-right triangle
    .byte $00,$00,$00,$00,$0F,$0F,$0F,$0F ; lower-right block
    .byte $80,$C0,$E0,$F0,$F8,$FC,$FE,$FF ; lower-left triangle
    .byte $0F,$0F,$0F,$0F,$00,$00,$00,$00 ; upper-right block
    .byte $F0,$F0,$F0,$F0,$00,$00,$00,$00 ; upper-left block
    .byte $FF,$FF,$00,$00,$00,$00,$00,$00 ; top edge
    .byte $00,$00,$00,$00,$00,$00,$FF,$FF ; bottom edge
    .byte $00,$00,$00,$00,$F0,$F0,$F0,$F0 ; lower-left block
    .byte $18,$3C,$18,$66,$FF,$66,$18,$3C ; club
    .byte $00,$00,$00,$1F,$1F,$18,$18,$18 ; top-left corner
    .byte $00,$00,$00,$FF,$FF,$00,$00,$00 ; horizontal bar
    .byte $18,$18,$18,$FF,$FF,$18,$18,$18 ; cross
    .byte $00,$3C,$7E,$7E,$7E,$7E,$3C,$00 ; circle
    .byte $00,$00,$00,$00,$FF,$FF,$FF,$FF ; lower half
    .byte $C0,$C0,$C0,$C0,$C0,$C0,$C0,$C0 ; left edge
    .byte $00,$00,$00,$FF,$FF,$18,$18,$18 ; tee down
    .byte $18,$18,$18,$FF,$FF,$00,$00,$00 ; tee up
    .byte $F0,$F0,$F0,$F0,$F0,$F0,$F0,$F0 ; left half
    .byte $18,$18,$18,$1F,$1F,$00,$00,$00 ; bottom-left corner
    .byte $7E,$42,$52,$5A,$46,$42,$7E,$00 ; escape
    .byte $18,$3C,$7E,$18,$18,$18,$18,$00 ; up
    .byte $00,$18,$18,$18,$18,$7E,$3C,$18 ; down
    .byte $00,$10,$30,$7E,$7E,$30,$10,$00 ; left
    .byte $00,$08,$0C,$7E,$7E,$0C,$08,$00 ; right

    ; $60–$7F
    .byte $00,$18,$3C,$7E,$7E,$3C,$18,$00 ; diamond
    letter $00,$1E,$03,$1F,$33,$1F   ; a
    letter $30,$30,$3E,$33,$33,$3E   ; b
    letter $00,$1F,$30,$30,$30,$1F   ; c
    letter $03,$03,$1F,$33,$33,$1F   ; d
    letter $00,$1E,$33,$3F,$30,$1F   ; e
    letter $0E,$18,$18,$3E,$18,$18   ; f
    letter $00,$00,$1F,$33,$33,$1F,$03 ; g
    letter $30,$30,$3E,$33,$33,$33   ; h
    letter $0C,$00,$1C,$0C,$0C,$1E   ; i
    letter $06,$00,$0E,$06,$06,$06,$3C ; j
    letter $30,$30,$33,$36,$3C,$33   ; k
    letter $18,$18,$18,$18,$18,$0E   ; l
    letter $00,$36,$3F,$3F,$33,$33   ; m
    letter $00,$3E,$33,$33,$33,$33   ; n
    letter $00,$1E,$33,$33,$33,$1E   ; o
    letter $00,$00,$3E,$33,$33,$3E,$30 ; p
    letter $00,$00,$1F,$33,$33,$1F,$03 ; q
    letter $00,$37,$38,$30,$30,$30   ; r
    letter $00,$1F,$30,$1E,$03,$3E   ; s
    letter $18,$18,$3F,$18,$18,$0F   ; t
    letter $00,$33,$33,$33,$33,$1F   ; u
    letter $00,$33,$33,$33,$1E,$0C   ; v
    letter $00,$33,$33,$3F,$3F,$12   ; w
    letter $00,$33,$1E,$0C,$1E,$33   ; x
    letter $00,$00,$33,$33,$33,$1F,$3E ; y
    letter $00,$3F,$06,$0C,$18,$3F   ; z
    .byte $18,$3C,$7E,$FF,$FF,$66,$18,$3C ; spade
    .byte $18,$18,$18,$18,$18,$18,$18,$18 ; vertical line
    .byte $00,$3C,$66,$60,$68,$7C,$38,$10 ; clear screen
    .byte $00,$12,$32,$7E,$7E,$32,$12,$00 ; delete back
    .byte $00,$48,$4C,$7E,$7E,$4C,$48,$00 ; tab
.assert * - font = 128 * 8, error, "font size"
