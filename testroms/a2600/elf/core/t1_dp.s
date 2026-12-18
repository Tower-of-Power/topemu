@ SPDX-License-Identifier: MPL-2.0
@ T1 data processing: modified immediates, shifted registers, register-controlled shifts, MOVW
@ and MOVT, ADDW and SUBW, extends with rotation, bit-field, saturation, CLZ, RBIT, REV,
@ multiplies and divides. Assembled for Armv7-M. Expectations are derived by hand from the
@ Armv7-M manual.
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

    @ Clear the sticky Q flag (and the other flags).
    .macro clrq
    mov.w r5, #0
    msr apsr_nzcvq, r5
    .endm

@ ---- ThumbExpandImm: the four replication patterns and a rotated byte ----
    mov.w r1, #0x00AB00AB
    out r1            @ =0x00AB00AB
    mov.w r1, #0xAB00AB00
    out r1            @ =0xAB00AB00
    mov.w r1, #0xABABABAB
    out r1            @ =0xABABABAB
    mov.w r1, #0x3FC00000
    out r1            @ =0x3FC00000
    mov.w r1, #0x80000000
    out r1            @ =0x80000000
    mov.w r1, #0x00000100
    out r1            @ =0x00000100
    mvn.w r1, #0xFF
    out r1            @ =0xFFFFFF00

@ ---- the carry of a modified immediate: rotated forms set it, plain forms keep it ----
    clrc
    movs.w r1, #0x80000000
    flags             @ =0xA0000000
    clrc
    movs.w r1, #0xAB00AB00
    flags             @ =0x80000000
    setc
    movs.w r1, #0x00AB00AB
    flags             @ =0x20000000
    clrc
    movs.w r1, #0
    flags             @ =0x40000000

@ ---- logic and arithmetic with a modified immediate ----
    ldr r0, =0x12345678
    and r1, r0, #0x00FF00FF
    out r1            @ =0x00340078
    orr r1, r0, #0x00FF00FF
    out r1            @ =0x12FF56FF
    eor r1, r0, #0x00FF00FF
    out r1            @ =0x12CB5687
    bic r1, r0, #0x00FF00FF
    out r1            @ =0x12005600
    orn r1, r0, #0x00FF00FF
    out r1            @ =0xFF34FF78
    add r1, r0, #0x00FF00FF
    out r1            @ =0x13335777
    sub r1, r0, #0x00FF00FF
    out r1            @ =0x11355579
    rsb r1, r0, #0x1000
    out r1            @ =0xEDCBB988
    pool

@ ---- flag-setting forms ----
    ldr r0, =0xFFFFFFFF
    adds.w r1, r0, #1
    out r1            @ =0x00000000
    flags             @ =0x60000000
    subs.w r1, r0, #0xFF000000
    out r1            @ =0x00FFFFFF
    flags             @ =0x20000000
    tst.w r0, #0x80000000
    flags             @ =0xA0000000
    teq.w r0, #0xFFFFFFFF
    flags             @ =0x60000000
    cmn.w r0, #1
    flags             @ =0x60000000
    cmp.w r0, #0xFF000000
    flags             @ =0x20000000

@ ---- MOVW, MOVT, ADDW, SUBW ----
    movw r2, #0xBEEF
    out r2            @ =0x0000BEEF
    movt r2, #0xDEAD
    out r2            @ =0xDEADBEEF
    movw r2, #0x1234
    movt r2, #0
    out r2            @ =0x00001234
    mov.w r0, #1
    addw r2, r0, #0xFFF
    out r2            @ =0x00001000
    subw r2, r2, #0xFFF
    out r2            @ =0x00000001

@ ---- shifted register operands ----
    mov.w r0, #0x81
    ldr r1, =0x0F0F0F0F
    add.w r2, r0, r1, lsl #4
    out r2            @ =0xF0F0F171
    sub.w r2, r1, r0, lsl #4
    out r2            @ =0x0F0F06FF
    orr.w r2, r0, r1, lsr #4
    out r2            @ =0x00F0F0F1
    and.w r2, r1, r0, ror #4
    out r2            @ =0x00000008
    eor.w r2, r0, r1, asr #4
    out r2            @ =0x00F0F071
    mvn.w r2, r0, lsl #8
    out r2            @ =0xFFFF7EFF
    bic.w r2, r1, r0, lsl #4
    out r2            @ =0x0F0F070F
    orn.w r2, r1, r0, lsl #8
    out r2            @ =0xFFFF7FFF
    rsb.w r2, r0, r1, lsl #4
    out r2            @ =0xF0F0F06F
    pool

@ ---- flags of the shifted-register forms ----
    ldr r0, =0x80000000
    adds.w r2, r0, r0
    out r2            @ =0x00000000
    flags             @ =0x70000000
    mov.w r0, #0x81
    setc
    rrx r2, r0
    out r2            @ =0x80000040
    rrxs r2, r0
    flags             @ =0xA0000000
    lsls.w r2, r0, #31
    out r2            @ =0x80000000
    flags             @ =0x80000000
    lsrs.w r2, r0, #1
    out r2            @ =0x00000040
    flags             @ =0x20000000
    asrs.w r2, r0, #32
    out r2            @ =0x00000000
    flags             @ =0x40000000
    rors.w r2, r0, #8
    out r2            @ =0x81000000
    flags             @ =0xA0000000
    tst.w r0, r0, lsl #31
    flags             @ =0x40000000
    cmp.w r0, r0, lsl #1
    flags             @ =0x80000000
    cmn.w r0, r0
    flags             @ =0x00000000

@ ---- register-controlled shifts ----
    ldr r0, =0x80000001
    mov.w r1, #1
    lsl.w r2, r0, r1
    out r2            @ =0x00000002
    lsrs.w r2, r0, r1
    out r2            @ =0x40000000
    flags             @ =0x20000000
    asr.w r2, r0, r1
    out r2            @ =0xC0000000
    rors.w r2, r0, r1
    out r2            @ =0xC0000000
    flags             @ =0xA0000000
    mov.w r1, #32
    lsls.w r2, r0, r1
    out r2            @ =0x00000000
    flags             @ =0x60000000
    mov.w r1, #0x100
    setc
    lsls.w r2, r0, r1
    out r2            @ =0x80000001
    flags             @ =0xA0000000
    pool

@ ---- extends with rotation, with and without accumulation ----
    ldr r0, =0x12345678
    uxtb.w r2, r0, ror #8
    out r2            @ =0x00000056
    sxtb.w r2, r0, ror #16
    out r2            @ =0x00000034
    sxth.w r2, r0, ror #8
    out r2            @ =0x00003456
    uxth.w r2, r0, ror #24
    out r2            @ =0x00007812
    mov.w r1, #0x100
    mov.w r0, #0xFF
    sxtab r2, r1, r0
    out r2            @ =0x000000FF
    mov.w r0, #0x8000
    mov.w r1, #0x10000
    sxtah r2, r1, r0
    out r2            @ =0x00008000
    movw r0, #0x1FF
    mov.w r1, #1
    uxtab r2, r1, r0
    out r2            @ =0x00000100
    uxtah r2, r1, r0
    out r2            @ =0x00000200

@ ---- CLZ, RBIT and the wide byte reversals ----
    mov.w r0, #0
    clz r2, r0
    out r2            @ =0x00000020
    mov.w r0, #1
    clz r2, r0
    out r2            @ =0x0000001F
    mov.w r0, #0x10000
    clz r2, r0
    out r2            @ =0x0000000F
    mov.w r0, #1
    rbit r2, r0
    out r2            @ =0x80000000
    ldr r0, =0x12345678
    rbit r2, r0
    out r2            @ =0x1E6A2C48
    rev.w r2, r0
    out r2            @ =0x78563412
    rev16.w r2, r0
    out r2            @ =0x34127856
    revsh.w r2, r0
    out r2            @ =0x00007856
    movw r0, #0x80FF
    revsh.w r2, r0
    out r2            @ =0xFFFFFF80
    pool

@ ---- bit-field instructions ----
    ldr r0, =0x12345678
    ubfx r2, r0, #4, #8
    out r2            @ =0x00000067
    ubfx r2, r0, #0, #32
    out r2            @ =0x12345678
    mov.w r0, #0xF80
    sbfx r2, r0, #4, #8
    out r2            @ =0xFFFFFFF8
    mov.w r0, #0x80000000
    sbfx r2, r0, #31, #1
    out r2            @ =0xFFFFFFFF
    mvn.w r2, #0
    mov.w r0, #5
    bfi r2, r0, #8, #4
    out r2            @ =0xFFFFF5FF
    mvn.w r2, #0
    bfc r2, #4, #8
    out r2            @ =0xFFFFF00F
    ldr r0, =0xCAFEF00D
    mvn.w r2, #0
    bfi r2, r0, #0, #32
    out r2            @ =0xCAFEF00D
    mvn.w r2, #0
    bfc r2, #0, #32
    out r2            @ =0x00000000

@ ---- saturation sets the sticky Q flag ----
    clrq
    mov.w r0, #200
    ssat r2, #8, r0
    out r2            @ =0x0000007F
    flags             @ =0x08000000
    mov.w r0, #100
    ssat r2, #8, r0
    out r2            @ =0x00000064
    flags             @ =0x08000000
    clrq
    mvn.w r0, #199
    ssat r2, #8, r0
    out r2            @ =0xFFFFFF80
    flags             @ =0x08000000
    clrq
    mov.w r0, #100
    ssat r2, #8, r0
    out r2            @ =0x00000064
    flags             @ =0x00000000
    clrq
    mov.w r0, #300
    usat r2, #8, r0
    out r2            @ =0x000000FF
    flags             @ =0x08000000
    clrq
    mvn.w r0, #4
    usat r2, #8, r0
    out r2            @ =0x00000000
    flags             @ =0x08000000
    clrq
    mov.w r0, #77
    usat r2, #8, r0
    out r2            @ =0x0000004D
    flags             @ =0x00000000
    clrq
    mov.w r0, #0x1000
    ssat r2, #16, r0, lsl #4
    out r2            @ =0x00007FFF
    flags             @ =0x08000000
    clrq
    ssat r2, #16, r0, asr #4
    out r2            @ =0x00000100
    flags             @ =0x00000000
    clrq
    mov.w r0, #0x80000000
    ssat r2, #32, r0
    out r2            @ =0x80000000
    flags             @ =0x00000000
    clrq
    mov.w r0, #5
    usat r2, #0, r0
    out r2            @ =0x00000000
    flags             @ =0x08000000
    pool

@ ---- multiplies ----
    mov.w r0, #7
    mov.w r1, #6
    mov.w r3, #100
    mul r2, r0, r1
    out r2            @ =0x0000002A
    mla r2, r0, r1, r3
    out r2            @ =0x0000008E
    mls r2, r0, r1, r3
    out r2            @ =0x0000003A
    mvn.w r0, #0
    mov.w r1, #2
    smull r2, r3, r0, r1
    out r2            @ =0xFFFFFFFE
    out r3            @ =0xFFFFFFFF
    umull r2, r3, r0, r1
    out r2            @ =0xFFFFFFFE
    out r3            @ =0x00000001
    mov.w r2, #5
    mov.w r3, #0
    smlal r2, r3, r0, r1
    out r2            @ =0x00000003
    out r3            @ =0x00000000
    mvn.w r2, #0
    mov.w r3, #0
    mov.w r0, #2
    mov.w r1, #3
    umlal r2, r3, r0, r1
    out r2            @ =0x00000005
    out r3            @ =0x00000001
    mov.w r0, #0x80000000
    smull r2, r3, r0, r0
    out r2            @ =0x00000000
    out r3            @ =0x40000000

@ ---- divides: rounding toward zero, division by zero, INT_MIN / -1 ----
    mvn.w r0, #6
    mov.w r1, #2
    sdiv r2, r0, r1
    out r2            @ =0xFFFFFFFD
    mov.w r0, #7
    mvn.w r1, #1
    sdiv r2, r0, r1
    out r2            @ =0xFFFFFFFD
    mvn.w r0, #0
    mov.w r1, #2
    udiv r2, r0, r1
    out r2            @ =0x7FFFFFFF
    mov.w r1, #0
    sdiv r2, r0, r1
    out r2            @ =0x00000000
    udiv r2, r0, r1
    out r2            @ =0x00000000
    mov.w r0, #0x80000000
    mvn.w r1, #0
    sdiv r2, r0, r1
    out r2            @ =0x80000000
    mov.w r0, #100
    mov.w r1, #7
    sdiv r2, r0, r1
    out r2            @ =0x0000000E
    udiv r2, r0, r1
    out r2            @ =0x0000000E
    mov.w r0, #0x80000000
    mov.w r1, #2
    sdiv r2, r0, r1
    out r2            @ =0xC0000000
    udiv r2, r0, r1
    out r2            @ =0x40000000
    bkpt #0
    .ltorg
