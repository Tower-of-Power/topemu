; SPDX-License-Identifier: MPL-2.0
; DMG compatibility colourisation fact tables for open CGB/AGB boot ROMs (#804).
;
; Authored strictly from firmware/gb-boot/README.md (R-BOOT #766):
; - 33 deduplicated 4-colour RGB555 palettes (264 bytes)
; - 51 (BG0, OBJ0, OBJ1) palette configurations (153 bytes)
; - 65 unambiguous automatic title-checksum selectors (130 bytes)
; - 29 fourth-byte ($0137) collision selectors (87 bytes)
; - 12 exact manual button combinations with splash preview colours (72 bytes)

DEF DEFAULT_PALETTE_CFG EQU 49 ; 1C/3 (slot $00 default)
DEF AUTO_TABLE_COUNT EQU 65
DEF COLLISION_TABLE_COUNT EQU 29
DEF MANUAL_TABLE_COUNT EQU 12

; 33 unique 4-colour RGB555 palettes (4 x little-endian 16-bit words = 8 bytes each).
PaletteTable:
    dw $7fff, $42b5, $3dc8, $0000 ; pal  0
    dw $7fff, $01df, $0112, $0000 ; pal  1
    dw $7fff, $7eeb, $001f, $7c00 ; pal  2
    dw $4fff, $7ed2, $3a4c, $1ce0 ; pal  3
    dw $231f, $035f, $00f2, $0009 ; pal  4
    dw $7fff, $421f, $1cf2, $0000 ; pal  5
    dw $03ed, $7fff, $255f, $0000 ; pal  6
    dw $7fff, $7fff, $7e8c, $7c00 ; pal  7
    dw $7fff, $32bf, $00d0, $0000 ; pal  8
    dw $036a, $021f, $03ff, $7fff ; pal  9
    dw $7fff, $03ef, $01d6, $0000 ; pal 10
    dw $7fff, $03ea, $011f, $0000 ; pal 11
    dw $7fff, $027f, $001f, $0000 ; pal 12
    dw $7fff, $03ff, $001f, $0000 ; pal 13
    dw $7e74, $03ff, $0180, $0000 ; pal 14
    dw $299f, $001a, $000c, $0000 ; pal 15
    dw $7c00, $7fff, $3fff, $7e00 ; pal 16
    dw $67ff, $77ac, $1a13, $2d6b ; pal 17
    dw $7fff, $7e8c, $7c00, $0000 ; pal 18
    dw $7ed6, $4bff, $2175, $0000 ; pal 19
    dw $0000, $7fff, $421f, $1cf2 ; pal 20
    dw $7fff, $3fff, $7e00, $001f ; pal 21
    dw $7fff, $6e31, $454a, $0000 ; pal 22
    dw $7fff, $1bef, $0200, $0000 ; pal 23
    dw $7fff, $03e0, $0206, $0120 ; pal 24
    dw $0000, $4200, $037f, $7fff ; pal 25
    dw $03ff, $001f, $000c, $0000 ; pal 26
    dw $7fff, $5294, $294a, $0000 ; pal 27
    dw $53ff, $4a5f, $7e52, $0000 ; pal 28
    dw $639f, $4279, $15b0, $04cb ; pal 29
    dw $7fff, $03ff, $012f, $0000 ; pal 30
    dw $7fff, $033f, $0193, $0000 ; pal 31
    dw $7fff, $1bef, $6180, $0000 ; pal 32

; 51 colourisation configurations: (BG0 palette idx, OBJ0 palette idx, OBJ1 palette idx).
ConfigTable:
    db  0,  1,  0 ; cfg  0: 00/1
    db  0,  1,  1 ; cfg  1: 00/3
    db  0,  1,  2 ; cfg  2: 00/5
    db  3,  4,  5 ; cfg  3: 01/5
    db  6,  7,  8 ; cfg  4: 02/5
    db  9,  7,  5 ; cfg  5: 03/5
    db 10,  5,  5 ; cfg  6: 04/3
    db 11, 11, 11 ; cfg  7: 05/0
    db 11,  5,  5 ; cfg  8: 05/3
    db 11, 11,  2 ; cfg  9: 05/4
    db 12, 12, 12 ; cfg 10: 06/0
    db 12,  5,  5 ; cfg 11: 06/3
    db 12, 12,  2 ; cfg 12: 06/4
    db 13, 13, 13 ; cfg 13: 07/0
    db 13, 13,  2 ; cfg 14: 07/4
    db 14, 14, 14 ; cfg 15: 08/0
    db 14, 15, 15 ; cfg 16: 08/3
    db 14, 15, 16 ; cfg 17: 08/5
    db 17,  1, 18 ; cfg 18: 09/5
    db 19, 20, 20 ; cfg 19: 0A/3
    db 18,  5, 18 ; cfg 20: 0B/1
    db 18, 18,  5 ; cfg 21: 0B/2
    db 18,  5, 21 ; cfg 22: 0B/5
    db 22, 22,  4 ; cfg 23: 0C/2
    db 22,  4,  4 ; cfg 24: 0C/3
    db 22,  4,  2 ; cfg 25: 0C/5
    db 22,  5, 22 ; cfg 26: 0D/1
    db 22,  5,  5 ; cfg 27: 0D/3
    db 22,  5,  8 ; cfg 28: 0D/5
    db 23,  5,  5 ; cfg 29: 0E/3
    db 23,  5, 18 ; cfg 30: 0E/5
    db  8, 18, 18 ; cfg 31: 0F/3
    db  8, 18, 23 ; cfg 32: 0F/5
    db  5, 23,  5 ; cfg 33: 10/1
    db  5, 23, 18 ; cfg 34: 10/5
    db  5, 24, 18 ; cfg 35: 11/5
    db  8,  8,  8 ; cfg 36: 12/0
    db  8, 23, 23 ; cfg 37: 12/3
    db  8, 23, 18 ; cfg 38: 12/5
    db 25, 25, 25 ; cfg 39: 13/0
    db 18, 26, 23 ; cfg 40: 14/5
    db  0,  8, 18 ; cfg 41: 15/5
    db 27, 27, 27 ; cfg 42: 16/0
    db 28, 28, 28 ; cfg 43: 17/0
    db 18,  5, 23 ; cfg 44: 18/5
    db 29,  8,  8 ; cfg 45: 19/3
    db 30, 18, 23 ; cfg 46: 1A/5
    db 31, 31, 31 ; cfg 47: 1B/0
    db 32,  5, 32 ; cfg 48: 1C/1
    db 32,  5,  5 ; cfg 49: 1C/3
    db 32,  5, 18 ; cfg 50: 1C/5

; 65 unambiguous automatic selectors: (gated title checksum, config idx).
AutoTable:
    db $00, 49 ; slot $00 -> 1C/3
    db $01, 32 ; slot $37 -> 0F/5
    db $0c, 36 ; slot $30 -> 12/0
    db $10, 32 ; slot $23 -> 0F/5
    db $14, 33 ; slot $16 -> 10/1
    db $15, 13 ; slot $1d -> 07/0
    db $16, 36 ; slot $02 -> 12/0
    db $17, 30 ; slot $22 -> 0E/5
    db $19, 11 ; slot $13 -> 06/3
    db $1d, 16 ; slot $10 -> 08/3
    db $29, 32 ; slot $31 -> 0F/5
    db $34,  6 ; slot $1b -> 04/3
    db $35, 36 ; slot $14 -> 12/0
    db $36,  5 ; slot $03 -> 03/5
    db $39, 31 ; slot $24 -> 0F/3
    db $3c, 21 ; slot $07 -> 0B/2
    db $3d,  8 ; slot $0a -> 05/3
    db $3e, 12 ; slot $0e -> 06/4
    db $3f, 49 ; slot $3f -> 1C/3
    db $43, 31 ; slot $2a -> 0F/3
    db $49, 17 ; slot $28 -> 08/5
    db $4b, 29 ; slot $20 -> 0E/3
    db $4e, 22 ; slot $29 -> 0B/5
    db $52, 32 ; slot $36 -> 0F/5
    db $58, 42 ; slot $0c -> 16/0
    db $59,  2 ; slot $11 -> 00/5
    db $5c, 17 ; slot $0b -> 08/5
    db $5d, 32 ; slot $3c -> 0F/5
    db $67, 36 ; slot $3e -> 12/0
    db $68, 32 ; slot $2b -> 0F/5
    db $69, 14 ; slot $12 -> 07/4
    db $6b, 25 ; slot $40 -> 0C/5
    db $6d, 32 ; slot $3d -> 0F/5
    db $6f, 47 ; slot $1c -> 1B/0
    db $70, 35 ; slot $0f -> 11/5
    db $71, 10 ; slot $39 -> 06/0
    db $75, 36 ; slot $18 -> 12/0
    db $86,  3 ; slot $34 -> 01/5
    db $88, 15 ; slot $01 -> 08/0
    db $8b, 30 ; slot $2d -> 0E/5
    db $8c,  0 ; slot $08 -> 00/1
    db $90, 29 ; slot $21 -> 0E/3
    db $92, 36 ; slot $09 -> 12/0
    db $95,  9 ; slot $19 -> 05/4
    db $97, 31 ; slot $1f -> 0F/3
    db $99, 36 ; slot $1a -> 12/0
    db $9a, 29 ; slot $35 -> 0E/3
    db $9c, 23 ; slot $3a -> 0C/2
    db $9d, 28 ; slot $38 -> 0D/5
    db $a2, 38 ; slot $27 -> 12/5
    db $a8,  3 ; slot $15 -> 01/5
    db $aa, 48 ; slot $17 -> 1C/1
    db $b7, 36 ; slot $33 -> 12/0
    db $bd, 29 ; slot $3b -> 0E/3
    db $c9, 18 ; slot $0d -> 09/5
    db $ce,  4 ; slot $2f -> 02/5
    db $d1,  4 ; slot $04 -> 02/5
    db $db, 13 ; slot $05 -> 07/0
    db $e0, 12 ; slot $2c -> 06/4
    db $e8, 39 ; slot $32 -> 13/0
    db $f0,  4 ; slot $2e -> 02/5
    db $f2, 14 ; slot $06 -> 07/4
    db $f6, 32 ; slot $26 -> 0F/5
    db $f7, 38 ; slot $25 -> 12/5
    db $ff, 10 ; slot $1e -> 06/0

; 29 fourth-byte collision selectors: (gated title checksum, [$0137] byte, config idx).
CollisionTable:
    db $0d, $52, 14 ; '$R' -> slot $4d -> 07/4
    db $0d, $45, 24 ; '$E' -> slot $5b -> 0C/3
    db $18, $4b, 25 ; '$K' -> slot $49 -> 0C/5
    db $18, $49, 49 ; '$I' -> slot $57 -> 1C/3
    db $27, $42, 17 ; '$B' -> slot $47 -> 08/5
    db $27, $4e, 30 ; '$N' -> slot $55 -> 0E/5
    db $28, $46, 29 ; '$F' -> slot $43 -> 0E/3
    db $28, $41, 39 ; '$A' -> slot $51 -> 13/0
    db $46, $45, 19 ; '$E' -> slot $42 -> 0A/3
    db $46, $52, 40 ; '$R' -> slot $50 -> 14/5
    db $61, $45, 20 ; '$E' -> slot $48 -> 0B/1
    db $61, $41, 30 ; '$A' -> slot $56 -> 0E/5
    db $66, $45,  6 ; '$E' -> slot $4a -> 04/3
    db $66, $4c, 49 ; '$L' -> slot $58 -> 1C/3
    db $6a, $4b, 25 ; '$K' -> slot $4b -> 0C/5
    db $6a, $49,  8 ; '$I' -> slot $59 -> 05/3
    db $a5, $41, 39 ; '$A' -> slot $44 -> 13/0
    db $a5, $52, 37 ; '$R' -> slot $52 -> 12/3
    db $b3, $42, 17 ; '$B' -> slot $41 -> 08/5
    db $b3, $55,  1 ; '$U' -> slot $4f -> 00/3
    db $b3, $52,  9 ; '$R' -> slot $5d -> 05/4
    db $bf, $20, 27 ; '$SP' -> slot $4c -> 0D/3
    db $bf, $43,  4 ; '$C' -> slot $5a -> 02/5
    db $c6, $41,  2 ; '$A' -> slot $45 -> 00/5
    db $c6, $20, 49 ; '$SP' -> slot $53 -> 1C/3
    db $d3, $52, 26 ; '$R' -> slot $46 -> 0D/1
    db $d3, $49, 41 ; '$I' -> slot $54 -> 15/5
    db $f4, $2d, 50 ; '$-' -> slot $4e -> 1C/5
    db $f4, $20,  6 ; '$SP' -> slot $5c -> 04/3

; 12 exact manual button overrides: (active-high mask, config idx, preview c1, preview c2).
; Mask bit order: 0=Right, 1=Left, 2=Up, 3=Down, 4=A, 5=B, 6=Select, 7=Start.
ManualTable:
    db $04, 36
    dw $531e, $00d0 ; Up -> 12/0
    db $14, 34
    dw $421f, $001c ; Up + A -> 10/5
    db $24, 45
    dw $2a14, $194d ; Up + B -> 19/3
    db $02, 44
    dw $7e8c, $7c00 ; Left -> 18/5
    db $12, 28
    dw $6e31, $454a ; Left + A -> 0D/5
    db $22, 42
    dw $4a52, $0000 ; Left + B -> 16/0
    db $08, 43
    dw $53ff, $7c1f ; Down -> 17/0
    db $18, 13
    dw $03ff, $001f ; Down + A -> 07/0
    db $28, 46
    dw $1fff, $00a7 ; Down + B -> 1A/5
    db $01,  7
    dw $1bef, $001f ; Right -> 05/0
    db $11, 49
    dw $1bef, $7c00 ; Right + A -> 1C/3
    db $21, 39
    dw $0000, $03ff ; Right + B -> 13/0
