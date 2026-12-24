<!-- SPDX-License-Identifier: MPL-2.0 -->
# Fairchild Channel F: differential run against the reference

How to compare this project's console with MAME on a program of our own, and the result of the first run. This is research evidence, not a test: nothing the reference prints is committed. The tests of `top-machine-channelf` run the same program and check the hashes below.

## The program

`testroms/channelf/oracle.rs` builds a 2 KiB firmware image, which `crates/top-channelf/examples/oracle.rs` writes and runs. No released firmware or cartridge is involved. It contains:

- a loop that clears the scratchpad;
- about 1.7 KiB of pseudo-random instructions from a fixed seed: every row of the opcode map except the ports, `XDC` and the opcodes no manual defines;
- a nested call that returns through `POP` and `PK`;
- a loop that draws 64 cells at pseudo-random places and waits more than one scanline after each;
- a branch to itself.

DC0 and PC1 stay inside the firmware pages while their value is read back. Outside them no chip on the console answers `LR H,DC`, `LR Q,DC` or `LR K,P`, so our bus reads `FF`, while the reference keeps one copy of each register and returns it (U-4063, U-4084). The first version of the program found this difference; it follows from the manuals and is not an error on our side.

## Our side

Build the example, then run it three times with a scratch directory outside the repository:

```text
oracle firmware ROMS/channelf     two 1 KiB chips
oracle trace OURS/trace.txt       one line per instruction
oracle cells OURS/cells.bin       the frame buffer, 128 cells by 64 rows
```

A trace line holds PC0 of the instruction, A, W, ISAR, PC1, DC0, the CPU clock count, and scratchpad bytes 0 to 15.

## The reference's side

MAME runs without a window and accepts the image with a checksum warning. Its debugger script option does nothing without a debugger window, so a Lua script starts the trace:

```text
mame channelf -bios sl31253 -rompath ROMS -video none -sound none
     -nothrottle -seconds_to_run 1 -debug -debugger none
     -autoboot_delay 0 -autoboot_script trace.lua
```

The script does two things:

1. It sends the debugger command `trace FILE,maincpu,noloop,{tracelog "FORMAT",...}` with the expressions `curpc`, `a`, `w`, `is`, `pc1`, `dc0`, `totalcycles`, `r0` to `r8`, `j`, `hu`, `hl`, `ku`, `kl`, `qu`, `ql`. A name the debugger does not know silently drops the whole prefix from the trace, so check the first line.
2. When the machine stops (`emu.add_machine_stop_notifier`) it writes the 8 KiB of the memory region `:vram` to a file.

## Comparison

Compare line by line and field by field up to the shorter trace. Our clock count includes the reset sequence, 14 clocks more than the reference's, so take each count relative to its first line. The two frame-buffer files must be identical: the example writes the complement of our cells because the reference stores pin levels.

## Result of 2026-12-24

MAME 0.289 against `top-f8` and `top-channelf`, firmware SHA-1 `840f9f9906015373f4f7a18f4f8464b6bb2c46f8` and `5f5a945507452ec3d1f0ada3585c38588f3ed085`:

- 3,723 instructions up to the final loop and 5,840 in all, 214 different opcodes: **no difference** in any field, clocks included.
- The frame buffers are identical, SHA-1 `f0c0f2c578320b86e79403dab6b9dc7315cfce96`.

What the run cannot show: the 3851 timer and interrupts and the 3853, which this machine of the reference does not use here; the scanline on which a cell lands (U-4082), because the reference stores cells at once; the sound; and anything both sides take from the same source, such as the status after decimal add (U-4061).
