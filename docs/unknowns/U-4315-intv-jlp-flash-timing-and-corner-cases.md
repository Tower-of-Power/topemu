---
system: intv
component: "JLP cartridge board"
question: "What are the exact flash busy-window cycle counts, bus reads during flash stall, division-by-zero outputs, reserved accelerator register reads, soft-reset RAM state and raw RNG seeding on real JLP hardware?"
impact: medium
impact_note: "affects homebrew relying on exact flash busy duration, undefined math edge cases or hardware RNG entropy"
filed_from: "[JLP specification](../../crates/top-intv/src/jlp.rs) (issue #2861)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4315 — JLP board: flash timing, bus blackout and undocumented register edge cases

- **Question** — On a physical JLP (Jean-Luc Picard) PIC24H cartridge board:
  1. How many CP1610 machine cycles does each flash command (`$802D` row write, `$802E` row read, `$802F` sector erase) stall the MCU, and does every JLP address return the floating bus (`$FFFF`) during that window?
  2. Does writing a non-erased flash row via `$802D` bitwise-AND the stored flash bits, corrupt the row, or refuse the write?
  3. What do `$9F8E` and `$9F8F` hold after a divide-by-zero (`$9F89 = 0` or `$9F8B = 0`) or signed overflow (`-32768 / -1`), and what do reads of write-only or reserved JLP addresses (`$8025`–`$802F`, `$9F8C`–`$9F8D`, `$9F90`–`$9FFB`, `$9FFC`, `$9FFF`) return?
  4. Does a console soft reset (`/MSYNC`) clear JLP RAM (`$8040`–`$9F7F`) or only reset MCU registers?
  5. What exact PIC24H timer/bus-entropy mixing drives the `$9FFE` RNG register?
- **Why it matters** — Standard JLP homebrew (SDK-1600 and IntyBASIC) executes flash commands from System RAM and polls for completion, erases sectors before writing, avoids dividing by zero, and uses `$9FFE` only for randomness. Edge-case behaviour matters if a program probes undocumented JLP addresses or depends on flash write latency.
- **What the references say** — The *JLP Board Design Developer Guide* (Left Turn Only, LLC) states that sector erase clears 8 rows (768 words) and takes up to 28 ms while the MCU is unreachable on the bus, that `$8023`/`$8024` report the first and last valid flash rows, that `$9FFC`/`$9FFD` compute a right-shifting CRC-16 with polynomial `$AD52`, and that `$9FFE` scrambles bus-timing entropy with CRC on each read (single documented source). jzIntv documents `jlp`/`jlp_accel` modes `0..=3` and `jlp_flash` sector allocation, executing flash commands deterministically and leaving `$9F8E`/`$9F8F` unchanged on divide-by-zero. Neither source fixes exact cycle-by-cycle stall counts or reserved register readback.
- **How it could be settled** — Run a CP1610 probe program from System RAM on a physical JLP cartridge board to time flash read/write/erase loops in cycles, read reserved addresses, test divide-by-zero and `-32768 / -1`, and inspect JLP RAM after asserting reset.
- **Current implementation choice** — Flash commands execute synchronously so polling `$802D`–`$802F` (as in IntyBASIC's `ADD@ R1, PC` wait loop) or `$8000` immediately reads `$0000` (ready), while `$8023` reports `0` and `$8024` reports `sectors * 8 - 1` for the dedicated save area; `$802D` programs flash words via bitwise AND (`flash &= ram`); divide-by-zero leaves `$9F8E`/`$9F8F` unchanged and `-32768 / -1` produces quotient `$8000`, remainder `0`; reserved accelerator addresses read `0`; soft reset resets JLP registers and `ram_enabled` to power-on state while preserving JLP RAM and non-volatile flash (power-cycle zeroes JLP RAM and preserves flash); `$9FFE` uses a deterministic saved 32-bit xorshift/CRC PRNG per TopEmu's determinism rule.
