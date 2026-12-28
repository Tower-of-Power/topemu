# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = Dreamcast ブート ROM
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = このディスクには本体のブート ROM が必要ですが見つかりませんでした: { $slot }、{ $size } バイト、SHA-1 は次のいずれか: { $sha1 }。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = { $slot } に選ばれたファイルは使用できません。{ $size } バイトで、SHA-1 が次のいずれかである必要があります: { $sha1 }。設定 → BIOS で正しいファイルを選んでください。{ $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = Dreamcast はディスクで起動します。ディスクイメージを開いてください。
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = このセットに別システムのディスクが含まれています。
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = 本体リージョン
    .help = 自動ではディスクのリージョンを使用します。判別できない場合は北米になります。変更は次回のゲーム起動時に反映されます。
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = 自動
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = 日本
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = 北米
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = 欧州
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = ビデオケーブル
    .help = 本体に接続するビデオケーブルです。VGA は 480p プログレッシブ出力を選びますが、一部タイトルはコンポジットまたは RGB が必要です。次回のゲーム起動時から反映されます。
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = コンポジット
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = 本体フラッシュメモリ
# Context: Dreamcast switch for the default VMU in the first socket of controller A. Room: ~30 characters.
option-dc-vmu-a1 = A1 のメモリユニット
    .help = コントローラ A の最初のスロットにあるメモリユニットをゲーム間で共有します。スロットが空のときに保存したステートを読み込むには、オフにしてください。ゲームを再起動すると変更が反映されます。
