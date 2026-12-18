# Cortex-M core test programs

Own-source Thumb programs for the `top-cortexm` crate (issue #1147). They are assembled with
`llvm-mc` (LLVM 23.1.5) into raw Thumb instruction bytes (`*.thumb`; `*.bin` and `*.img` are ignored by the repository); the images are committed with
`SHA256SUMS` so the tests need no toolchain.

```sh
testroms/a2600/elf/core/build.sh            # assemble here and rewrite SHA256SUMS
testroms/a2600/elf/core/build.sh --check    # assemble into scratch and compare
top-cargo test -p top-cortexm
```

Each `t0_*` program is assembled for Armv6-M (`-triple=thumbv6m-none-eabi`) and each `t1_*`
and `x_*` program for Armv7-M (`thumbv7m-none-eabi`; `t1_dp` adds `-mattr=+dsp` for
`SXTAB`, `SXTAH`, `UXTAB` and `UXTAH`). The test bus loads an image at `0x1000`, sets
SP to `0x2000F000` and R7 to the result window at `0x20000100`, and runs to `BKPT #0`.

Every line that writes a result (`out`, `flags`, `chk`, `ichk`, see `macros.inc`) ends in
`@ =<hex>`: the value derived by hand from the Armv6-M and Armv7-M manuals. The tests read
those expectations from the source, so the instruction and its expected value sit side by
side; nothing was copied from the core's output.

| Program | Covers |
| --- | --- |
| `t0_alu.s` | shifts (immediate, by register, amounts 0, 32, 33, 256), add and subtract flags, ADC, SBC, RSB, compares, logic, MUL, extends, REV*, high registers, SP arithmetic |
| `t0_mem.s` | loads and stores in every 16-bit form, literal loads, PUSH, POP (with PC), LDM, STM with the base in the list, PC reads |
| `t0_branch.s` | all 14 conditions against five flag states, loops, BL, BLX, BX, MOV PC |
| `t0_sys.s` | hints, barriers, CPS, MRS and MSR of the stored special registers and the flags |
| `t1_dp.s` | modified immediates and their carry, shifted registers, wide shifts, MOVW, MOVT, ADDW, SUBW, extends with rotation, bit fields, SSAT, USAT, CLZ, RBIT, REV*, multiplies, SDIV, UDIV |
| `t1_mem.s` | wide immediate, negative, pre- and post-indexed, register and literal forms, LDRD, STRD, wide LDM, STM, PUSH, POP, unaligned single accesses, exclusives, TBB, TBH, LDR into PC |
| `t1_it.s` | the 14 conditions through IT, then and else slots, flag rules inside IT, skipped wide instructions, branches in IT, CBZ, CBNZ, wide branches, backward BL |
| `t1_timing.s` | the cycle table of the `M4` profile (the test lists address and cycles per instruction) |
| `x_cross.s` | self-checking cross tests: MUL against shift-and-add, UDIV and SDIV against a restoring loop, 16-bit against 32-bit forms with identical flags, shift carries against a bit-by-bit model, REV, SXT, UXT, UBFX, SBFX, RBIT and CLZ against shifts and loops |

The other tests of the crate (`crates/top-cortexm/tests`) check the pure helpers, stop and
fault behaviour, branch offsets, the host-call hook, restartable `Blocked` at every access,
savestate splits at every instruction boundary and a differential run against the `ARMv4T`
Thumb of `top-arm` (in `crates/top-vectors/tests/cortexm_vs_arm_thumb.rs`).
