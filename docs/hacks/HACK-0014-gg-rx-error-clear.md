<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0014 — Consuming GG RX data clears framing error

- Status: replaced-by-model. See System §5.3 rule 5 (`crates/top-sms/src/link.rs`).
- Component: linked Game Gear UART, `HackId::GgRxErrorClear`.
- Affects: any linked seat that consumes $04 with $05.D2 set after a bad stop bit, independent of title.
- Former symptom with the switch disabled: strict execution stopped before the affected read.
- Former interim model: the consuming read clears that seat's framing-error flag. The behaviour is unchanged. It is now the specified rule and no longer reported as a hypothesis.
- Evidence: MAME, MiSTer and Gearsystem, the implementations inspected that model GG reception, all clear the flag on this read (`consensus`, citations in §5.3). ares exposes the flag but has no receiver, and Cega does not model the link, so neither contradicts it. Sega documents only the interrupt-request release. No hardware measurement is known.
- Evidence still wanted: the framing-error sweep in the unknown below. A contrary measurement replaces the rule.
- Unknown: [U-0444](../unknowns/U-0444-gg-link-port-serial-timing-and-nmi.md).
