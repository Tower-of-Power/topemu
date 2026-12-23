<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0027 — 32X fast cartridge ROM access

- Status: enhancement (intentional user option, not debt), default off
- Owner: project owner
- Affects: emulator-tuned 32X homebrew, including the Road Rash port when explicitly enabled for that game
- Component: cartridge 32X cooperative Play, SH-2 CPU instruction and data reads
- Symptom without the hack: Road Rash presented 8.4 new 32X pages per 60 fields in the race replay.
- Behavior: admitted CPU cartridge reads waive the +6 clocks per word and the +12 cartridge cache-fill tail. The read, cache allocation and replacement rules still apply. The model retains the RV retry, DMA charges, MD timing, SDRAM and framebuffer charges.
- Evidence: the charge-waiver experiment reached 28.4 pages per 60 fields. This is an emulator measurement. The enhancement makes no hardware timing claim.
- Hypothesis about the real hardware behaviour: none. This is an intentional enhancement. The standard +6 and +12 charges remain the default.
- Evidence that would settle it: none is needed for the enhancement. Hardware timing of through reads and cold cache fills can refine the standard charges separately, under [U-0049](../unknowns/U-0049-x32-bus-contention-exact-cycles.md).
- Host cost: the option makes the emulated cartridge faster, not the emulator. A waived wait costs the host nothing; the instruction that runs in its place does. With the option on, both SH-2s execute on nearly every clock. On the homebrew cartridge with SHA-1 `b4dc2d3673713529fd10ab075699db0d5b75efd7`, shipping profile, the median host cost per field rose from 237 M to 407 M instructions, and one desktop host fell from 100% to 80-88% speed while the game went from 8.6 to about 27 pages per second. The single-step ROM read and the one-copy line fill (#2157) cut the cost with the option on by 27.8% on an iterating build; the remaining cost is SH-2 interpretation, tracked with the rest of 32X speed work.
- Issue: #2261 (closed: the option stays, reclassified as an enhancement)

Enable the checkbox under **Game Settings → Machine** for the selected 32X
cartridge. The change applies at the next start. The Play engine can carry
a partly charged access across a field boundary, and the timing policy is
part of the power-on machine identity. The active option appears in the
status bar's hacks indicator and the session's integrity report.

Global Exact and integrity-mode entry refuse the enhanced machine. Strict
hardware mode ignores the option and retains its detailed timing. 32X CD,
including Mode 1, refuses a machine that requests it. The enabled option extends the `32X
Play timing` identity used by machine snapshots, savestates and movie
checkpoints. A load across the toggle is refused. The standard configuration
retains its existing identity and state layout.
