---
system: jaguar
component: "Cartridge boot"
question: "Which observable events identify a retail rejection across Series K and Model M?"
impact: low
impact_note: automatic diagnosis only
---
# U-2807 — Retail cartridge rejection observation

- Status: open
- Component: Jaguar retail cartridge boot
- Source: `crates/top-core/src/jag/mod.rs`, quirk 6

The documented red screen after the logo is a user-visible symptom. Which
observable firmware events reliably distinguish cartridge rejection from an
earlier stall across Series K and Model M?

The diagnostic explains the reported symptom. Reproducing the console's
decision relies on normal guest execution. Qualify an automatic observer with
retained traces of the retail startup and documented screen transition.
