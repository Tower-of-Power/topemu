; SPDX-License-Identifier: MPL-2.0
; Synthetic Neo Geo cartridge, M1 ROM of the ADPCM-B variant (recipe
; synthetic-adpcmb-v1): the same program with command 2 playing one ADPCM-B block.
        .equ    ADPCM_B, 1
        .include "sound.s"
