# SPDX-License-Identifier: MPL-2.0
### PC Engine family.

# Context: PC Engine Guest faults panel, one finding: the game wrote to video memory that the console does not have. $address is a hex word address, $count how often it happened. Room: a paragraph.
debug-pce-fault-vram = VRAM のワード { $address } への書き込みです。PC Engine の VRAM はワード $7FFF までなので、書き込みは破棄されました。発生回数 { $count }。
