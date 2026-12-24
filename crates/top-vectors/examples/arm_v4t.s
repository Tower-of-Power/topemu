@ SPDX-License-Identifier: MPL-2.0
@ The program of `arm_v4t.rs`, own work. Each round runs 30 ARM instructions or more and six
@ turns of a Thumb loop. Assembled with LLVM: `llvm-mc -triple=armv4t-none-eabi -filetype=obj`,
@ with the one relocation (`bl leaf`) resolved by hand.
.syntax unified
.arch armv4t
.text
.arm
@ r0 rounds, r1 accumulator, r2 buffer, r3 second accumulator, sp stack
start:
  add r1, r1, r0
  eor r3, r3, r1, lsl #3
  adds r4, r1, r3
  adcs r5, r3, r4, ror #7
  and r6, r0, #15
  mov r7, r5, lsr r6
  cmp r7, r1
  addhi r1, r1, #1
  bicls r3, r3, #0xff0
  str r7, [r2, #4]
  ldr r4, [r2, #4]
  strb r4, [r2, r6]
  ldrb r5, [r2, r6]
  strh r1, [r2, #16]
  ldrsh r6, [r2, #16]
  add r3, r3, r6
  mla r1, r4, r5, r1
  umull r4, r5, r1, r3
  eor r1, r1, r5
  stmdb sp!, {r1, r3-r7}
  ldmia sp!, {r1, r3-r7}
  mrs r4, cpsr
  tst r4, #0x40000000
  bl leaf
  ldr r4, =half+1
  mov lr, pc
  bx r4
  subs r0, r0, #1
  bne start
end:
  b end
leaf:
  add r3, r3, r1, asr #5
  swp r4, r3, [r2]
  mov pc, lr
.ltorg
.thumb
.balign 4
half:
  push {r0-r3, lr}
  movs r4, #6
inner:
  lsls r5, r1, #3
  adds r1, r1, r5
  subs r3, #7
  eors r3, r1
  lsrs r5, r4
  str r5, [r2, #8]
  ldr r6, [r2, #8]
  strb r6, [r2, #3]
  ldrh r7, [r2, #2]
  muls r7, r1
  cmp r7, r3
  bhi 1f
  adds r1, r1, #5
1:
  mov r12, r1
  add r1, r12
  bl tleaf
  subs r4, #1
  bne inner
  str r1, [sp, #4]
  str r3, [sp, #12]
  pop {r0-r3}
  pop {r4}
  bx r4
tleaf:
  negs r5, r5
  adcs r3, r5
  mov pc, lr
.balign 4
