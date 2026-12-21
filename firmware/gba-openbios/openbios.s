@ SPDX-License-Identifier: MPL-2.0
@ TopEmu open Game Boy Advance BIOS: the 16 KiB ARM7TDMI image at
@ 00000000-00003FFF. The contract is README.md in this directory
@ (S-GBA-SYS); "note N" below refers to its numbered items.
@
@ Build with build.sh. Written from the specification and the ARM
@ architecture only.

    .syntax unified
    .cpu arm7tdmi
    .arm

    .equ IO,            0x04000000
    .equ IWRAM_TOP,     0x03007E00      @ top 512 bytes, reserved for SoftReset
    .equ SP_SYS,        0x03007F00
    .equ SP_IRQ,        0x03007FA0
    .equ SP_SVC,        0x03007FE0
    .equ SP_EXC,        0x03007FF0      @ FIQ, ABT, UND (never push)
    .equ SOUND_AREA,    0x03007FF0
    .equ SELECTOR,      0x03007FFA
    .equ EWRAM,         0x02000000
    .equ ROM,           0x08000000
    .equ MB_ENTRY,      0x020000C0

    .equ MODE_IRQ,      0x12
    .equ MODE_SVC,      0x13
    .equ MODE_SYS,      0x1F
    .equ I_BIT,         0x80
    .equ F_BIT,         0x40
    .equ T_BIT,         0x20
    .equ MASKED,        (I_BIT | F_BIT)

    .equ SWI_COUNT,     0x2B
    .equ FRAME_BYTES,   48              @ r0-r10 and lr on the System stack
    .equ SOUND_ID,      0x68736D53

    @ Cable timing. Delay loops are 4 cycles a turn and poll loops 9 cycles
    @ a turn when run from this image.
    .equ GAP_TURNS,     151             @ 604 cycles between exchanges
    .equ QUIET_TURNS,   0x40000         @ 1048576 cycles, 1/16 s
    .equ WAIT_TURNS,    0x1C800         @ about 1/16 s
    .equ LONG_TURNS,    0x39000         @ about 1/8 s
    .equ CLIENT_BYTE,   0x5A            @ cc, any value (note 14)
    .equ REPLY_BYTE,    0xA5            @ rr, any value (note 15)

    .text
    .global _start
_start:

@ ---------------------------------------------------------------- vectors
    b       reset                       @ 00 reset
    b       stop_undefined              @ 04
    b       swi_handler                 @ 08
    b       stop_prefetch               @ 0C
    b       stop_data                   @ 10
    b       stop_reserved               @ 14
    b       irq_handler                 @ 18
    b       stop_fiq                    @ 1C

@ Note 2: the exception stop is this loop, at 00000020, IRQ and FIQ masked.
exception_stop:
    b       exception_stop

stop_undefined:
    msr     cpsr_c, #(MASKED | 0x1B)
    b       exception_stop
stop_prefetch:
stop_data:
    msr     cpsr_c, #(MASKED | 0x17)
    b       exception_stop
stop_reserved:
    msr     cpsr_c, #(MASKED | MODE_SVC)
    b       exception_stop
stop_fiq:
    msr     cpsr_c, #(MASKED | 0x11)
    b       exception_stop

@ ------------------------------------------------------- IRQ (note 4)
irq_handler:
    stmfd   sp!, {r0-r3, r12, lr}
    mov     r0, #IO
    ldr     r1, [r0, #-4]               @ 03007FFC through the mirror
    cmp     r1, #0
    beq     irq_unhandled
    add     lr, pc, #0                  @ irq_return
    mov     pc, r1                      @ callback, ARM state
irq_return:
    ldmfd   sp!, {r0-r3, r12, lr}
    subs    pc, lr, #4
irq_unhandled:                          @ null pointer: acknowledge only
    add     r0, r0, #0x200
    ldr     r1, [r0]                    @ IE | IF << 16
    and     r1, r1, r1, lsr #16
    strh    r1, [r0, #2]
    b       irq_return

@ ------------------------------------------------------- boot (note 1)
reset:
    msr     cpsr_c, #(MASKED | MODE_SVC)
    ldr     sp, =SP_SVC
    msr     cpsr_c, #(MASKED | MODE_IRQ)
    ldr     sp, =SP_IRQ
    msr     cpsr_c, #(MASKED | 0x11)    @ FIQ
    ldr     sp, =SP_EXC
    msr     cpsr_c, #(MASKED | 0x17)    @ ABT
    ldr     sp, =SP_EXC
    msr     cpsr_c, #(MASKED | 0x1B)    @ UND
    ldr     sp, =SP_EXC
    msr     cpsr_c, #(MASKED | MODE_SYS)
    ldr     sp, =SP_SYS
    bl      clear_top

    @ Quiesce the hardware, so that HardReset repeats a cold boot.
    bl      reset_io
    bl      reset_sound
    bl      reset_serial
    mov     r0, #IO
    mov     r1, #0x80                   @ forced blank, BG and OBJ off
    strh    r1, [r0]

    @ Start + Select held (keys read low): wait for a cable upload.
    ldr     r0, =0x04000130
    ldrh    r1, [r0]
    tst     r1, #0x0C
    beq     cable_wait
    @ WAITCNT.15 reports a DMG/CGB cartridge (U-2672).
    ldr     r0, =0x04000204
    ldrh    r1, [r0]
    tst     r1, #0x8000
    bne     cable_wait
    @ A GBA cartridge: fixed byte 96h and header checksum.
    mov     r0, #ROM
    ldrb    r1, [r0, #0xB2]
    cmp     r1, #0x96
    bne     cable_wait
    add     r2, r0, #0xA0
    add     r3, r0, #0xBE
    mov     r12, #0x19
1:
    ldrb    r1, [r2], #1
    add     r12, r12, r1
    cmp     r2, r3
    blo     1b
    tst     r12, #0xFF
    bne     cable_wait

    mov     r4, #ROM

@ Hand off to the program at r4 with POSTFLG set.
boot_program:
    mov     r0, #IO
    mov     r1, #1
    strb    r1, [r0, #0x300]

@ Enter ARM/System at r4: balanced stacks, r0-r12, LR_irq, LR_svc and both
@ SPSRs zero, LR equal to the entry point, IRQ and FIQ enabled.
enter_program:
    msr     cpsr_c, #(MASKED | MODE_IRQ)
    ldr     sp, =SP_IRQ
    mov     lr, #0
    msr     spsr_fsxc, #0
    msr     cpsr_c, #(MASKED | MODE_SVC)
    ldr     sp, =SP_SVC
    mov     lr, #0
    msr     spsr_fsxc, #0
    msr     cpsr_fsxc, #MODE_SYS
    ldr     sp, =SP_SYS
    mov     lr, r4
    mov     r0, #0
    mov     r1, #0
    mov     r2, #0
    mov     r3, #0
    mov     r4, #0
    mov     r5, #0
    mov     r6, #0
    mov     r7, #0
    mov     r8, #0
    mov     r9, #0
    mov     r10, #0
    mov     r11, #0
    mov     r12, #0
    bx      lr

@ Clear 03007E00-03007FFF. Clobbers r0-r2.
clear_top:
    ldr     r0, =IWRAM_TOP
    mov     r1, #0
    mov     r2, #128
1:
    str     r1, [r0], #4
    subs    r2, r2, #1
    bne     1b
    bx      lr

    .ltorg

@ ------------------------------------------------------ device resets
@ RegisterRamReset bit 7 (note 6). Clobbers r0-r3, r12.
reset_io:
    mov     r0, #IO
    mov     r1, #0
    add     r2, r0, #0x100
    add     r3, r0, #0x200
    strh    r1, [r3, #8]                @ IME
    strh    r1, [r0, #0xBA]             @ disable DMA 0-3 first
    strh    r1, [r0, #0xC6]
    strh    r1, [r0, #0xD2]
    strh    r1, [r0, #0xDE]
    mov     r12, #0xB0                  @ then SAD, DAD, count
1:
    str     r1, [r0, r12]
    add     r12, r12, #4
    cmp     r12, #0xE0
    blo     1b
    strh    r1, [r2, #0x02]             @ stop timers 0-3 first
    strh    r1, [r2, #0x06]
    strh    r1, [r2, #0x0A]
    strh    r1, [r2, #0x0E]
    strh    r1, [r2, #0x00]             @ then counters
    strh    r1, [r2, #0x04]
    strh    r1, [r2, #0x08]
    strh    r1, [r2, #0x0C]
    strh    r1, [r2, #0x32]             @ KEYCNT
    strh    r1, [r3]                    @ IE
    mvn     r12, #0
    strh    r12, [r3, #2]               @ IF
    strh    r1, [r3, #4]                @ WAITCNT
    strh    r1, [r0, #0x02]             @ green swap
    strh    r1, [r0, #0x04]             @ DISPSTAT
    mov     r12, #0x08                  @ BGCNT and scroll offsets
2:
    strh    r1, [r0, r12]
    add     r12, r12, #2
    cmp     r12, #0x20
    blo     2b
    mov     r12, #0x100                 @ unit BG2/BG3 matrices
    strh    r12, [r0, #0x20]
    strh    r1, [r0, #0x22]
    strh    r1, [r0, #0x24]
    strh    r12, [r0, #0x26]
    str     r1, [r0, #0x28]
    str     r1, [r0, #0x2C]
    strh    r12, [r0, #0x30]
    strh    r1, [r0, #0x32]
    strh    r1, [r0, #0x34]
    strh    r12, [r0, #0x36]
    str     r1, [r0, #0x38]
    str     r1, [r0, #0x3C]
    mov     r12, #0x40                  @ windows, mosaic, blending
3:
    strh    r1, [r0, r12]
    add     r12, r12, #2
    cmp     r12, #0x56
    blo     3b
    bx      lr

@ RegisterRamReset bit 6. Clobbers r0-r2.
reset_sound:
    mov     r0, #IO
    mov     r1, #0x80                   @ master on, so PSG writes land
    strh    r1, [r0, #0x84]
    mov     r1, #0
    mov     r2, #0x60
1:
    strh    r1, [r0, r2]
    add     r2, r2, #2
    cmp     r2, #0x82
    blo     1b
    mov     r2, #0x8800                 @ reset both FIFOs
    strh    r2, [r0, #0x82]
    strh    r1, [r0, #0x82]
    str     r1, [r0, #0x90]             @ wave bank 1 (bank 0 selected)
    str     r1, [r0, #0x94]
    str     r1, [r0, #0x98]
    str     r1, [r0, #0x9C]
    mov     r2, #0x40
    strh    r2, [r0, #0x70]
    str     r1, [r0, #0x90]             @ wave bank 0 (bank 1 selected)
    str     r1, [r0, #0x94]
    str     r1, [r0, #0x98]
    str     r1, [r0, #0x9C]
    strh    r1, [r0, #0x70]
    strh    r1, [r0, #0x84]             @ master off
    mov     r2, #0x200
    strh    r2, [r0, #0x88]             @ SOUNDBIAS midpoint
    bx      lr

@ RegisterRamReset bit 5. Clobbers r0-r2.
reset_serial:
    ldr     r0, =0x04000100
    mov     r1, #0
    strh    r1, [r0, #0x28]             @ SIOCNT
    str     r1, [r0, #0x20]             @ SIODATA32 / SIOMULTI0-1
    str     r1, [r0, #0x24]             @ SIOMULTI2-3
    strh    r1, [r0, #0x2A]             @ SIODATA8 / SIOMLT_SEND
    mov     r2, #0x8000
    strh    r2, [r0, #0x34]             @ RCNT: general purpose
    mov     r2, #7
    strh    r2, [r0, #0x40]             @ JOYCNT: acknowledge, IRQ off
    ldr     r2, [r0, #0x50]             @ reading JOY_RECV drops its flag
    str     r1, [r0, #0x54]             @ JOY_TRANS
    strh    r1, [r0, #0x58]             @ JOYSTAT
    bx      lr

    .ltorg

@ ------------------------------------------------- SWI entry (note 5)
@ SVC stack: SPSR_svc, r11, r12, LR_svc. System stack: r0-r10, lr.
@ A service runs in System mode with the caller's I and F bits, may use
@ r0-r12 and lr, writes its results into the System frame and ends with
@ "b swi_return". r10 holds the value to report in r2: the SWI
@ instruction for an ARM caller, the caller's own r2 for a Thumb one.
swi_handler:
    stmfd   sp!, {r11, r12, lr}
    mrs     r11, spsr
    stmfd   sp!, {r11}
    tst     r11, #T_BIT
    ldrhne  r12, [lr, #-2]
    ldreq   r12, [lr, #-4]
    and     r11, r11, #MASKED
    orr     r11, r11, #MODE_SYS
    msr     cpsr_c, r11                 @ flags survive: Z still says ARM
    stmfd   sp!, {r0-r10, lr}
    moveq   r10, r12
    movne   r10, r2
    lsreq   r12, r12, #16
    and     r12, r12, #0xFF
    cmp     r12, #SWI_COUNT
    bhs     swi_unsupported
    ldr     r11, =swi_table
    ldr     lr, =swi_return
    ldr     pc, [r11, r12, lsl #2]

swi_return:
    ldmfd   sp!, {r0-r10, lr}
    msr     cpsr_c, #(MASKED | MODE_SVC)
    ldmfd   sp!, {r11}
    msr     spsr_fsxc, r11
    ldmfd   sp!, {r11, r12, lr}
    movs    pc, lr

swi_unsupported:
    msr     cpsr_c, #(MASKED | MODE_SVC)
    b       exception_stop

    .align  2
swi_table:
    .word   swi_soft_reset              @ 00
    .word   swi_register_ram_reset      @ 01
    .word   swi_halt                    @ 02
    .word   swi_stop                    @ 03
    .word   swi_intr_wait               @ 04
    .word   swi_vblank_intr_wait        @ 05
    .word   swi_div                     @ 06
    .word   swi_div_arm                 @ 07
    .word   swi_sqrt                    @ 08
    .word   swi_arctan                  @ 09
    .word   swi_arctan2                 @ 0A
    .word   swi_cpu_set                 @ 0B
    .word   swi_cpu_fast_set            @ 0C
    .word   swi_bios_checksum           @ 0D
    .word   swi_bg_affine_set           @ 0E
    .word   swi_obj_affine_set          @ 0F
    .word   swi_bit_unpack              @ 10
    .word   swi_lz77_wram               @ 11
    .word   swi_lz77_vram               @ 12
    .word   swi_huffman                 @ 13
    .word   swi_rl_wram                 @ 14
    .word   swi_rl_vram                 @ 15
    .word   swi_diff8_wram              @ 16
    .word   swi_diff8_vram              @ 17
    .word   swi_diff16                  @ 18
    .word   swi_sound_bias              @ 19
    .word   swi_sound_driver_init       @ 1A
    .word   swi_sound_driver_mode       @ 1B
    .word   swi_return                  @ 1C SoundDriverMain, silent
    .word   swi_return                  @ 1D SoundDriverVSync, silent
    .word   swi_return                  @ 1E SoundChannelClear, silent
    .word   swi_midi_key_to_freq        @ 1F
    .word   swi_return                  @ 20 MusicPlayerOpen
    .word   swi_return                  @ 21 MusicPlayerStart
    .word   swi_return                  @ 22 MusicPlayerStop
    .word   swi_return                  @ 23 MusicPlayerContinue
    .word   swi_return                  @ 24 MusicPlayerFadeOut
    .word   swi_multiboot               @ 25
    .word   swi_hard_reset              @ 26
    .word   swi_custom_halt             @ 27
    .word   swi_return                  @ 28 SoundDriverVSyncOff
    .word   swi_return                  @ 29 SoundDriverVSyncOn
    .word   swi_jump_list               @ 2A

    .ltorg

@ ------------------------------------------------- reset, halt, wait
swi_soft_reset:
    ldr     r4, =SELECTOR
    ldrb    r4, [r4]                    @ read before the area is cleared
    cmp     r4, #0
    moveq   r4, #ROM
    movne   r4, #EWRAM
    msr     cpsr_c, #(MASKED | MODE_SYS)
    bl      clear_top
    b       enter_program

swi_hard_reset:
    b       reset

swi_halt:
    mov     r12, #IO
    mov     r11, #0
    strb    r11, [r12, #0x301]
    b       swi_return

swi_stop:
    mov     r12, #IO
    mov     r11, #0x80
    strb    r11, [r12, #0x301]
    b       swi_return

swi_custom_halt:
    mov     r12, #IO
    strb    r2, [r12, #0x301]
    b       swi_return

@ IntrWait. The flags at 03007FF8 are read and written with IME clear. The
@ CPU halts while IME is still clear, so a request that arrives after the
@ test ends the halt, and only then is the game's handler allowed to run.
swi_vblank_intr_wait:
    mov     r0, #1
    mov     r1, #1
swi_intr_wait:
    msr     cpsr_c, #MODE_SYS           @ the handler must be able to run
    mov     r12, #IO
    mov     r2, #0
    mov     r3, #1
    strb    r2, [r12, #0x208]
    cmp     r0, #0
    beq     wait_test
    ldrh    r4, [r12, #-8]              @ discard old flags
    bic     r4, r4, r1
    strh    r4, [r12, #-8]
    b       wait_halt
wait_test:
    ldrh    r4, [r12, #-8]
    ands    r5, r4, r1
    beq     wait_halt
    eor     r4, r4, r5                  @ consume the matching bits only
    strh    r4, [r12, #-8]
    strb    r3, [r12, #0x208]
    b       swi_return
wait_halt:
    strb    r2, [r12, #0x301]
    strb    r3, [r12, #0x208]           @ deliver the pending request
    nop
    nop
    nop
    nop
    strb    r2, [r12, #0x208]
    b       wait_test

@ ------------------------------------------------------- arithmetic
@ Unsigned division: r0 / r1 (r1 nonzero) -> r0 quotient, r1 remainder.
@ Clobbers r2, r3.
udiv:
    mov     r2, r1
1:
    cmp     r2, r0, lsr #1
    lslls   r2, r2, #1
    bls     1b
    mov     r3, #0
2:
    cmp     r0, r2
    subhs   r0, r0, r2
    adc     r3, r3, r3
    teq     r2, r1
    lsrne   r2, r2, #1
    bne     2b
    mov     r1, r0
    mov     r0, r3
    bx      lr

@ Signed truncating quotient r0 / r1 (r1 nonzero). Clobbers r1-r4, r12.
sdiv:
    mov     r12, lr
    eor     r4, r0, r1
    cmp     r0, #0
    rsbmi   r0, r0, #0
    cmp     r1, #0
    rsbmi   r1, r1, #0
    bl      udiv
    cmp     r4, #0
    rsbmi   r0, r0, #0
    bx      r12

swi_div_arm:
    mov     r3, r0
    mov     r0, r1
    mov     r1, r3
swi_div:
    eor     r4, r0, r1                  @ sign of the quotient
    mov     r5, r0                      @ sign of the remainder
    cmp     r1, #0
    beq     div_by_zero
    rsbmi   r1, r1, #0
    cmp     r0, #0
    rsbmi   r0, r0, #0
    bl      udiv
    mov     r3, r0                      @ quotient magnitude
    cmp     r4, #0
    rsbmi   r0, r0, #0
    cmp     r5, #0
    rsbmi   r1, r1, #0
    b       div_done
div_by_zero:
    mov     r1, r0
    cmp     r0, #0
    movge   r0, #1
    mvnlt   r0, #0
    mov     r3, #1
div_done:
    str     r0, [sp]
    str     r1, [sp, #4]
    str     r10, [sp, #8]
    str     r3, [sp, #12]
    b       swi_return

swi_sqrt:
    mov     r1, #0
    mov     r2, #0x40000000
1:
    cmp     r2, r0
    lsrhi   r2, r2, #2
    bhi     1b
2:
    cmp     r2, #0
    beq     3f
    add     r3, r1, r2
    lsr     r1, r1, #1
    cmp     r0, r3
    subhs   r0, r0, r3
    addhs   r1, r1, r2
    lsr     r2, r2, #2
    b       2b
3:
    str     r1, [sp]
    b       swi_return

@ Note 7: r0 input -> r0 angle, r1 = a, r3 = polynomial. Clobbers r2, r4, r12.
arctan_core:
    mul     r1, r0, r0
    asr     r1, r1, #14
    rsb     r1, r1, #0
    mov     r3, #0xA9
    ldr     r2, =arctan_coefficients
    add     r12, r2, #28
1:
    mul     r3, r1, r3
    asr     r3, r3, #14
    ldr     r4, [r2], #4
    add     r3, r3, r4
    cmp     r2, r12
    blo     1b
    mul     r2, r0, r3
    asr     r0, r2, #16
    bx      lr

    .align  2
arctan_coefficients:
    .word   0x390, 0x91C, 0xFB6, 0x16AA, 0x2081, 0x3651, 0xA2F9

swi_arctan:
    bl      arctan_core
    str     r0, [sp]
    str     r1, [sp, #4]
    str     r10, [sp, #8]
    str     r3, [sp, #12]
    b       swi_return

@ r0 = X, r1 = Y. On an axis the caller's r1 stays as it was.
swi_arctan2:
    mov     r5, r0
    mov     r6, r1
    cmp     r6, #0
    bne     1f
    cmp     r5, #0
    movge   r0, #0
    movlt   r0, #0x8000
    b       atan2_done
1:
    cmp     r5, #0
    bne     2f
    cmp     r6, #0
    movgt   r0, #0x4000
    movle   r0, #0xC000
    b       atan2_done
2:
    movs    r7, r5
    rsbmi   r7, r7, #0                  @ |X|
    movs    r8, r6
    rsbmi   r8, r8, #0                  @ |Y|
    cmp     r7, r8
    blo     atan2_steep
    lsl     r0, r6, #14
    mov     r1, r5
    bl      sdiv
    bl      arctan_core
    cmp     r5, #0
    addlt   r0, r0, #0x8000
    b       atan2_reduce
atan2_steep:
    lsl     r0, r5, #14
    mov     r1, r6
    bl      sdiv
    bl      arctan_core
    cmp     r6, #0
    movgt   r2, #0x4000
    movle   r2, #0xC000
    sub     r0, r2, r0
atan2_reduce:
    lsl     r0, r0, #16
    lsr     r0, r0, #16
    str     r1, [sp, #4]
atan2_done:
    str     r0, [sp]
    str     r10, [sp, #8]
    mov     r3, #0x170
    str     r3, [sp, #12]
    b       swi_return

    .ltorg

@ ------------------------------------------------- copy (note 8)
@ r2 = count (bits 0-20), fixed source (24), word units (26).
swi_cpu_set:
    lsl     r3, r2, #11
    lsr     r3, r3, #11
    tst     r2, #0x04000000
    moveq   r4, #2                      @ unit bytes
    movne   r4, #4
    tst     r2, #0x01000000
    bne     1f
    tst     r2, #0x04000000
    lsleq   r4, r3, #1                  @ source bytes of a copy
    lslne   r4, r3, #2
1:
    add     r12, r0, r4                 @ reject a BIOS-area source
    sub     r12, r12, #1
    tst     r0, #0x0E000000
    tstne   r12, #0x0E000000
    beq     swi_return
    cmp     r3, #0
    beq     swi_return
    tst     r2, #0x04000000
    bne     set_words
    bic     r0, r0, #1
    bic     r1, r1, #1
    tst     r2, #0x01000000
    bne     2f
1:
    ldrh    r5, [r0], #2
    strh    r5, [r1], #2
    subs    r3, r3, #1
    bne     1b
    b       swi_return
2:
    ldrh    r5, [r0]
1:
    strh    r5, [r1], #2
    subs    r3, r3, #1
    bne     1b
    b       swi_return
set_words:
    bic     r0, r0, #3
    bic     r1, r1, #3
    tst     r2, #0x01000000
    bne     2f
1:
    ldr     r5, [r0], #4
    str     r5, [r1], #4
    subs    r3, r3, #1
    bne     1b
    b       swi_return
2:
    ldr     r5, [r0]
1:
    str     r5, [r1], #4
    subs    r3, r3, #1
    bne     1b
    b       swi_return

@ Eight words at a time; the count rounds up.
swi_cpu_fast_set:
    lsl     r12, r2, #11
    lsr     r12, r12, #11
    add     r12, r12, #7
    bic     r12, r12, #7
    bic     r0, r0, #3
    bic     r1, r1, #3
    tst     r2, #0x01000000
    lsleq   r4, r12, #2
    movne   r4, #4
    add     r3, r0, r4
    sub     r3, r3, #1
    tst     r0, #0x0E000000
    tstne   r3, #0x0E000000
    beq     swi_return
    cmp     r12, #0
    beq     swi_return
    tst     r2, #0x01000000
    bne     2f
1:
    ldmia   r0!, {r2-r9}
    stmia   r1!, {r2-r9}
    subs    r12, r12, #8
    bne     1b
    b       swi_return
2:
    ldr     r2, [r0]
    mov     r3, r2
    mov     r4, r2
    mov     r5, r2
    mov     r6, r2
    mov     r7, r2
    mov     r8, r2
    mov     r9, r2
1:
    stmia   r1!, {r2-r9}
    subs    r12, r12, #8
    bne     1b
    b       swi_return

@ ------------------------------------------------- RegisterRamReset
@ The frame of this call may lie in a region being cleared, so the fill
@ steps over its FRAME_BYTES.
swi_register_ram_reset:
    mov     r8, r0                      @ mask
    mov     r0, #IO
    mov     r1, #0x80
    strh    r1, [r0]                    @ forced blank, whatever the mask
    mov     r1, #0
    add     r0, r0, #0x100
    strh    r1, [r0, #0x20]             @ SIODATA32 low, whatever the mask

    tst     r8, #0x01                   @ EWRAM
    beq     1f
    mov     r0, #EWRAM
    add     r1, r0, #0x40000
    mov     r2, #0x80000000             @ nothing to step over
    lsr     r3, sp, #24
    cmp     r3, #0x02
    biceq   r2, sp, #0x00FC0000
    bl      clear_range
1:
    tst     r8, #0x02                   @ IWRAM below 03007E00
    beq     1f
    mov     r0, #0x03000000
    ldr     r1, =IWRAM_TOP
    mov     r2, #0x80000000
    lsr     r3, sp, #24
    cmp     r3, #0x03
    biceq   r2, sp, #0x00FF0000
    biceq   r2, r2, #0x00008000
    bl      clear_range
1:
    mov     r2, #0x80000000
    tst     r8, #0x04                   @ palette
    beq     1f
    mov     r0, #0x05000000
    add     r1, r0, #0x400
    bl      clear_range
1:
    tst     r8, #0x08                   @ VRAM
    beq     1f
    mov     r0, #0x06000000
    add     r1, r0, #0x18000
    bl      clear_range
1:
    tst     r8, #0x10                   @ OAM
    beq     1f
    mov     r0, #0x07000000
    add     r1, r0, #0x400
    bl      clear_range
1:
    tst     r8, #0x20
    blne    reset_serial
    tst     r8, #0x40
    blne    reset_sound
    tst     r8, #0x80
    blne    reset_io
    b       swi_return

@ Zero the words of [r0, r1) outside [r2, r2 + FRAME_BYTES).
@ Clobbers r3, r12.
clear_range:
    mov     r3, #0
1:
    sub     r12, r0, r2
    cmp     r12, #FRAME_BYTES
    strhs   r3, [r0]
    add     r0, r0, #4
    cmp     r0, r1
    blo     1b
    bx      lr

    .ltorg

@ ------------------------------------------------- checksum, affine
swi_bios_checksum:
    msr     cpsr_c, #(MASKED | MODE_SYS)
    mov     r0, #0
    mov     r1, #0
1:
    ldr     r2, [r1], #4
    add     r0, r0, r2
    cmp     r1, #0x4000
    blo     1b
    str     r0, [sp]
    b       swi_return

@ Note 9. 20-byte input records, 16-byte output records.
swi_bg_affine_set:
    cmp     r2, #0
    beq     swi_return
    ldr     r3, =sine_table
bg_affine_next:
    ldrh    r4, [r0, #16]
    lsr     r4, r4, #8                  @ angle, high byte
    add     r5, r4, #64
    and     r5, r5, #0xFF
    lsl     r4, r4, #1
    ldrsh   r4, [r3, r4]                @ sine
    lsl     r5, r5, #1
    ldrsh   r5, [r3, r5]                @ cosine
    ldrsh   r6, [r0, #12]               @ sx
    ldrsh   r7, [r0, #14]               @ sy
    mul     r8, r6, r5
    asr     r8, r8, #14                 @ PA
    mul     r9, r6, r4
    asr     r9, r9, #14
    rsb     r9, r9, #0                  @ PB
    mul     r10, r7, r4
    asr     r10, r10, #14               @ PC
    mul     r11, r7, r5
    asr     r11, r11, #14               @ PD
    strh    r8, [r1]
    strh    r9, [r1, #2]
    strh    r10, [r1, #4]
    strh    r11, [r1, #6]
    ldrsh   r6, [r0, #8]                @ screen x
    ldrsh   r7, [r0, #10]               @ screen y
    ldr     r4, [r0]
    mul     r12, r8, r6
    sub     r4, r4, r12
    mul     r12, r9, r7
    sub     r4, r4, r12
    str     r4, [r1, #8]
    ldr     r4, [r0, #4]
    mul     r12, r10, r6
    sub     r4, r4, r12
    mul     r12, r11, r7
    sub     r4, r4, r12
    str     r4, [r1, #12]
    add     r0, r0, #20
    add     r1, r1, #16
    subs    r2, r2, #1
    bne     bg_affine_next
    b       swi_return

@ 8-byte input records; four halfwords r3 bytes apart.
swi_obj_affine_set:
    cmp     r2, #0
    beq     swi_return
    ldr     r12, =sine_table
obj_affine_next:
    ldrh    r4, [r0, #4]
    lsr     r4, r4, #8
    add     r5, r4, #64
    and     r5, r5, #0xFF
    lsl     r4, r4, #1
    ldrsh   r4, [r12, r4]
    lsl     r5, r5, #1
    ldrsh   r5, [r12, r5]
    ldrsh   r6, [r0]
    ldrsh   r7, [r0, #2]
    mul     r8, r6, r5
    asr     r8, r8, #14
    mul     r9, r6, r4
    asr     r9, r9, #14
    rsb     r9, r9, #0
    mul     r10, r7, r4
    asr     r10, r10, #14
    mul     r11, r7, r5
    asr     r11, r11, #14
    strh    r8, [r1], r3
    strh    r9, [r1], r3
    strh    r10, [r1], r3
    strh    r11, [r1], r3
    add     r0, r0, #8
    subs    r2, r2, #1
    bne     obj_affine_next
    b       swi_return

    .ltorg

@ ------------------------------------------------- unpacking
@ Note 10 and the SWI 10-18 rows. A BIOS-area source or an invalid header
@ returns without a write.

swi_bit_unpack:
    tst     r0, #0x0E000000
    beq     swi_return
    ldrh    r3, [r2]                    @ source bytes
    ldrb    r4, [r2, #2]                @ source width
    ldrb    r5, [r2, #3]                @ destination width
    ldrh    r6, [r2, #4]
    ldrh    r7, [r2, #6]
    orr     r6, r6, r7, lsl #16         @ offset, zero flag in bit 31
    cmp     r4, #0
    beq     swi_return
    cmp     r4, #8
    bhi     swi_return
    sub     r12, r4, #1
    tst     r4, r12
    bne     swi_return
    cmp     r5, #0
    beq     swi_return
    cmp     r5, #32
    bhi     swi_return
    sub     r12, r5, #1
    tst     r5, r12
    bne     swi_return
    bic     r8, r6, #0x80000000
    mov     r9, #0                      @ output word
    mov     r10, #0                     @ bits in it
    mov     r11, #1
    lsl     r11, r11, r4
    sub     r11, r11, #1                @ field mask
unpack_byte:
    cmp     r3, #0
    beq     unpack_flush
    ldrb    r2, [r0], #1
    mov     r12, #8
unpack_field:
    ands    lr, r2, r11
    bne     1f
    tst     r6, #0x80000000
    beq     2f
1:
    add     lr, lr, r8
2:
    orr     r9, r9, lr, lsl r10
    add     r10, r10, r5
    cmp     r10, #32
    strhs   r9, [r1], #4
    movhs   r9, #0
    movhs   r10, #0
    lsr     r2, r2, r4
    subs    r12, r12, r4
    bne     unpack_field
    sub     r3, r3, #1
    b       unpack_byte
unpack_flush:
    cmp     r10, #0
    strne   r9, [r1]
    b       swi_return

@ Byte output for LZ77, run length and 8-bit filters. r1 = position,
@ r3 = byte, r4 = 0 for bytes or 1 for halfwords, r5 = pending low byte.
emit:
    cmp     r4, #0
    strbeq  r3, [r1], #1
    bxeq    lr
    tst     r1, #1
    moveq   r5, r3
    orrne   r12, r5, r3, lsl #8
    strhne  r12, [r1, #-1]
    add     r1, r1, #1
    bx      lr

@ Store a pending odd byte with a zero high byte (U-2674).
emit_flush:
    cmp     r4, #0
    bxeq    lr
    tst     r1, #1
    strhne  r5, [r1, #-1]
    bx      lr

stream_end:
    bl      emit_flush
    b       swi_return

swi_lz77_wram:
    mov     r4, #0
    b       lz77
swi_lz77_vram:
    mov     r4, #1
    bic     r1, r1, #1
lz77:
    tst     r0, #0x0E000000
    beq     swi_return
    ldr     r6, [r0], #4
    and     r12, r6, #0xF0
    cmp     r12, #0x10
    bne     swi_return
    lsr     r2, r6, #8                  @ bytes left
    mov     r6, r1                      @ start of the window
lz_flags:
    cmp     r2, #0
    beq     stream_end
    ldrb    r7, [r0], #1
    mov     r8, #8
lz_token:
    cmp     r2, #0
    beq     stream_end
    tst     r7, #0x80
    bne     lz_reference
    ldrb    r3, [r0], #1
    bl      emit
    sub     r2, r2, #1
    b       lz_next
lz_reference:
    ldrb    r9, [r0], #1
    ldrb    r10, [r0], #1
    and     r11, r9, #0x0F
    orr     r10, r10, r11, lsl #8
    add     r10, r10, #1                @ distance
    lsr     r9, r9, #4
    add     r9, r9, #3                  @ length
    sub     r11, r1, r6
    cmp     r10, r11
    bhi     swi_return                  @ before the window: stop here
lz_copy:
    sub     r11, r1, r10
    ldrb    r3, [r11]
    bl      emit
    subs    r2, r2, #1
    beq     stream_end
    subs    r9, r9, #1
    bne     lz_copy
lz_next:
    lsl     r7, r7, #1
    subs    r8, r8, #1
    bne     lz_token
    b       lz_flags

swi_rl_wram:
    mov     r4, #0
    b       run_length
swi_rl_vram:
    mov     r4, #1
    bic     r1, r1, #1
run_length:
    tst     r0, #0x0E000000
    beq     swi_return
    ldr     r6, [r0], #4
    and     r12, r6, #0xF0
    cmp     r12, #0x30
    bne     swi_return
    lsr     r2, r6, #8
rl_block:
    cmp     r2, #0
    beq     stream_end
    ldrb    r7, [r0], #1
    and     r8, r7, #0x7F
    tst     r7, #0x80
    bne     rl_run
    add     r8, r8, #1
rl_literal:
    ldrb    r3, [r0], #1
    bl      emit
    subs    r2, r2, #1
    beq     stream_end
    subs    r8, r8, #1
    bne     rl_literal
    b       rl_block
rl_run:
    add     r8, r8, #3
    ldrb    r3, [r0], #1
1:
    bl      emit
    subs    r2, r2, #1
    beq     stream_end
    subs    r8, r8, #1
    bne     1b
    b       rl_block

swi_diff8_wram:
    mov     r4, #0
    b       diff8
swi_diff8_vram:
    mov     r4, #1
    bic     r1, r1, #1
diff8:
    tst     r0, #0x0E000000
    beq     swi_return
    ldr     r6, [r0], #4
    and     r12, r6, #0xFF
    cmp     r12, #0x81
    bne     swi_return
    lsr     r2, r6, #8
    mov     r7, #0                      @ running sum
1:
    cmp     r2, #0
    beq     stream_end
    ldrb    r3, [r0], #1
    add     r7, r7, r3
    and     r3, r7, #0xFF
    bl      emit
    sub     r2, r2, #1
    b       1b

swi_diff16:
    tst     r0, #0x0E000000
    beq     swi_return
    ldr     r6, [r0], #4
    and     r12, r6, #0xFF
    cmp     r12, #0x82
    bne     swi_return
    lsr     r2, r6, #8
    bic     r1, r1, #1
    mov     r7, #0
1:
    cmp     r2, #0
    beq     swi_return
    ldrh    r3, [r0], #2
    add     r7, r7, r3
    subs    r2, r2, #2
    blo     2f
    strh    r7, [r1], #2
    b       1b
2:
    and     r7, r7, #0xFF               @ odd length: zero high byte
    strh    r7, [r1]
    b       swi_return

@ r0 = stream, r1 = output, r2 = root, r3 = tree end, r4 = node,
@ r5 = stream word, r6 = bits left, r7 = output word, r8 = bits in it,
@ r9 = symbol width, r10 = symbols left.
swi_huffman:
    tst     r0, #0x0E000000
    beq     swi_return
    ldr     r6, [r0]
    and     r12, r6, #0xF0
    cmp     r12, #0x20
    bne     swi_return
    and     r9, r6, #0x0F
    cmp     r9, #4
    cmpne   r9, #8
    bne     swi_return
    lsrs    r10, r6, #8
    beq     swi_return
    cmp     r9, #4
    lsleq   r10, r10, #1
    ldrb    r3, [r0, #4]                @ tree size byte N
    add     r2, r0, #5
    add     r3, r3, #1
    add     r3, r0, r3, lsl #1
    add     r3, r3, #4                  @ source + 4 + 2 * (N + 1)
    mov     r0, r3
    mov     r6, #0
    mov     r7, #0
    mov     r8, #0
    mov     r4, r2
huffman_bit:
    cmp     r6, #0
    bne     2f
    tst     r0, #2                      @ an even N puts the stream there
    ldreq   r5, [r0], #4
    ldrhne  r5, [r0], #2
    ldrhne  r12, [r0], #2
    orrne   r5, r5, r12, lsl #16
    mov     r6, #32
2:
    ldrb    r11, [r4]
    and     r12, r11, #0x3F
    add     r12, r12, #1
    bic     lr, r4, #1
    add     r12, lr, r12, lsl #1        @ first child
    lsls    r5, r5, #1                  @ carry = path bit
    addcs   r12, r12, #1
    lslcs   r11, r11, #1                @ child 1's leaf flag into bit 7
    cmp     r12, r3
    bhs     swi_return                  @ edge leaves the tree
    sub     r6, r6, #1
    tst     r11, #0x80
    movne   r4, r2
    moveq   r4, r12
    beq     huffman_bit
    ldrb    lr, [r12]
    cmp     r9, #4
    andeq   lr, lr, #0x0F
    orr     r7, r7, lr, lsl r8
    add     r8, r8, r9
    cmp     r8, #32
    strhs   r7, [r1], #4
    movhs   r7, #0
    movhs   r8, #0
    subs    r10, r10, #1
    bne     huffman_bit
    cmp     r8, #0
    strne   r7, [r1]
    b       swi_return

    .ltorg

@ ------------------------------------------------- sound
@ Level bits 1-9 of SOUNDBIAS, one step per eight delay turns.
swi_sound_bias:
    cmp     r0, #0
    movne   r0, #0x100
    ldr     r1, =0x04000088
    ldrh    r2, [r1]
1:
    lsl     r3, r2, #22
    lsr     r3, r3, #23
    cmp     r3, r0
    beq     swi_return
    addlo   r2, r2, #2
    subhi   r2, r2, #2
    strh    r2, [r1]
    mov     r3, #8
2:
    subs    r3, r3, #1
    bne     2b
    b       1b

swi_sound_driver_init:
    ldr     r1, =SOUND_AREA
    str     r0, [r1]
    mov     r2, #0
    strb    r2, [r0, #4]
    strb    r2, [r0, #5]
    ldr     r2, =SOUND_ID
    str     r2, [r0]
    b       swi_return

swi_sound_driver_mode:
    tst     r0, #0x80
    beq     swi_return
    ldr     r1, =SOUND_AREA
    ldr     r1, [r1]
    cmp     r1, #0
    beq     swi_return
    ldr     r2, [r1]
    ldr     r3, =SOUND_ID
    cmp     r2, r3
    bne     swi_return
    and     r0, r0, #0x7F
    strb    r0, [r1, #5]
    b       swi_return

@ Note 12: base * 2^((key - 180 + fine/256) / 12), truncated. That is
@ base * 2^(s/12) * 2^(fine/3072) * 2^(q - 15) with key = 12q + s.
swi_midi_key_to_freq:
    ldr     r4, [r0, #4]
    and     r1, r1, #0xFF
    and     r2, r2, #0xFF
    mov     r3, #0
1:
    cmp     r1, #12
    subhs   r1, r1, #12
    addhs   r3, r3, #1
    bhs     1b
    ldr     r5, =semitone_table
    ldr     r5, [r5, r1, lsl #2]
    ldr     r6, =fine_table
    ldr     r6, [r6, r2, lsl #2]
    umull   r7, r8, r5, r6              @ Q62
    lsl     r8, r8, #1
    orr     r8, r8, r7, lsr #31         @ ratio, Q31
    umull   r5, r6, r4, r8              @ base * ratio, Q31
    rsb     r7, r3, #46                 @ 31 - (q - 15): 25..46
    subs    r8, r7, #32
    lsrhs   r0, r6, r8
    bhs     2f
    lsrs    r8, r6, r7
    mvnne   r0, #0                      @ saturate
    bne     2f
    lsr     r0, r5, r7
    rsb     r8, r7, #32
    orr     r0, r0, r6, lsl r8
2:
    str     r0, [sp]
    b       swi_return

@ 36 callable words, all the same veneer.
swi_jump_list:
    ldr     r1, =jump_return
    mov     r2, #36
1:
    str     r1, [r0], #4
    subs    r2, r2, #1
    bne     1b
    b       swi_return

jump_return:
    bx      lr

    .ltorg

@ ------------------------------------------------- cable boot, shared
@ Both ends use r5 = 1 for Multiplayer, r9 = keystream state, r10 = CRC,
@ r11 = receiver address of the current word.

mb_crc_init:
    cmp     r5, #1
    ldreq   r10, =0xFFF8
    ldrne   r10, =0xC387
    bx      lr

@ CRC step over the word in r12. Clobbers r1, r2.
mb_crc:
    cmp     r5, #1
    ldreq   r2, =0xA517
    ldrne   r2, =0xC37B
    eor     r10, r10, r12
    mov     r1, #32
1:
    lsrs    r10, r10, #1
    eorcs   r10, r10, r2
    subs    r1, r1, #1
    bne     1b
    bx      lr

@ Encrypt or decrypt r0 for the address r11. Clobbers r1, r2.
mb_crypt:
    ldr     r1, =0x6F646573
    mul     r2, r9, r1
    add     r9, r2, #1
    eor     r0, r0, r9
    cmp     r5, #1
    ldreq   r1, =0x6465646F
    ldrne   r1, =0x43202F2F
    eor     r0, r0, r1
    rsb     r1, r11, #0
    eor     r0, r0, r1
    bx      lr

    .ltorg

@ ------------------------------------------------- MultiBoot sender
@ r4 = 04000100, r6 = participant mask, r7 = payload, r8 = words left.
@ Locals: [sp] integrity word, [sp, #4] wire word; the caller's r0 (the
@ parameter block) is then at [sp, #8].

    .macro  SLOT_BYTE reg, bit, shift
    tst     r6, #\bit
    moveq   \reg, #0xFF
    beq     .Lslot\@
    lsr     r12, \reg, #8
    cmp     r12, #0x73
    bne     mb_fail
    and     \reg, \reg, #0xFF
.Lslot\@:
    orr     r0, r0, \reg, lsl #\shift
    .endm

    .macro  LOW16 reg, from
    lsl     \reg, \from, #16
    lsr     \reg, \reg, #16
    .endm

swi_multiboot:
    sub     sp, sp, #8
    cmp     r1, #2
    bhi     mb_fail
    mov     r5, r1
    ldr     r7, [r0, #0x20]
    ldr     r2, [r0, #0x24]
    tst     r7, #3
    bne     mb_fail
    subs    r8, r2, r7
    blo     mb_fail
    tst     r8, #0x0F
    bne     mb_fail
    cmp     r8, #0x100
    blo     mb_fail
    ldr     r2, =0x3FF40
    cmp     r8, r2
    bhi     mb_fail
    ldrb    r6, [r0, #0x1E]
    ands    r6, r6, #0x0E
    beq     mb_fail
    cmp     r5, #1
    beq     1f
    cmp     r6, #0x02                   @ Normal32 has one receiver
    bne     mb_fail
1:
    ldr     r4, =0x04000100
    mov     r0, #0
    strh    r0, [r4, #0x34]
    cmp     r5, #1
    ldreq   r0, =0x2003                 @ Multiplayer, 115200
    ldrlo   r0, =0x1001                 @ Normal32, internal, 256 KHz
    ldrhi   r0, =0x1003                 @ Normal32, internal, 2 MHz
    strh    r0, [r4, #0x28]
    mov     r12, #QUIET_TURNS
1:
    subs    r12, r12, #1
    bne     1b

    lsr     r8, r8, #2                  @ words
    sub     r0, r8, #0x34
    bl      xfer
    ldr     r12, [sp, #8]
    ldrb    r0, [r12, #0x14]            @ hh
    SLOT_BYTE r1, 2, 8
    SLOT_BYTE r2, 4, 16
    SLOT_BYTE r3, 8, 24
    str     r0, [sp]

    ldr     r12, [sp, #8]
    ldrb    r9, [r12, #0x1C]            @ pp
    ldrb    r0, [r12, #0x19]
    orr     r9, r9, r0, lsl #8
    ldrb    r0, [r12, #0x1A]
    orr     r9, r9, r0, lsl #16
    ldrb    r0, [r12, #0x1B]
    orr     r9, r9, r0, lsl #24
    bl      mb_crc_init
    ldr     r11, =MB_ENTRY

mb_send_word:
    ldr     r12, [r7], #4
    bl      mb_crc
    mov     r0, r12
    bl      mb_crypt
    cmp     r5, #1
    beq     mb_send_halves
    bl      xfer
    LOW16   r0, r11
    bl      expect
    bne     mb_fail
    b       mb_word_sent
mb_send_halves:
    str     r0, [sp, #4]
    LOW16   r0, r0
    bl      xfer
    LOW16   r0, r11
    bl      expect
    bne     mb_fail
    ldr     r0, [sp, #4]
    lsr     r0, r0, #16
    bl      xfer
    add     r0, r11, #2
    LOW16   r0, r0
    bl      expect
    bne     mb_fail
mb_word_sent:
    add     r11, r11, #4
    subs    r8, r8, #1
    bne     mb_send_word

    ldr     r12, [sp]
    bl      mb_crc
    cmp     r5, #1                      @ about 1/16 s of polls
    ldreq   r8, =170
    ldrlo   r8, =400
    ldrhi   r8, =1220
mb_poll:
    mov     r0, #0x65
    bl      xfer
    mov     r0, #0x75
    bl      expect
    beq     mb_confirm
    subs    r8, r8, #1
    bne     mb_poll
    b       mb_fail
mb_confirm:
    mov     r0, #0x66
    bl      xfer
    mov     r0, #0x75
    bl      expect
    bne     mb_fail
    mov     r0, r10
    bl      xfer
    mov     r0, r10
    bl      expect
    bne     mb_fail
    mov     r0, #0
    b       mb_done
mb_fail:
    mov     r0, #1
mb_done:
    add     sp, sp, #8
    str     r0, [sp]
    b       swi_return

@ One exchange as parent: send r0; replies of receivers 1-3 in r1-r3.
@ Normal32 replies arrive in the high halfword. Clobbers r12.
xfer:
    mov     r12, #GAP_TURNS
1:
    subs    r12, r12, #1
    bne     1b
    cmp     r5, #1
    strheq  r0, [r4, #0x2A]
    strne   r0, [r4, #0x20]
    ldrh    r1, [r4, #0x28]
    orr     r1, r1, #0x80
    strh    r1, [r4, #0x28]
    mov     r12, #WAIT_TURNS
2:
    ldrh    r1, [r4, #0x28]
    tst     r1, #0x80
    beq     3f
    subs    r12, r12, #1
    bne     2b
    b       mb_fail
3:
    ldrh    r1, [r4, #0x22]
    cmp     r5, #1
    ldrheq  r2, [r4, #0x24]
    ldrheq  r3, [r4, #0x26]
    ldrne   r2, =0xFFFF
    movne   r3, r2
    bx      lr

@ Z set when every participant replied r0.
expect:
    tst     r6, #2
    cmpne   r1, r0
    bxne    lr
    tst     r6, #4
    cmpne   r2, r0
    bxne    lr
    tst     r6, #8
    cmpne   r3, r0
    bx      lr

    .ltorg

@ ------------------------------------------------- cable boot receiver
@ Notes 13-16. r4 = 04000100, r6 = own one-hot id, r7 = header pointer
@ then word in flight, r8 = count, r9 = previous command (echo) then
@ keystream. Locals: pp, hh, cc word, integrity word, id, mask y.
@ A timeout or a protocol error starts over.
    .equ L_PP,    0
    .equ L_HH,    4
    .equ L_CC,    8
    .equ L_FINAL, 12
    .equ L_ID,    16
    .equ L_Y,     20
    .equ L_SIZE,  24

cable_wait:
    sub     sp, sp, #L_SIZE
    ldr     r4, =0x04000100
    mov     r5, #0                      @ listen in Normal32 first
cb_restart:
    mov     r0, #0
    strh    r0, [r4, #0x34]
    cmp     r5, #1
    ldreq   r0, =0x6003                 @ Multiplayer, IRQ flag
    ldrne   r0, =0x5000                 @ Normal32, external clock, IRQ flag
    strh    r0, [r4, #0x28]
    mov     r9, #0
    mov     r0, #0                      @ 0000 on mode entry
    mov     r1, #0
    bl      cb_arm
    mov     r12, #LONG_TURNS
    bl      cb_wait
    beq     cb_switch                   @ nobody: try the other mode
    LOW16   r9, r0
    lsr     r1, r9, #8
    cmp     r1, #0x62
    bne     cb_switch
    cmp     r5, #1
    movne   r0, #1
    bne     1f
    ldrh    r0, [r4, #0x28]
    lsr     r0, r0, #4
    ands    r0, r0, #3                  @ assigned slot
    beq     cb_switch
1:
    str     r0, [sp, #L_ID]
    mov     r6, #1
    lsl     r6, r6, r0                  @ x = 02, 04 or 08
cb_probe:
    orr     r0, r6, #0x7200
    bl      cb_exchange
    lsr     r1, r0, #8
    cmp     r1, #0x62
    beq     cb_probe
    cmp     r1, #0x61
    bne     cb_restart
    and     r1, r0, #0xFF
    tst     r1, r6
    beq     cb_restart                  @ not selected
    str     r1, [sp, #L_Y]

    mov     r7, #EWRAM
    mov     r8, #0x60
cb_header:
    orr     r0, r6, r8, lsl #8          @ NN00 + x
    bl      cb_exchange
    strh    r0, [r7], #2
    subs    r8, r8, #1
    bne     cb_header
    mov     r0, r6                      @ 0000 + x
    bl      cb_exchange
    lsr     r1, r0, #8
    cmp     r1, #0x62
    bne     cb_restart
    orr     r0, r6, #0x7200
    bl      cb_exchange
    lsr     r1, r0, #8
    cmp     r1, #0x62
    bne     cb_restart
cb_palette:
    orr     r0, r6, #0x7200
    bl      cb_exchange
    lsr     r1, r0, #8
    cmp     r1, #0x62
    beq     cb_palette
    cmp     r1, #0x63
    bne     cb_restart
cb_client:
    and     r0, r0, #0xFF
    str     r0, [sp, #L_PP]
    ldr     r0, =(0x7300 | CLIENT_BYTE)
    bl      cb_exchange
    lsr     r1, r0, #8
    cmp     r1, #0x63
    beq     cb_client
    cmp     r1, #0x64
    bne     cb_restart
    and     r0, r0, #0xFF
    str     r0, [sp, #L_HH]

    mov     r2, #CLIENT_BYTE
    bl      cb_slots                    @ cc1 | cc2 << 8 | cc3 << 16
    str     r0, [sp, #L_CC]
    add     r1, r0, r0, lsr #8
    add     r1, r1, r0, lsr #16
    add     r1, r1, #0x11
    and     r1, r1, #0xFF
    ldr     r2, [sp, #L_HH]
    cmp     r1, r2
    bne     cb_restart

    ldr     r0, =(0x7300 | REPLY_BYTE)
    mov     r1, r9
    bl      cb_arm
    mov     r12, #LONG_TURNS            @ spans the sender's quiet delay
    bl      cb_wait
    beq     cb_restart
    LOW16   r8, r0                      @ length field
    mov     r2, #REPLY_BYTE
    bl      cb_slots
    ldr     r1, [sp, #L_HH]
    orr     r0, r1, r0, lsl #8
    str     r0, [sp, #L_FINAL]
    add     r8, r8, #0x34               @ words
    cmp     r8, #0x40
    blo     cb_restart
    ldr     r0, =0xFFD0
    cmp     r8, r0
    bhi     cb_restart
    tst     r8, #3
    bne     cb_restart

    ldr     r9, [sp, #L_CC]
    ldr     r0, [sp, #L_PP]
    orr     r9, r0, r9, lsl #8
    bl      mb_crc_init
    ldr     r11, =MB_ENTRY
    LOW16   r0, r11
    mov     r1, #0
    bl      cb_arm
cb_data:
    mov     r12, #WAIT_TURNS
    bl      cb_wait
    beq     cb_restart
    cmp     r5, #1
    bne     1f
    LOW16   r7, r0
    add     r0, r11, #2
    LOW16   r0, r0
    mov     r1, #0
    bl      cb_arm
    mov     r12, #WAIT_TURNS
    bl      cb_wait
    beq     cb_restart
    orr     r0, r7, r0, lsl #16
1:
    mov     r7, r0
    add     r0, r11, #4                 @ arm the next reply before working
    LOW16   r0, r0
    cmp     r8, #1
    moveq   r0, #0x74
    mov     r1, #0
    bl      cb_arm
    mov     r0, r7
    bl      mb_crypt
    str     r0, [r11]
    mov     r12, r0
    bl      mb_crc
    add     r11, r11, #4
    subs    r8, r8, #1
    bne     cb_data

    ldr     r12, [sp, #L_FINAL]
    bl      mb_crc
cb_confirm:
    mov     r12, #WAIT_TURNS
    bl      cb_wait
    beq     cb_restart
    LOW16   r0, r0
    cmp     r0, #0x65
    bne     1f
    mov     r0, #0x75
    mov     r1, #0
    bl      cb_arm
    b       cb_confirm
1:
    cmp     r0, #0x66
    bne     cb_restart
    mov     r0, r10
    mov     r1, #0
    bl      cb_arm
    mov     r12, #WAIT_TURNS
    bl      cb_wait
    beq     cb_restart
    LOW16   r0, r0
    cmp     r0, r10
    bne     cb_restart

    mov     r0, #EWRAM
    cmp     r5, #1
    moveq   r1, #3
    movne   r1, #2
    strb    r1, [r0, #0xC4]             @ transfer mode
    ldr     r1, [sp, #L_ID]
    strb    r1, [r0, #0xC5]             @ receiver id
    add     sp, sp, #L_SIZE
    bl      reset_serial
    ldr     r4, =MB_ENTRY
    b       boot_program

cb_switch:
    eor     r5, r5, #1
    b       cb_restart

@ Arm one exchange with the reply r0 (and, in Normal32, the echo r1 in the
@ low halfword). Clobbers r1-r3 and the flags.
cb_arm:
    ldr     r2, =0x04000200
    mov     r3, #0x80
    strh    r3, [r2, #2]                @ acknowledge the serial flag
    cmp     r5, #1
    strheq  r0, [r4, #0x2A]
    bxeq    lr
    orr     r1, r1, r0, lsl #16
    str     r1, [r4, #0x20]
    ldrh    r1, [r4, #0x28]
    orr     r1, r1, #0x80
    strh    r1, [r4, #0x28]
    bx      lr

@ Wait r12 poll turns for the exchange. Z set on timeout; otherwise r0 is
@ the parent's word. Clobbers r1, r12.
cb_wait:
    ldr     r1, =0x04000200
1:
    ldrh    r0, [r1, #2]
    tst     r0, #0x80
    bne     2f
    subs    r12, r12, #1
    bne     1b
    bx      lr
2:
    cmp     r5, #1
    ldrheq  r0, [r4, #0x20]             @ SIOMULTI0
    ldrne   r0, [r4, #0x20]             @ SIODATA32
    movs    r1, #1
    bx      lr

@ Reply r0, receive a command into r0 and r9, or start over.
@ Clobbers r1-r3, r11, r12.
cb_exchange:
    mov     r11, lr
    mov     r1, r9
    bl      cb_arm
    mov     r12, #WAIT_TURNS
    bl      cb_wait
    beq     cb_restart
    LOW16   r0, r0
    mov     r9, r0
    bx      r11

@ Low reply bytes of receivers 1-3 from the last exchange, FF for those
@ not selected. r2 = own byte. Returns r0 = b1 | b2 << 8 | b3 << 16.
@ Clobbers r1, r3.
cb_slots:
    cmp     r5, #1
    ldrne   r0, =0x00FFFF00
    orrne   r0, r0, r2
    bxne    lr
    ldr     r3, [sp, #L_Y]
    ldrh    r0, [r4, #0x22]
    and     r0, r0, #0xFF
    tst     r3, #2
    moveq   r0, #0xFF
    ldrh    r1, [r4, #0x24]
    and     r1, r1, #0xFF
    tst     r3, #4
    moveq   r1, #0xFF
    orr     r0, r0, r1, lsl #8
    ldrh    r1, [r4, #0x26]
    and     r1, r1, #0xFF
    tst     r3, #8
    moveq   r1, #0xFF
    orr     r0, r0, r1, lsl #16
    bx      lr

    .ltorg

    .include "tables.inc"

    .org    0x4000
