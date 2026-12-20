; SPDX-License-Identifier: MPL-2.0
; Shared SNES 65C816 fixture definitions, WRAM result mailbox, and S-SMP IPL
; uploader. Included by lorom_template.s and hirom_template.s after defining:
;   SNES_MAP_MODE   ($20 for LoROM, $21 for HiROM)
;   SNES_ROM_SIZE   ($05 for 32 KiB, $06 for 64 KiB)
;   SNES_GAME_CODE  (4-byte ASCII extended-header game code)
;   SNES_TITLE      (21-byte space-padded ASCII internal title)
;
; WRAM result mailbox at $7E:0100 (mirrored at $00:0100, 16 bytes):
;   +$00..+$03  4B  ASCII magic "TOPS" (byte 0 'T' published last)
;   +$04        1B  Mailbox schema version ($01)
;   +$05        1B  Cartridge map mode byte ($20 LoROM, $21 HiROM)
;   +$06        1B  Status code ($00 = pass, non-zero = failure)
;   +$07        1B  Reserved ($00)
;   +$08        1B  65C816 arithmetic check result ($17 + $2B = $42)
;   +$09        1B  SPC700 handshake echo from APUIO0 ($A5)
;   +$0A        1B  SPC700 computed payload from APUIO1 ($5A)
;   +$0B        1B  Map-specific probe ($00 LoROM; $C0 HiROM from $C0:0000)
;   +$0C..+$0D  2B  Uploaded SPC700 blob length in bytes (little-endian)
;   +$0E..+$0F  2B  SPC700 ARAM load and entry address ($0200, little-endian)

        .p816

; Hardware registers (Bank $00)
INIDISP         = $2100
APUIO0          = $2140
APUIO1          = $2141
APUIO2          = $2142
APUIO3          = $2143
NMITIMEN        = $4200
MDMAEN          = $420B
HDMAEN          = $420C

; WRAM result mailbox ($7E:0100 / $00:0100)
MAILBOX_BASE    = $0100
MAILBOX_SIZE    = 16
MAILBOX_VERSION = $01

MB_MAGIC        = MAILBOX_BASE + $00
MB_VERSION      = MAILBOX_BASE + $04
MB_MAP_MODE     = MAILBOX_BASE + $05
MB_STATUS       = MAILBOX_BASE + $06
MB_RESERVED     = MAILBOX_BASE + $07
MB_CPU_RES      = MAILBOX_BASE + $08
MB_SPC_IO0      = MAILBOX_BASE + $09
MB_SPC_IO1      = MAILBOX_BASE + $0A
MB_PROBE        = MAILBOX_BASE + $0B
MB_SPC_LEN      = MAILBOX_BASE + $0C
MB_SPC_ADDR     = MAILBOX_BASE + $0E

SPC_ARAM_ADDR   = $0200
SPC_EXPECT_WORD = $5AA5         ; APUIO0 = $A5 (low), APUIO1 = $5A (high)

        .segment "RODATA"
spc_blob:
        .incbin "spc_echo.bin"
spc_blob_end:

        .assert spc_blob_end > spc_blob, error, "Embedded SPC700 blob must not be empty"

        .segment "CODE"
reset:
        sei
        clc
        xce                     ; Enter 65C816 native mode.
        cld
        rep     #$30            ; 16-bit A, X, Y.
        .a16
        .i16
        ldx     #$1FFF
        txs                     ; Stack at top of Bank $00 low WRAM.
        lda     #$0000
        tcd                     ; Direct page = $0000.

        sep     #$20            ; 8-bit A, 16-bit X, Y.
        .a8
        lda     #$00
        pha
        plb                     ; Data bank = $00 (mirrors WRAM $7E:0000-$1FFF).

        ; Place PPU, interrupts, and DMA in a quiet, deterministic state.
        lda     #$80
        sta     INIDISP         ; Force blank.
        stz     NMITIMEN        ; Disable NMI, IRQ, and auto-joypad.
        stz     MDMAEN          ; Disable general DMA.
        stz     HDMAEN          ; Disable HDMA.

        ; Clear the WRAM result mailbox before running checks.
        ldx     #$0000
@clear_mailbox:
        stz     MAILBOX_BASE, x
        inx
        cpx     #MAILBOX_SIZE
        bne     @clear_mailbox

        ; Populate header metadata.
        lda     #MAILBOX_VERSION
        sta     MB_VERSION
        lda     #SNES_MAP_MODE
        sta     MB_MAP_MODE
        stz     MB_RESERVED

        ; 65C816 arithmetic check: $17 + $2B = $42.
        clc
        lda     #$17
        adc     #$2B
        sta     MB_CPU_RES

        ; Map-specific probe byte.
        .if SNES_MAP_MODE = $21
        lda     f:bankc0_probe
        .else
        lda     #$00
        .endif
        sta     MB_PROBE

        ; Record SPC700 blob length and ARAM entry address.
        rep     #$20
        .a16
        lda     #(spc_blob_end - spc_blob)
        sta     MB_SPC_LEN
        lda     #SPC_ARAM_ADDR
        sta     MB_SPC_ADDR
        sep     #$20
        .a8

        ; Upload embedded SPC700 program via IPL protocol and run at $0200.
        jsr     spc_upload_and_run

        ; Wait for the SPC700 program to publish $A5 on APUIO0 and $5A on APUIO1.
        ; IPL leaves APUIO1 at $BB throughout upload, so $5AA5 cannot appear
        ; until the uploaded SPC700 payload runs.
        rep     #$20
        .a16
@wait_spc_reply:
        lda     APUIO0
        cmp     #SPC_EXPECT_WORD
        bne     @wait_spc_reply
        sta     MB_SPC_IO0      ; Writes $A5 -> MB_SPC_IO0, $5A -> MB_SPC_IO1.
        sep     #$20
        .a8

        ; Mark pass and publish the magic signature last (byte 0 'T' very last).
        stz     MB_STATUS
        lda     #'O'
        sta     MB_MAGIC + 1
        lda     #'P'
        sta     MB_MAGIC + 2
        lda     #'S'
        sta     MB_MAGIC + 3
        lda     #'T'
        sta     MB_MAGIC + 0

@park:
        bra     @park

; Upload spc_blob..spc_blob_end to SPC_ARAM_ADDR using the S-SMP IPL protocol
; over APUIO0..APUIO3 ($2140..$2143) and jump to SPC_ARAM_ADDR.
; Preconditions: .a8, .i16, DBR = $00, D = $0000.
spc_upload_and_run:
        ; 1. Wait for S-SMP IPL ready signature ($AA on APUIO0, $BB on APUIO1).
        rep     #$20
        .a16
@wait_ipl_ready:
        lda     APUIO0
        cmp     #$BBAA
        bne     @wait_ipl_ready

        ; 2. Send destination ARAM address ($0200) to APUIO2..APUIO3.
        lda     #SPC_ARAM_ADDR
        sta     APUIO2
        sep     #$20
        .a8

        ; 3. Non-zero APUIO1 selects data transfer; write $CC to APUIO0 and wait echo.
        lda     #$01
        sta     APUIO1
        lda     #$CC
        sta     APUIO0
@wait_cc_echo:
        cmp     APUIO0
        bne     @wait_cc_echo

        ; 4. Stream payload bytes. Low 8 bits of X serve as the IPL byte index.
        ldx     #$0000
@send_byte:
        lda     spc_blob, x
        sta     APUIO1
        txa
        sta     APUIO0
@wait_byte_echo:
        cmp     APUIO0
        bne     @wait_byte_echo
        inx
        cpx     #(spc_blob_end - spc_blob)
        bne     @send_byte

        ; 5. End transfer and jump to SPC_ARAM_ADDR.
        ; After the loop, low(X) = (last_idx + 1) & $FF, which equals the IPL's
        ; expected next index Y. Kick with (Y + 1) & $FF (or $01 if $00) so
        ; (kick - Y) is positive non-zero and kick != $00 for all blob lengths.
        rep     #$20
        .a16
        lda     #SPC_ARAM_ADDR
        sta     APUIO2
        sep     #$20
        .a8
        stz     APUIO1          ; $00 on APUIO1 selects execute-at-address.
        txa
        ina
        bne     @kick_nonzero
        ina
@kick_nonzero:
        sta     APUIO0
@wait_jump_echo:
        cmp     APUIO0
        bne     @wait_jump_echo
        rts

empty_rti:
        rti

; SNES extended + internal cartridge header ($00:FFB0..$00:FFDF, 48 bytes)
        .segment "HEADER"
header_ext:
        .byte   "00"            ; $FFB0-$FFB1: Maker code (2 ASCII bytes)
        .byte   SNES_GAME_CODE  ; $FFB2-$FFB5: Game code (4 ASCII bytes)
        .res    7, $00          ; $FFB6-$FFBC: Fixed zero bytes
        .byte   $00             ; $FFBD: Expansion RAM size (none)
        .byte   $00             ; $FFBE: Special version
        .byte   $00             ; $FFBF: Cartridge sub-number

header_title:
        .byte   SNES_TITLE      ; $FFC0-$FFD4: 21-byte ASCII title
        .assert (* - header_title) = 21, error, "SNES internal title must be exactly 21 bytes"
        .byte   SNES_MAP_MODE   ; $FFD5: Map mode ($20 LoROM, $21 HiROM)
        .byte   $00             ; $FFD6: Cartridge type (ROM only)
        .byte   SNES_ROM_SIZE   ; $FFD7: ROM size (1 << N KiB)
        .byte   $00             ; $FFD8: SRAM size (none)
        .byte   $01             ; $FFD9: Region (North America / NTSC)
        .byte   $33             ; $FFDA: Fixed $33 (extended header present)
        .byte   $00             ; $FFDB: Mask ROM version
        .word   $FFFF           ; $FFDC-$FFDD: Checksum complement (patched by fix_checksum.py)
        .word   $0000           ; $FFDE-$FFDF: Checksum (patched by fix_checksum.py)

; SNES 65C816 native + emulation vector table ($00:FFE0..$00:FFFF, 32 bytes)
        .segment "VECTORS"
        .word   $0000           ; $FFE0: Unused
        .word   $0000           ; $FFE2: Unused
        .word   empty_rti       ; $FFE4: Native COP
        .word   empty_rti       ; $FFE6: Native BRK
        .word   empty_rti       ; $FFE8: Native ABORT
        .word   empty_rti       ; $FFEA: Native NMI
        .word   $0000           ; $FFEC: Unused
        .word   empty_rti       ; $FFEE: Native IRQ
        .word   $0000           ; $FFF0: Unused
        .word   $0000           ; $FFF2: Unused
        .word   empty_rti       ; $FFF4: Emulation COP
        .word   $0000           ; $FFF6: Unused
        .word   empty_rti       ; $FFF8: Emulation ABORT
        .word   empty_rti       ; $FFFA: Emulation NMI
        .word   reset           ; $FFFC: Emulation RESET
        .word   empty_rti       ; $FFFE: Emulation IRQ/BRK
