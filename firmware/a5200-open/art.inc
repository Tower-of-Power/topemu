; SPDX-License-Identifier: MPL-2.0
; 32 color clocks wide. 0 is background, 1 the DLI gradient, 2 white.
.macro art_row pixels
    .local packed
    .assert .strlen(pixels) = ART_WIDTH * 4, error, "artwork row width"
    .repeat ART_WIDTH, cell
        packed .set 0
        .repeat 4, pixel
            packed .set packed * 4 + .strat(pixels, cell*4+pixel) - '0'
        .endrepeat
        .byte packed
    .endrepeat
.endmacro

; A stepped tower with a beacon, two stars and a flared base.
boot_art:
    art_row "00000000000000022000000000000000"
    art_row "00000000000000222200000000000000"
    art_row "00000200000000022000000000000000"
    art_row "00002220000000011000000000000000"
    art_row "00000200000011111111000000000000"
    art_row "00000000000111111111100000000000"
    art_row "00000000001122011022110000200000"
    art_row "00000000001122011022110002220000"
    art_row "00000000001122011022110000200000"
    art_row "00000000001111111111110000000000"
    art_row "00000000000011111111000000000000"
    art_row "00000000000011222211000000000000"
    art_row "00000000000011200211000000000000"
    art_row "00000000000011222211000000000000"
    art_row "00000000000111111111100000000000"
    art_row "00000000001111222211110000000000"
    art_row "00000000111111222211111100000000"
    art_row "00000001111111111111111110000000"
    art_row "00000000000000000000000000000000"
    art_row "00002222222222222222222222220000"
.assert * - boot_art = ART_WIDTH * ART_HEIGHT, error, "artwork height"
