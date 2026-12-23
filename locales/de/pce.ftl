# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Schreibzugriff auf VRAM-Wort { $address }. Die PC Engine hat VRAM nur bis Wort $7FFF, daher wurde der Zugriff verworfen. Vorkommen { $count }.
