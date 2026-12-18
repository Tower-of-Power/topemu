; SPDX-License-Identifier: MPL-2.0
; The console-side start-up routine of the ELF cartridge (issue #425), written from the
; behaviour in the header of crates/top-a2600/src/cart/elf.rs, section 7. The 6507 copies
; it into RIOT RAM at $80 (49 bytes, 245 cycles) and runs it from there while the Arm starts:
; it waits 63 lines, raises VSYNC for three of them, polls $FFFF until the cartridge answers
; zero and jumps to $1000. ca65 assembles it with `ld65 -C overblank.cfg`; the 49 bytes are
; checked against `OVERBLANK` in the Rust sources by the loader tests.
        .setcpu "6502"
VSYNC   = $00
WSYNC   = $02
NOFUNC  = $2D                   ; a TIA address with no function: nothing is heard
TABLE   = $E0                   ; 32 bytes of RIOT RAM read as nibbles

        .segment "CODE"
start:
        ldy #0                  ; $80  2 cycles
        lda TABLE               ; $82  3
pass:
        sta WSYNC               ; $84  begin a line
        sta NOFUNC              ; $86  3
        tya                     ; $88  2
        lsr a                   ; $89  2   carry = Y & 1
        tax                     ; $8A  2
        lda TABLE,x             ; $8B  4   byte Y / 2
        bcc even                ; $8D  3/2
        lsr a                   ; $8F  odd Y: the high nibble
        lsr a
        lsr a
        lsr a
even:
        iny                     ; $93  2
        cpy #$1D                ; $94  2
        bne :+                  ; $96  3/2
        ldx #2                  ; $98  VSYNC on
        stx VSYNC               ; $9A
:
        cpy #$20                ; $9C  2
        bne :+                  ; $9E  3/2
        ldx #0                  ; $A0  VSYNC off
        stx VSYNC               ; $A2
:
        cpy #$3F                ; $A4  2
        bne pass                ; $A6  3/2   63 passes
        nop                     ; $A8  the poll starts at $A9
poll:
        lda $FFFF               ; $A9  4: the cartridge answers non-zero until it is ready
        bne poll                ; $AC  the branch whose fetch ends the cartridge's drive
        jmp $1000               ; $AE  3
