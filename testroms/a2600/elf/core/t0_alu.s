@ SPDX-License-Identifier: MPL-2.0
@ T0 data processing: shifts, add and subtract with flags, compares, logic, multiply, extends,
@ byte reversal, high-register moves and SP arithmetic. Assembled for Armv6-M. Every result
@ and flag word carries the value derived by hand from the Armv6-M/Armv7-M manuals.
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

@ ---- shifts by immediate (r0 = 0x80000001) ----
    ldr r0, =0x80000001
    lsls r1, r0, #1
    out r1            @ =0x00000002
    flags             @ =0x20000000
    lsls r1, r0, #0
    out r1            @ =0x80000001
    flags             @ =0xA0000000
    lsrs r1, r0, #1
    out r1            @ =0x40000000
    flags             @ =0x20000000
    lsrs r1, r0, #32
    out r1            @ =0x00000000
    flags             @ =0x60000000
    asrs r1, r0, #32
    out r1            @ =0xFFFFFFFF
    flags             @ =0xA0000000
    asrs r1, r0, #4
    out r1            @ =0xF8000000
    flags             @ =0x80000000
    lsrs r1, r0, #31
    out r1            @ =0x00000001
    flags             @ =0x00000000
    pool

@ ---- shifts by register: amounts 0, 32, 33, 256, 40 ----
    setc
    ldr r0, =0x80000001
    movs r2, #32
    lsls r0, r2
    out r0            @ =0x00000000
    flags             @ =0x60000000
    ldr r0, =0x80000001
    movs r2, #33
    lsls r0, r2
    out r0            @ =0x00000000
    flags             @ =0x40000000
    setc
    ldr r0, =0x80000001
    movs r2, #0
    lsls r0, r2
    out r0            @ =0x80000001
    flags             @ =0xA0000000
    setc
    ldr r0, =0x80000001
    ldr r2, =0x100
    lsrs r0, r2
    out r0            @ =0x80000001
    flags             @ =0xA0000000
    ldr r0, =0x80000001
    movs r2, #32
    lsrs r0, r2
    out r0            @ =0x00000000
    flags             @ =0x60000000
    ldr r0, =0x80000001
    movs r2, #33
    lsrs r0, r2
    out r0            @ =0x00000000
    flags             @ =0x40000000
    ldr r0, =0x80000001
    movs r2, #40
    asrs r0, r2
    out r0            @ =0xFFFFFFFF
    flags             @ =0xA0000000
    pool
    ldr r0, =0x80000001
    movs r2, #4
    rors r0, r2
    out r0            @ =0x18000000
    flags             @ =0x00000000
    ldr r0, =0x80000001
    movs r2, #32
    rors r0, r2
    out r0            @ =0x80000001
    flags             @ =0xA0000000
    ldr r0, =0x80000001
    movs r2, #36
    rors r0, r2
    out r0            @ =0x18000000
    flags             @ =0x00000000

@ ---- add and subtract: carry and overflow corners ----
    ldr r0, =0x7FFFFFFF
    movs r1, #1
    adds r2, r0, r1
    out r2            @ =0x80000000
    flags             @ =0x90000000
    ldr r0, =0xFFFFFFFF
    adds r2, r0, r1
    out r2            @ =0x00000000
    flags             @ =0x60000000
    ldr r0, =0x80000000
    ldr r1, =0x80000000
    adds r2, r0, r1
    out r2            @ =0x00000000
    flags             @ =0x70000000
    movs r0, #5
    movs r1, #5
    subs r2, r0, r1
    out r2            @ =0x00000000
    flags             @ =0x60000000
    movs r0, #3
    movs r1, #5
    subs r2, r0, r1
    out r2            @ =0xFFFFFFFE
    flags             @ =0x80000000
    ldr r0, =0x80000000
    movs r1, #1
    subs r2, r0, r1
    out r2            @ =0x7FFFFFFF
    flags             @ =0x30000000
    ldr r0, =0x7FFFFFFF
    ldr r1, =0xFFFFFFFF
    subs r2, r0, r1
    out r2            @ =0x80000000
    flags             @ =0x90000000
    pool

@ ---- immediate forms ----
    movs r1, #10
    adds r2, r1, #7
    out r2            @ =0x00000011
    flags             @ =0x00000000
    subs r2, r1, #7
    out r2            @ =0x00000003
    flags             @ =0x20000000
    movs r0, #200
    adds r0, #100
    out r0            @ =0x0000012C
    flags             @ =0x00000000
    subs r0, #255
    out r0            @ =0x0000002D
    flags             @ =0x20000000
    cmp r0, #45
    flags             @ =0x60000000
    cmp r0, #46
    flags             @ =0x80000000
    movs r0, #0
    flags             @ =0x40000000

@ ---- logic keeps C (setc gives C=1) ----
    setc
    ldr r0, =0xFF00FF00
    ldr r1, =0x0FF00FF0
    ands r0, r1
    out r0            @ =0x0F000F00
    flags             @ =0x20000000
    ldr r0, =0xFF00FF00
    eors r0, r1
    out r0            @ =0xF0F0F0F0
    flags             @ =0xA0000000
    ldr r0, =0xFF00FF00
    orrs r0, r1
    out r0            @ =0xFFF0FFF0
    flags             @ =0xA0000000
    ldr r0, =0xFF00FF00
    bics r0, r1
    out r0            @ =0xF000F000
    flags             @ =0xA0000000
    ldr r0, =0xFF00FF00
    mvns r1, r0
    out r1            @ =0x00FF00FF
    flags             @ =0x20000000
    pool

@ ---- compares and tests ----
    clrc
    movs r0, #0xF0
    movs r1, #0x0F
    tst r0, r1
    flags             @ =0x40000000
    movs r0, #5
    movs r1, #7
    cmp r0, r1
    flags             @ =0x80000000
    cmp r1, r0
    flags             @ =0x20000000
    ldr r0, =0xFFFFFFFF
    movs r1, #1
    cmn r0, r1
    flags             @ =0x60000000
    ldr r0, =0x7FFFFFFF
    cmn r0, r1
    flags             @ =0x90000000

@ ---- negate ----
    movs r0, #5
    rsbs r1, r0, #0
    out r1            @ =0xFFFFFFFB
    flags             @ =0x80000000
    movs r0, #0
    rsbs r1, r0, #0
    out r1            @ =0x00000000
    flags             @ =0x60000000
    ldr r0, =0x80000000
    rsbs r1, r0, #0
    out r1            @ =0x80000000
    flags             @ =0x90000000
    pool

@ ---- add and subtract with carry ----
    setc
    ldr r0, =0xFFFFFFFF
    movs r1, #0
    adcs r0, r1
    out r0            @ =0x00000000
    flags             @ =0x60000000
    clrc
    movs r0, #5
    movs r1, #6
    adcs r0, r1
    out r0            @ =0x0000000B
    flags             @ =0x00000000
    setc
    movs r0, #10
    movs r1, #3
    sbcs r0, r1
    out r0            @ =0x00000007
    flags             @ =0x20000000
    clrc
    movs r0, #10
    movs r1, #3
    sbcs r0, r1
    out r0            @ =0x00000006
    flags             @ =0x20000000
    clrc
    movs r0, #0
    movs r1, #0
    sbcs r0, r1
    out r0            @ =0xFFFFFFFF
    flags             @ =0x80000000

@ ---- multiply keeps C and V ----
    setc
    ldr r0, =0x00010001
    ldr r1, =0x00010001
    muls r0, r1, r0
    out r0            @ =0x00020001
    flags             @ =0x20000000
    ldr r0, =0x00010000
    ldr r1, =0x00010000
    muls r0, r1, r0
    out r0            @ =0x00000000
    flags             @ =0x60000000
    ldr r0, =0xFFFFFFFF
    movs r1, #3
    muls r0, r1, r0
    out r0            @ =0xFFFFFFFD
    flags             @ =0xA0000000
    pool

@ ---- extends and byte reversal ----
    ldr r0, =0x8765FF80
    sxth r1, r0
    out r1            @ =0xFFFFFF80
    sxtb r1, r0
    out r1            @ =0xFFFFFF80
    uxth r1, r0
    out r1            @ =0x0000FF80
    uxtb r1, r0
    out r1            @ =0x00000080
    ldr r0, =0x12345678
    sxth r1, r0
    out r1            @ =0x00005678
    sxtb r1, r0
    out r1            @ =0x00000078
    ldr r0, =0x112280FF
    rev r1, r0
    out r1            @ =0xFF802211
    rev16 r1, r0
    out r1            @ =0x2211FF80
    revsh r1, r0
    out r1            @ =0xFFFFFF80
    ldr r0, =0x11223344
    rev r1, r0
    out r1            @ =0x44332211
    revsh r1, r0
    out r1            @ =0x00004433
    pool

@ ---- high registers do not touch the flags, CMP does ----
    ldr r0, =0x00001234
    mov r8, r0
    add r8, r8
    mov r1, r8
    out r1            @ =0x00002468
    cmp r8, r0
    flags             @ =0x20000000
    setc
    mov r9, r0
    add r9, r9
    flags             @ =0x60000000
    mov r10, r9
    mov r1, r10
    out r1            @ =0x00002468

@ ---- SP arithmetic ----
    mov r1, sp
    out r1            @ =0x2000F000
    sub sp, sp, #16
    add r2, sp, #8
    out r2            @ =0x2000EFF8
    mov r1, sp
    out r1            @ =0x2000EFF0
    add sp, sp, #16
    mov r1, sp
    out r1            @ =0x2000F000

@ ---- the immediate forms of MOV leave C alone ----
    setc
    movs r0, #0
    flags             @ =0x60000000
    movs r0, #0x80
    flags             @ =0x20000000
    bkpt #0
    .ltorg
