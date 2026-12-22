---
system: gba
component: "EEPROM bus framing and partial writes"
question: "Which WS aliases really select EEPROM, what drives the other lanes, and how does aborting a packet affect storage?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2658 — GBA EEPROM bus framing and partial writes

**Question.** Which WS aliases really select EEPROM, what drives the other lanes, and how does aborting a packet affect storage?

**Why it matters.** CPU polling and interrupted bursts can collide with ROM reads or save writes.

**Evidence.** GBATEK 4029–4104 describes WS2 and DMA3 framing. NanoBoyAdvance rom.hh 118–218 strips WS selection and supplies zero above D0. Mesen2 GbaCart.cpp 46–54,110–123 selects WS2 and preserves open bus in other bits. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/eeprom.rs).

**How to settle it.** Capture chip select and data lanes for each alias, then interrupt DMA after address/data/stop and read back.

**Current choice.** Use NanoBoyAdvance bit-level timing and aliases. Use WS2 for ordinary commands.
