---
system: cd32
component: "Alice disk DMA pointer"
question: "Does Alice accept a DSKPTH or DSKPTL write one slot before disk DMA uses the pointer on CD32?"
impact: low
impact_note: "A disk DMA diagnostic that updates the pointer while a word transfer is pending"
filed_from: "[Alice audio and disk DMA](../../crates/top-aga/src/dma.rs) (issue #3563)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4980 — CD32 disk pointer write before a DMA slot

- **Question** — For a write to either half of `DSKPT` in the bus slot immediately before a granted disk word, does CD32 Alice use the new pointer or discard the write and increment the old pointer?
- **Why it matters** — The two results put the word and the next DMA address in different places. The CD32 has no floppy drive, but diagnostic software can arm the onboard disk controller.
- **What the references say** — Neither the Amiga Hardware Reference Manual nor the published Paula disk-read capture tests this register write. [WinUAE at `07491870b61a20a4b6febf977dacbc2bec25437e`](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/disk.cpp#L5237-L5261) restricts the previous-clock write drop to compatible pre-68020 processors. [vAmiga at `6691bdd8687f3762bad7cab25feca662964dfb01`](https://github.com/dirkwhoffmann/vAmiga/blob/6691bdd8687f3762bad7cab25feca662964dfb01/Core/Components/Agnus/AgnusRegs.cpp#L668-L710) delays both half writes and applies its [pointer-drop rule](https://github.com/dirkwhoffmann/vAmiga/blob/6691bdd8687f3762bad7cab25feca662964dfb01/Core/Components/Agnus/AgnusRegs.cpp#L826-L838) across revisions when the [normally enabled option](https://github.com/dirkwhoffmann/vAmiga/blob/6691bdd8687f3762bad7cab25feca662964dfb01/Core/Infrastructure/Defaults.cpp#L55) is on. The CD32 behavior is single-source for either choice.
- **How it could be settled** — On a CD32, arm a one-word DMA request so it reaches slot `$0B`, write `DSKPTL` in slot `$0A`, and compare which of two sentinel addresses is written. Repeat for `DSKPTH` and with the write two slots ahead as a control.
- **Current implementation choice** — Follow the WinUAE CD32 profile. The test `disk_address_changes_on_a_pointer_write_or_a_transferred_word` expects the write in `$0A` to take effect for the request in `$0B`. If vAmiga’s behavior is confirmed, that test should expect the old address, followed by its increment.
