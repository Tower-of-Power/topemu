<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0017 — SC-3000 floating and overlapping I/O reads

- Status: active, default `true`.
- Owner: SG/SC board maintainers. Removal is tracked by reference 547.
- Affects: NTSC SC-3000 reads with zero or two selected bus drivers.
- Component: `top-core`, `HackId::ScBusRead`.
- Symptom without the hack: strict execution stops before the read effect.
- What the hack does: return $FF when neither VDP nor PPI drives the bus.
  When both drive it, sample their bitwise AND and apply both read effects.
- Hypothesis about the real hardware behaviour: a floating read may sample
  high and a low driver may dominate when both devices drive a line. The
  preceding bus value, electrical contention and sampling phase remain open.
- Visibility: first use emits a hardware hypothesis event. Enabled policy
  enters machine identity and the fired bit is carried in state.
- Evidence that would settle it: capture both cases on an identified board,
  including preceding bus drive, VDP read effects and Z80 sampling phase.
- References: [U-0521](../unknowns/U-0521-sc-bus-contention.md),
  the SC strobe decode and MAME-derived evidence cited in
  [the SG/SC system spec](../specs/sg1000/system.md#io-decode),
  [ADR-0015 Q-13](../adr/0015-sms-gg-family.md#resolutions-q-12-through-q-18).
- prior discussion (`tech-debt:hack`).
