; SPDX-License-Identifier: MPL-2.0
; Shared by every ColecoVision test program: addresses, the cartridge header
; and the state each program starts from.

        .equ    DONE, 0x7000            ; $A5 once the verdict stands
        .equ    VERDICT, 0x7001         ; 0 measured, 1 as expected, 2 not
        .equ    COUNT, 0x7002           ; bytes in the list
        .equ    RESULTS, 0x7010
        .equ    STACK, 0x7400

        .equ    VDATA, 0xbe
        .equ    VCTRL, 0xbf
        .equ    KEYPAD, 0x80            ; writes: controller half
        .equ    JOYSTICK, 0xc0
        .equ    PORT1, 0xfc
        .equ    SOUND, 0xff

        .equ    BLANK, 16               ; glyph after the sixteen digits

; $55 $AA starts the program at once, without the title screen. Then come four
; table pointers this program does not use, the start address, and a jump for
; each of RST $08-$30, the maskable interrupt and the frame interrupt.
        .macro  HEADER
        .byte   0x55, 0xaa
        .word   0, 0, 0, 0
        .word   start
        .rept   6
        jp      unused
        .endr
        jp      on_int
        jp      on_nmi
        .endm

        .macro  VREG number, value
        ld      a, \value
        out     (VCTRL), a
        ld      a, 0x80 | \number
        out     (VCTRL), a
        .endm

; Known state: no interrupts, no sound, blank screen, empty list in IY.
        .macro  BEGIN
        di
        im      1
        ld      sp, STACK
        VREG    1, 0x80
        in      a, (VCTRL)
        ld      a, 0x9f
        out     (SOUND), a
        ld      a, 0xbf
        out     (SOUND), a
        ld      a, 0xdf
        out     (SOUND), a
        ld      a, 0xff
        out     (SOUND), a
        xor     a
        ld      (DONE), a
        ld      iy, RESULTS
        .endm
