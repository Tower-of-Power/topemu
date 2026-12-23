# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Write to VRAM word { $address }. The PC Engine has VRAM only up to word $7FFF, so the write was dropped. Occurrences { $count }.
# Context: PC Engine Guest faults panel, one finding: the game read or wrote a memory bank where no hardware answers. $address is a bank and offset such as FE:0010, $count how often it happened. Room: a paragraph.
debug-pce-fault-bank = Data access to { $address }. No PC Engine hardware uses that bank, so a read can return any value and a write is lost. Check the bank registers (MPR). Occurrences { $count }.
