# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Escritura en la palabra { $address } de la VRAM. PC Engine solo tiene VRAM hasta la palabra $7FFF, así que la escritura se descartó. Casos { $count }.
