@ SPDX-License-Identifier: MPL-2.0
@ T0 system instructions: MRS, MSR, CPS, hints and barriers. The core stores the special
@ registers and gives only the flags an effect. Assembled for Armv6-M.
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

@ ---- hints and barriers retire without changing anything ----
    movs r0, #7
    nop
    yield
    wfe
    wfi
    sev
    dmb sy
    dsb sy
    isb sy
    out r0            @ =0x00000007

@ ---- PRIMASK through CPS and MRS/MSR ----
    cpsid i
    mrs r0, primask
    out r0            @ =0x00000001
    cpsie i
    mrs r0, primask
    out r0            @ =0x00000000
    movs r0, #1
    msr primask, r0
    mrs r1, primask
    out r1            @ =0x00000001
    movs r0, #2
    msr primask, r0
    mrs r1, primask
    out r1            @ =0x00000000

@ ---- CONTROL keeps two bits, PSP is a plain register, MSP is SP ----
    movs r0, #0xFF
    msr control, r0
    mrs r1, control
    out r1            @ =0x00000003
    ldr r0, =0x20004000
    msr psp, r0
    mrs r1, psp
    out r1            @ =0x20004000
    mov r2, sp
    mrs r1, msp
    subs r1, r1, r2
    out r1            @ =0x00000000
    ldr r0, =0x2000E000
    msr msp, r0
    mov r1, sp
    out r1            @ =0x2000E000
    ldr r0, =0x2000F000
    msr msp, r0
    mov r1, sp
    out r1            @ =0x2000F000

@ ---- the status registers ----
    ldr r0, =0xF8000000
    msr apsr_nzcvq, r0
    mrs r1, apsr
    out r1            @ =0xF8000000
    flags             @ =0xF8000000
    mrs r1, xpsr
    out r1            @ =0xF9000000
    mrs r1, ipsr
    out r1            @ =0x00000000
    mrs r1, epsr
    out r1            @ =0x01000000
    mrs r1, iapsr
    out r1            @ =0xF8000000
    mrs r1, eapsr
    out r1            @ =0xF9000000
    movs r0, #0
    msr apsr_nzcvq, r0
    mrs r1, apsr
    out r1            @ =0x00000000
    bkpt #0
    .ltorg
