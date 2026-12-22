---
system: pcfx
component: "KING register readback"
question: "Which unassigned indices and byte or upper-halfword accesses drive data, and what survives a hardware reset?"
impact: medium
impact_note: "Firmware and probes can branch on readback before setting every control."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1724 — KING register readback

**Question**

Which unassigned indices and byte or upper-halfword accesses drive data, and what survives a hardware reset?

**Why it matters**

Firmware and probes can branch on readback before setting every control.

**What the references say**

The Hudson register map treats BG controls as write-only and lists reset values. The FE_game console photos establish R10–R15 aliases of BG mode in both halves and zero for R0F high. Mednafen exposes R10/R15 independently, omits R61 readback and fills KRAM with FFFF. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Capture both data halves and each byte lane with different prior bus values, then compare cold power-on with console reset before any KRAM initialization code.

**Current implementation choice**

Use the documented register fields, the measured BG readbacks and the documented reset values for defined registers. Use the reference for unmeasured unsupported reads and deterministic KRAM initialization.

Part A applies reset as an instantaneous operation and mirrors the
backed low 64K words of each bank in 1M mode. Reset pin hold time and
the upper address line behavior in 1M mode remain unmeasured.
