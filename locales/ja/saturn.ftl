# SPDX-License-Identifier: MPL-2.0
### Sega Saturn

# Context: Start console menu. Empty disc drive. Room: ~30 characters.
saturn-start-console = セガサターン（ディスクなし）
# Context: BIOS slot for the Japanese Sega console. Room: ~40 characters.
settings-bios-slot-saturn-japan = サターン起動 ROM・日本
# Context: BIOS slot shared by the North American and European Sega consoles. Room: ~48 characters.
settings-bios-slot-saturn-overseas = サターン起動 ROM・北米と欧州
# Context: BIOS page. Required image for the Japanese console. Room: one line.
settings-bios-detail-saturn-japan = 日本版セガサターンの起動 ROM（512 KiB）。
# Context: BIOS page. One boot ROM works in two regions. Room: one line.
settings-bios-detail-saturn-overseas = 北米版と欧州版に共通の起動 ROM（512 KiB）。
# Context: Missing firmware. $slot names the BIOS slot and $sha1 lists alternative hashes. Room: a paragraph.
error-saturn-missing = 「{ $slot }」が見つかりません。設定 → BIOS で、SHA-1 が次のいずれかに一致する 512 KiB のファイルを選択してください。{ $sha1 }
# Context: Rejected firmware. $slot names the BIOS slot and $sha1 lists alternative hashes. Room: a paragraph.
error-saturn-unusable = 「{ $slot }」に指定したファイルは使用できません。設定 → BIOS で、SHA-1 が次のいずれかに一致する 512 KiB のファイルを選択してください。{ $sha1 }
# Context: Console settings. The region also selects a pair of save files. Room: ~28 characters.
option-saturn-region = 本体の地域
    .help = 起動 ROM、映像方式、本体メモリーを切り替えます。
# Context: Console region choice. Room: ~25 characters.
option-saturn-region-usa = 北米
# Context: Console region choice. Room: ~25 characters.
option-saturn-region-japan = 日本
# Context: Console region choice. Room: ~25 characters.
option-saturn-region-europe = 欧州
# Context: Saves page. Battery-backed internal memory. Room: ~28 characters.
console-memory-saturn-backup = 内蔵バックアップ RAM
# Context: Digital pad direction. Room: ~16 characters.
control-saturn-pad-up = 上
# Context: Digital pad direction. Room: ~16 characters.
control-saturn-pad-down = 下
# Context: Digital pad direction. Room: ~16 characters.
control-saturn-pad-left = 左
# Context: Digital pad direction. Room: ~16 characters.
control-saturn-pad-right = 右
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-a = A
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-b = B
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-c = C
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-x = X
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-y = Y
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-z = Z
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-l = L
# Context: Printed button label on the digital pad. Keep the letter.
control-saturn-pad-r = R
# Context: Start button on the digital pad. Room: ~16 characters.
control-saturn-pad-start = スタート
# Context: Physical reset button on the console. Room: ~16 characters.
control-saturn-console-reset = リセット
