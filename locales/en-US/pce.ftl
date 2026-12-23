# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Write to VRAM word { $address }. The PC Engine has VRAM only up to word $7FFF, so the write was dropped. Occurrences { $count }.
