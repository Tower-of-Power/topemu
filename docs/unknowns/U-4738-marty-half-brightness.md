---
system: marty
component: "Video"
question: "Does the console dim a layer when output control register 1 asks for half brightness, and by how much?"
impact: low
impact_note: "software that uses the setting would show one layer too bright"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4738 — Half brightness

**Question** — Does the console dim a layer when output control register 1 asks for half brightness, and by how much?

**Why it matters** — Software that uses the setting would show one layer too bright.

**What the references say** — the *FM TOWNS Technical Databook* (3rd ed.) describes a half brightness setting in output control register 1, for the computers. Neither Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) nor the FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_crtc.sv`) reads any bit of that register but the palette selection and the front layer. The public hardware tests do not check it.

**How it could be settled** — Photographs or a capture of a real console that shows a flat colour with the setting on and off.

**Current implementation choice** — The register keeps the bits and reads them back; they change no colour. See `crates/top-marty/src/video/output.rs`.
