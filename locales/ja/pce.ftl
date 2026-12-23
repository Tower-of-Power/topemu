# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = VRAM のワード { $address } への書き込みです。PC Engine の VRAM はワード $7FFF までなので、書き込みは破棄されました。発生回数 { $count }。
# Context: PC Engine Guest faults panel, one finding: the game read or wrote a memory bank where no hardware answers. $address is a bank and offset such as FE:0010, $count how often it happened. Room: a paragraph.
debug-pce-fault-bank = { $address } へのデータアクセスです。このバンクを使う PC Engine のハードウェアはないため、読み出しでは不定の値が返る可能性があり、書き込みは失われます。バンクレジスター（MPR）を確認してください。発生回数 { $count }。
