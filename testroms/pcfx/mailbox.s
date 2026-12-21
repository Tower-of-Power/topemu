/* SPDX-License-Identifier: MPL-2.0 */

    .section .text.boot,"ax",@progbits
    .balign 2
    .global _start
    .type _start,@function
_start:
    movea lo(mailbox), r0, r1
    st.w  r0, 4[r1]
    movhi 0x5846, r0, r2
    ori   0x4350, r2, r2
    st.w  r2, 0[r1]

    movea 19, r0, r2
    addi  23, r2, r2
    st.w  r2, 8[r1]
    movea 42, r0, r3
    cmp   r3, r2
    mov   1, r3
    be    .Lpublish
    mov   2, r3
.Lpublish:
    st.w  r3, 4[r1]

    .global fixture_done
fixture_done:
.Ldone:
    br    .Ldone
    .size _start, . - _start

    .section .reset,"ax",@progbits
    .balign 2
    .global _reset
    .type _reset,@function
_reset:
    movhi hi(_start), r0, r1
    movea lo(_start), r1, r1
    jmp   [r1]
    .size _reset, . - _reset
