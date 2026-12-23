<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0015 — Game Gear link model revision 1

- Status: active, default on for both seats of a linked pair.
- Affects: connected Game Gear EXT accesses for both seats, independent of title.
- Component: Gear-to-Gear cable, EXT registers, UART and /NMI.
- Symptom without the hack: strict execution stops before the first connected access whose result depends on the unresolved model. Software waiting on a wire transition, RX ready or /NMI cannot proceed past that strobe.
- What the hack does: applies the connected EXT rules in ADR-0015. Strict execution reports the seat and hypothesis at the exclusive cut before the affected strobe. Each seat reports first use since reset through the core observer and retains it in pair state. The framing-error clear on a consuming read is a `consensus` rule outside this hypothesis ([HACK-0014](HACK-0014-gg-rx-error-clear.md), replaced by the model).
- Hypothesis about the real hardware behaviour: nominal baud timing, cable levels and propagation, and the ordering of register strobes, flags and interrupt requests are provisionally modelled by the rules in system §5.3. The exact timing and coincident effects remain unknown.
- Evidence that would settle it: run paired test programs at all four baud settings. Capture TX, RX, PC6 and /NMI on two hardware units, sweep reads and re-arming around receive completion and PC6 falls, and measure pin levels under contention and propagation through the cable.
- References: `System §5.3` (`crates/top-sms/src/link.rs`), [ADR-0015 Q-8 to Q-11](../adr/0015-sms-gg-family.md#hardware-question-resolutions), [U-0444](../unknowns/U-0444-gg-link-port-serial-timing-and-nmi.md).
- prior discussion.
