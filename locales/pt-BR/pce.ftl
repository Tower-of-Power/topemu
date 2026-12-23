# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Gravação na palavra { $address } da VRAM. O PC Engine só tem VRAM até a palavra $7FFF, então a gravação foi descartada. Ocorrências { $count }.
