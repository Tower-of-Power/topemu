---
system: jaguar
component: "Cartridge ROM1"
question: "Which addresses mirror fitted ROMs, and what drives the tail of trimmed images?"
impact: medium
impact_note: guest reads outside the image
---
# U-2808 — Jaguar cartridge ROM decode outside the image

- Status: open
- Component: Jaguar cartridge ROM1
- Source: `crates/top-cart/src/microwire.rs`, cartridge load note 9

Which exact ROM1 addresses alias fitted cartridge ROMs, particularly images
trimmed below the capacity of their original devices?

The provisional default repeats exact 1, 2 and 4 MiB images by size and
leaves the tail of other images undriven. Capture address and data strobes
on physical boards to distinguish capacity decode from an undriven tail.
