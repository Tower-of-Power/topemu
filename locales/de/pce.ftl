# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Schreibzugriff auf VRAM-Wort { $address }. Die PC Engine hat VRAM nur bis Wort $7FFF, daher wurde der Zugriff verworfen. Vorkommen { $count }.
# Context: PC Engine Guest faults panel, one finding: the game read or wrote a memory bank where no hardware answers. $address is a bank and offset such as FE:0010, $count how often it happened. Room: a paragraph.
debug-pce-fault-bank = Datenzugriff auf { $address }. Keine Hardware der PC Engine nutzt diese Bank, daher kann beim Lesen ein beliebiger Wert ankommen und ein Schreibzugriff geht verloren. Prüfe die Bankregister (MPR). Vorkommen { $count }.
