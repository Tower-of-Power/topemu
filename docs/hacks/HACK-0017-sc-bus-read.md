<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0017 — SC-3000 floating and overlapping I/O reads

- Status: active, default `true`.
- Owner: SG/SC board maintainers.
- Issue: [#254](https://github.com/Tower-of-Power/topemu/issues/254)
  (`tech-debt:hack`, legacy reference 547).
- Affects: SC-3000 reads with zero or two selected bus drivers, NTSC and PAL.
- Component: `top-core`, `HackId::ScBusRead`.
- Symptom without the hack: strict execution stops before the read effect.
- What the hack does: return $FF when neither VDP nor PPI drives the bus.
  When both drive it, sample their bitwise AND and apply both read effects.
- Hypothesis about the real hardware behaviour: the two cases have different
  standing.
  - Floating ($60–7F, $E0–FF): MAME returns $FF throughout and ares only at
    $60–7F, where its decode selects nothing. The one published measurement
    contradicts both. That machine returned cartridge
    ROM data at an offset given by the refresh register. $FF is kept because
    the report does not say which input instruction was used, what `I` held or
    how the cartridge gates its outputs.
  - Overlapping ($00–1F, $80–9F): the same report describes PPI data with a
    few bits corrupted. AND, as in MAME, is compatible with that but was not
    measured.
- Visibility: first use emits a hardware hypothesis event. Enabled policy
  enters machine identity and the fired bit is carried in state.
- Evidence that would settle it: the two software probes in
  [U-0521](../unknowns/U-0521-sc-bus-contention.md#how-to-settle-it), run on an
  identified board. They need no logic analyser.
- References: [U-0521](../unknowns/U-0521-sc-bus-contention.md) (sources and
  confidence), the SC strobe decode in `crates/top-core/src/sms/bus.rs`,
  [ADR-0015 Q-13](../adr/0015-sms-gg-family.md#resolutions-q-12-through-q-18).
