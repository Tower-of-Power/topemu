@ SPDX-License-Identifier: MPL-2.0
@ Scripted caller (issue #425), Armv6-M. A tiny interpreter that calls host functions from a
@ table, so that the host-call tests can drive every function of the vcsLib interface without
@ one program each. The Rust tests write the script into `script` (the first object of .data,
@ address $0020_0000) before the first bus cycle. Every entry is five words:
@     function, r0, r1, r2, r3
@ A function pointer of 0 ends the script and 1 means "spin": r0 iterations of a two
@ instruction loop (the Arm computing instead of calling). The value each call returns in R0
@ is stored in `results`, one word per call (spins store nothing).
    .syntax unified
    .thumb

    .section .text.main,"ax",%progbits
    .p2align 2
    .global elf_main
    .thumb_func
elf_main:
    push    {r4, r5, r6, lr}
    ldr     r4, =script
    ldr     r6, =results
next:
    ldr     r5, [r4]
    cmp     r5, #0
    beq     done
    cmp     r5, #1
    beq     spin
    ldr     r0, [r4, #4]
    ldr     r1, [r4, #8]
    ldr     r2, [r4, #12]
    ldr     r3, [r4, #16]
    blx     r5
    str     r0, [r6]
    adds    r6, #4
advance:
    adds    r4, #20
    b       next
spin:
    ldr     r0, [r4, #4]
spinloop:
    subs    r0, r0, #1
    bne     spinloop
    b       advance
done:
    b       done
    .ltorg

    .data
    .p2align 2
    .global script
script:                         @ $0020_0000: 64 entries of 20 bytes
    .space  1280
    .global results
results:                        @ $0020_0500: 64 words
    .space  256
