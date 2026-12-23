<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0021 — SVP clock multiplier

- Status: enhancement (intentional user option, not debt), default 1× (off)
- Owner: project owner (requested enhancement; 2026-12-10)
- Affects: SVP cartridges, including Virtua Racing; selected by cartridge board,
  never filename. No content bytes or hashes are needed for this general option.
- Component: `top-svp` clock against the MD master clock
- Symptom without the hack: software has only the baseline SVP execution budget
  per video field.
- What the hack does: selects 1× (hardware, default/off), 1.5×, 2×, 3× or 4×.
  Only SSP1601 clocks accelerate. ROM/DRAM wait states are counted in SSP
  clocks and therefore scale with the multiplier: a 5-clock ROM fetch takes
  approximately 9 MD master ticks at 4× instead of 35. The MD CPUs, VDP and
  master timeline retain their timing. Arbitration against MD ROM/DRAM
  reservations is unchanged; every DSP request still passes through the
  cartridge arbiter. The enhancement does not guarantee a particular game
  frame rate and may break timing-sensitive code.
- Hypothesis about the real hardware behaviour: none. This is intentionally
  inaccurate and does not exist on real consoles. Baseline timing and its
  confidence/citations remain in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs).
- Evidence that would settle it: this enhancement has no accuracy claim to
  settle. Synthetic programs verify clock scaling, split/save determinism and
  the unchanged 1× hashes. Hardware measurements improve the baseline separately.
- References: owner request; frontend enhancement policy.
- Issue: #2260 (closed: the option stays, reclassified as an enhancement)

The integer edge sequence for accelerated clocks is `ceil(k × 14 / h)` MD
master ticks, where `h` is twice the selected multiplier. The saved next edge
encodes the fractional phase; no host clock, floating point or extra scalar is
needed. At 1× the original origin-relative seven-tick path is retained exactly.

The core gates the option through `HackId::SvpClockMultiplier`. Strict hardware
mode forces 1× at construction. Global Exact refuses an accelerated machine
before advancing; integrity-mode entry likewise refuses it and asks for a new
load at 1×. The exact speed is part of both in-process machine identity and the
optional File identity field `SVP clock multiplier (HACK-0021)`. It therefore
travels with states, replay initial states and rewind/run-ahead snapshots;
a different speed is incompatible. The default adds no identity field and
changes no File layout or behavior epoch.

Desktop: this game's **Settings → Hacks → SVP clock multiplier**, shown only
when the selected cartridge board is SVP. Changes apply at the next start.
The shared pre-load catalog supplies the same five values to libretro as
`HACK-0021`. Once content is loaded, the session's option schema and integrity
report include this key only for SVP cartridges. The active hack is included in
integrity reports, status/MCP hack bits and libretro load diagnostics.

Tests that define the enhancement:

- `crates/top-svp/src/tests.rs`: `clock_multiplier_scales_instructions_per_field`
  and `accelerated_clock_phase_survives_split_restore_reset_and_denial`.
- `crates/top-core/tests/cartridge_machine.rs`:
  `svp_clock_identity_restore_exact_and_strict`.
- `crates/top-session/tests/support/md.rs`, module `svp_clock_tests`: schema
  scope, integrity refusal, strict mode, rewind, replay and run-ahead.
- `crates/top-libretro/src/ffi/options.rs`:
  `svp_clock_registers_and_reads_all_values_in_legacy_and_v2`.
- `apps/top-app/src/desktop/config_edits.rs`:
  `svp_clock_roundtrips_all_values_as_one_game_option`.

They use synthetic programs. No SVP program in them loops in cartridge ROM at
an accelerated clock, so the ROM wait-state scaling above follows from the clock model rather
than from a dedicated test.
