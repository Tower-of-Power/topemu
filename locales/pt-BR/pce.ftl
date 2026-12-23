# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = Gravação na palavra { $address } da VRAM. O PC Engine só tem VRAM até a palavra $7FFF, então a gravação foi descartada. Ocorrências { $count }.
# Context: PC Engine Guest faults panel, one finding: the game read or wrote a memory bank where no hardware answers. $address is a bank and offset such as FE:0010, $count how often it happened. Room: a paragraph.
debug-pce-fault-bank = Acesso a dados em { $address }. Nenhum hardware do PC Engine usa esse banco, então uma leitura pode retornar qualquer valor e uma gravação se perde. Verifique os registradores de banco (MPR). Ocorrências { $count }.
