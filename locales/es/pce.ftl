# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Escritura en la palabra { $address } de la VRAM. PC Engine solo tiene VRAM hasta la palabra $7FFF, así que la escritura se descartó. Casos { $count }.
# Context: PC Engine Guest faults panel, one finding: the game read or wrote a memory bank where no hardware answers. $address is a bank and offset such as FE:0010, $count how often it happened. Room: a paragraph.
debug-pce-fault-bank = Acceso a datos en { $address }. Ningún hardware de PC Engine usa ese banco, así que una lectura puede devolver cualquier valor y una escritura se pierde. Revisa los registros de banco (MPR). Casos { $count }.
