; SPDX-License-Identifier: MPL-2.0
; TopEmu GBS v1 player shell. The loader patches the public labels below.
DEF rP1   EQU $ff00
DEF rDIV  EQU $ff04
DEF rTIMA EQU $ff05
DEF rTMA  EQU $ff06
DEF rTAC  EQU $ff07
DEF rIF   EQU $ff0f
DEF rNR11 EQU $ff11
DEF rNR21 EQU $ff16
DEF rNR31 EQU $ff1b
DEF rNR41 EQU $ff20
DEF rNR52 EQU $ff26
DEF rKEY1 EQU $ff4d
DEF rIE   EQU $ffff

; The loader fills each slot with JP load+slot if that byte is backed by
; payload. RET is safe for unused vectors and requires no extra stack space.
SECTION "Restart vectors", ROM0[$0000]
REPT 8
    ret
    ds 7, 0
ENDR

SECTION "Interrupt vectors", ROM0[$0040]
VBlank::
    reti
    ds 7, 0
    reti ; STAT
    ds 7, 0
Timer::
    reti
    ds 7, 0
    reti ; serial
    ds 7, 0
    reti ; joypad

SECTION "Cartridge entry and empty header", ROM0[$0100]
    nop
    jp Start
    ds $150 - @, 0

SECTION "Playback settings", ROM0[$0150]
Track:: db 0
Modulo:: db 0
Control:: db 0

SECTION "Startup", ROM0[$0160]
Start::
    di
    xor a
    ldh [rIE], a
    ldh [rIF], a
    ldh [rTAC], a
    ldh [rNR52], a

    ; Enable cartridge RAM. Clear $a000–$dfff with 1024 groups of eight
    ; zero words, using the initial stack only as a descending write pointer.
    ld a, $0a
    ld [$0000], a
    ld sp, $e000
    ld bc, 0
    ld de, $0400
.clearRam
    REPT 8
        push bc
    ENDR
    dec de
    ld a, d
    or e
    jr nz, .clearRam

    ; A is zero at the end of the RAM loop.
    ld c, $80
.clearHram
    ldh [c], a
    inc c
    jr nz, .clearHram ; includes IE, already zero
    ld c, $30
.clearWave
    ldh [c], a
    inc c
    bit 6, c
    jr z, .clearWave

    ld a, [Control]
    bit 7, a
    jr z, .normalSpeed
    ld a, $30
    ldh [rP1], a
    ld a, 1
    ldh [rKEY1], a
    stop
.normalSpeed
    xor a
    ldh [rDIV], a
    ld a, [Modulo]
    ldh [rTMA], a
    ldh [rTIMA], a
    ld a, [Control]
    and 7
    ldh [rTAC], a

    ld a, $80
    ldh [rNR52], a
    xor a
    ; DMG length counters survive the NR52 power cycle.
    ldh [rNR11], a
    ldh [rNR21], a
    ldh [rNR31], a
    ldh [rNR41], a
    ld bc, 0
    ld de, 0
    ld hl, 0
    ld a, [Track]
InitStack::
    ld sp, 0
InitCall::
    call 0

    ; Keep any timer register changes made by INIT. Discard its pending
    ; interrupts and select the source from the original header.
    di
    xor a
    ldh [rIF], a
    ld a, [Control]
    and 4
    jr nz, .enable
    inc a
.enable
    ldh [rIE], a
    ei
.idle
    halt
    jr .idle

SECTION "PLAY handler", ROM0[$0200]
PlayIrq::
    push af
    push bc
    push de
    push hl
PlayCall::
    call 0
    pop hl
    pop de
    pop bc
    pop af
    reti

SECTION "End of player shell", ROM0[$03ff]
    db 0
