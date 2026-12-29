# SPDX-License-Identifier: MPL-2.0
### Magnavox Odyssey² / Philips Videopac family.

## The family's settings.

# Context: Odyssey² General tab, which console to emulate. Room: ~24 characters.
option-odyssey2-model = 本体
    .help = ライブラリでは本体の地域に合わせてタイトルを表示します。ブラジル版 Odyssey は Odyssey² と同じクロックとファームウェアを使います。C52 は専用のファームウェアを使います。
# Context: Odyssey² console choice: the North American console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-odyssey2 = Magnavox Odyssey² (NTSC)
# Context: Odyssey² console choice: the European console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-g7000 = Philips Videopac G7000 (PAL)
# Context: Odyssey² console choice: the French console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-c52 = Philips C52 (PAL)
# Context: Odyssey² console choice: the Brazilian console, sold as Philips Odyssey. Only the country is translated. Room: ~32 characters.
option-odyssey2-model-brazil = Philips Odyssey (PAL-M、ブラジル)
# Context: Odyssey² General tab, switch: whether the speech module is plugged in. "The Voice" is a product name, never translated. Room: ~24 characters.
option-odyssey2-voice = The Voice
    .help = The Voice は本体とカートリッジの間に接続します。BIOS ページでモジュールの ROM を 2 つ選択してください。カートリッジに専用の音声 ROM がある場合は、ゲームに追加してください。
# Context: Odyssey² Joystick group, switch. Room: ~24 characters.
option-odyssey2-swap-joysticks = ジョイスティックを入れ替え
    .help = 左右のジョイスティックを入れ替えます。

## Cartridge boards in the library and game settings.

# Context: Odyssey² cartridge board, followed by the dump size. Room: one line.
odyssey2-board-standard = 標準カートリッジ
# Context: Odyssey² cartridge with 3 KiB program banks. Room: one line.
odyssey2-board-a10 = 3 KiB バンク式カートリッジ
# Context: Odyssey² cartridge also readable over the external data bus. Room: one line.
odyssey2-board-data = データ読み出し対応カートリッジ
# Context: Odyssey² cartridge with a bank select latch. Room: one line.
odyssey2-board-latched = バンクラッチ式カートリッジ

## The family's console ROMs on the BIOS page.

# Context: BIOS page: name of the Odyssey² and Videopac G7000 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-firmware = Odyssey² / Videopac G7000 ファームウェア
# Context: BIOS page: name of the Philips C52 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-c52-firmware = Videopac C52 ファームウェア
# Context: BIOS page: name of the Philips Videopac+ G7400 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-g7400-firmware = Videopac+ G7400 ファームウェア
# Context: BIOS page: name of the Brandt Jopac JO7400 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-jopac-firmware = Jopac JO7400 ファームウェア
# Context: BIOS page: name of the slot for the character shapes inside the Odyssey² video chip. Room: ~40 characters.
settings-bios-slot-odyssey2-characters = Odyssey² / Videopac キャラクター ROM
# Context: BIOS page: name of the extra character ROM slot on Videopac+ and Jopac boards. Room: ~40 characters.
settings-bios-slot-odyssey2-ef9341-characters = Videopac+ EF9341 キャラクター ROM
# Context: BIOS page: name of the slot for the ROM inside the speech processor of the Odyssey² module "The Voice", a product name. Room: ~40 characters.
settings-bios-slot-odyssey2-voice-processor = The Voice 音声プロセッサー ROM
# Context: BIOS page: name of the slot for the speech data of the Odyssey² module "The Voice", a product name. Room: ~40 characters.
settings-bios-slot-odyssey2-voice-speech = The Voice 音声 ROM

## Launch failures.

# Context: Launch-failure reason: a console ROM of the Odyssey² was not found. $slot names it, $bytes is its length, $sha1 its digest. Room: a paragraph.
error-odyssey2-firmware-missing = { $slot } が見つかりませんでした。サイズは { $bytes } バイト、SHA-1 は { $sha1 } です。設定 → BIOS で選択してください。
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² is another file. $slot names the ROM, $bytes and $sha1 are the length and digest it needs, $found and $found_sha1 those of the chosen file. Room: a paragraph.
error-odyssey2-firmware-wrong = { $slot } に選択されたファイルは { $found } バイト、SHA-1 は { $found_sha1 } です。必要なのは { $bytes } バイト、SHA-1 { $sha1 } のイメージです。設定 → BIOS で正しいイメージを選択してください。
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² could not be read. $slot names the ROM, $detail is the OS error. Room: a paragraph.
error-odyssey2-firmware-unreadable = { -product-name } は { $slot } を読み込めませんでした。設定 → BIOS でファイルを確認してください。{ $detail }

## The on-screen keyboard.

# Context: Title of the window with the keys of the Odyssey² keyboard. Room: ~20 characters.
odyssey2-keyboard-title = 本体キーボード

## The debugger.

# Context: Processor panel with The Voice installed. $reset is On or Off, $t0 is the pin level (0 or 1), $position is the next speech ROM address and bit. Room: one line.
debug-odyssey2-voice = The Voice · リセット { $reset } · T0 { $t0 } · 音声 ROM { $position }
# Context: Odyssey² debugger, tab for the video and sound chip. Room: ~16 characters.
debug-odyssey2-video = 映像チップ
# Context: Odyssey² debugger, video chip page, shown when there is no data yet. Room: a line.
debug-odyssey2-video-none = この時点では映像チップを表示できません。
# Context: Odyssey² debugger, video chip page, one line of switches. Each value is On or Off. Objects are sprites and characters; dots are drawn at the crossings of the grid; fill widens the vertical bars of the grid. Room: a line.
debug-odyssey2-switches = オブジェクト: { $objects } · グリッド: { $grid } · 交点: { $dots } · 塗りつぶし: { $fill }
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-on = オン
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-off = オフ
# Context: Odyssey² debugger, video chip page, name beside the background colour. Room: ~16 characters.
debug-odyssey2-background = 背景
# Context: Odyssey² debugger, video chip page, name of the grid of bars behind the objects, beside its colour and over its picture. Room: ~16 characters.
debug-odyssey2-grid = グリッド
# Context: Odyssey² debugger, video chip page, heading over the table of the four sprites. Room: ~16 characters.
debug-odyssey2-sprites = スプライト
# Context: Odyssey² debugger, video chip page, one sprite in a list of collisions, $number is 0 to 3. Room: ~16 characters.
debug-odyssey2-sprite = スプライト { $number }
# Context: Odyssey² debugger, video chip page, heading over the table of the twelve characters from the character ROM, and their name in a list of collisions. Room: ~16 characters.
debug-odyssey2-characters = 文字
# Context: Odyssey² debugger, video chip page, heading over the table of the quads: four characters that move together. Room: ~24 characters.
debug-odyssey2-quads = 4 文字グループ
# Context: Odyssey² debugger, video chip page, the vertical bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-vertical = 縦グリッド
# Context: Odyssey² debugger, video chip page, the horizontal bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-horizontal = 横グリッド
# Context: Odyssey² debugger, video chip page, a signal from outside the chip in a list of collisions. Room: ~20 characters.
debug-odyssey2-external = 外部信号
# Context: Odyssey² debugger, video chip page, $objects lists the objects whose collisions the program asked for. Room: a line.
debug-odyssey2-tested = 衝突の検査対象: { $objects }
# Context: Odyssey² debugger, video chip page, $objects lists the objects that touched a tested object since the program last read the register. Room: a line.
debug-odyssey2-met = 前回の読み出し以降の接触: { $objects }
# Context: Odyssey² debugger, video chip page, the sound generator. $state and $noise are On or Off, $volume is 0 to 15, $lines is 4 or 16: the picture lines between two steps of the sound. Room: a line.
debug-odyssey2-sound = サウンド: { $state } · 音量 { $volume } · ノイズ: { $noise } · { $lines } ラインごとに 1 ステップ
# Context: Odyssey² debugger, video chip page, the sprite is drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-all = 右へ半ピクセル
# Context: Odyssey² debugger, video chip page, rows 0, 2, 4 and 6 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-even = 偶数行を半ピクセル
# Context: Odyssey² debugger, video chip page, rows 1, 3, 5 and 7 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-odd = 奇数行を半ピクセル
# Context: Odyssey² debugger, tab for the processor. Room: ~16 characters.
debug-odyssey2-processor = プロセッサー
# Context: Odyssey² debugger, processor page, shown when there is no data yet. Room: a line.
debug-odyssey2-processor-none = この時点ではプロセッサーを表示できません。
# Context: Odyssey² debugger, processor page, shown when the console has no cartridge. Room: a line.
debug-odyssey2-no-cartridge = カートリッジなし
# Context: Odyssey² debugger, processor page, the part of the cartridge ROM that the program sees. $bank is its number, counted from 0, $last the number of the last one. Room: a line.
debug-odyssey2-bank = カートリッジのバンク: { $bank } (0 ～ { $last })
# Context: Odyssey² debugger, processor page, where the next instruction is. $offset is a place in the cartridge ROM, in hexadecimal. Room: a line.
debug-odyssey2-next = 次の命令: カートリッジ ROM の { $offset }
# Context: Odyssey² debugger, processor page, the next instruction is in the ROM of the console, not of the cartridge. Room: a line.
debug-odyssey2-next-firmware = 次の命令: 本体 ROM
# Context: Odyssey² debugger, processor page, button that sets a breakpoint at the next instruction, in its cartridge bank. Room: ~32 characters.
debug-odyssey2-stop-in-bank = このバンクのここで停止
# Context: Odyssey² debugger, processor page, tooltip of the button “Stop here in this bank”. Room: a line.
debug-odyssey2-stop-in-bank-hint = 別のバンクの同じアドレスでは停止しません。
# Context: Odyssey² debugger, processor page, after the row of the register bank that the program uses. Room: ~12 characters.
debug-odyssey2-selected = 選択中
# Context: Odyssey² debugger, processor page, $bank is MB0 or MB1, the half of program memory for the next jump or call. Room: a line.
debug-odyssey2-memory-bank = ジャンプと呼び出しの行き先: { $bank }
# Context: Odyssey² debugger, processor page, heading over the list of return addresses, newest first. Room: ~32 characters.
debug-odyssey2-stack = 戻りアドレス
# Context: Odyssey² debugger, processor page, the stack has no return address. Room: a line.
debug-odyssey2-stack-empty = スタックは空です。
# Context: Odyssey² debugger, processor page, after a return address. $ram is where it is in the internal RAM, $status the flags saved with it, both hexadecimal. Room: ~40 characters.
debug-odyssey2-stack-level = RAM { $ram } · 保存フラグ { $status }
# Context: Odyssey² debugger, processor page, $value is the timer in hexadecimal, $mode says what it counts, $flag is On or Off: the timer ran over. Room: a line.
debug-odyssey2-timer = タイマー: { $value } · { $mode } · オーバーフロー: { $flag }
# Context: Odyssey² debugger, processor page, the timer does not count. Room: ~32 characters.
debug-odyssey2-timer-stopped = 停止中
# Context: Odyssey² debugger, processor page, the timer steps every 32 machine cycles. $count is how many of them have passed. Room: ~40 characters.
debug-odyssey2-timer-cycles = マシンサイクル { $count } / 32
# Context: Odyssey² debugger, processor page, the timer counts the blanking signals of the picture. Room: ~40 characters.
debug-odyssey2-timer-blanks = 帰線消去信号を計数
# Context: Odyssey² debugger, processor page, interrupt of the timer. $enabled and $request are On or Off. Room: a line.
debug-odyssey2-timer-interrupt = タイマー割り込み: { $enabled } · 要求: { $request }
# Context: Odyssey² debugger, processor page, interrupt of the video chip. $enabled and $request are On or Off. Room: a line.
debug-odyssey2-video-interrupt = 映像割り込み: { $enabled } · 要求: { $request }
# Context: Odyssey² debugger, processor page, the program is inside an interrupt handler. Room: a line.
debug-odyssey2-in-service = 割り込みを処理中です。
# Context: Odyssey² debugger, processor page, the two output ports in hexadecimal. $pins has the levels on the pins of port 2, where the keyboard answers. Room: a line.
debug-odyssey2-ports = ポート 1: { $port1 } · ポート 2: { $port2 } · ポート 2 の端子: { $pins }
# Context: Odyssey² debugger, tab for the objects in the picture and the writes to the video chip. Room: ~16 characters.
debug-odyssey2-picture = 画面
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, button that starts keeping the writes. Room: ~24 characters.
debug-odyssey2-log-start = 記録を開始
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, button that stops keeping the writes and discards them. Room: ~24 characters.
debug-odyssey2-log-stop = 記録を停止
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, shown while no writes are kept. Room: a line.
debug-odyssey2-log-off = 記録を開始して 1 フレーム実行すると、オブジェクトとレジスターへの書き込みが表示されます。
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, legend: the colour of places where two or more objects lie on each other. Room: ~24 characters.
debug-odyssey2-overlap = 重なり
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, the place under the mouse pointer. $line counts lines from the top, $dot is the pixel from the left, $objects lists the objects there or is a dash. Room: a line.
debug-odyssey2-place = ライン { $line }、ドット { $dot }: { $objects }
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, heading over the list of register writes in one frame. $count is their number. Room: ~32 characters.
debug-odyssey2-writes = レジスターへの書き込み: { $count }
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the line of the picture. Room: ~10 characters.
debug-odyssey2-write-line = ライン
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the pixel on the line. Room: ~10 characters.
debug-odyssey2-write-dot = ドット
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the address of the register. Room: ~12 characters.
debug-odyssey2-write-register = レジスター
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the value written. Room: ~10 characters.
debug-odyssey2-write-value = 値
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the address of the instruction that wrote. Room: ~12 characters.
debug-odyssey2-write-from = 命令
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, after a write that had no effect, because the chip locks the registers of what it is showing. Room: ~32 characters.
debug-odyssey2-write-ignored = 無視: 表示中は変更不可

## Cartridge speech ROM.

# Context: Name of the slot for a cartridge's own serial speech ROM on the game's page (group library-attached) and inside launch-failure text. Room: ~24 characters.
library-slot-odyssey2-speech = 音声 ROM
# Context: Launch-failure reason: a cartridge with The Voice enabled needs its own speech ROM, which is not attached. $slot names the slot, $role is its technical role id, $bytes is the expected length, $sha1 the expected digest. Room: a paragraph.
error-odyssey2-speech-missing = The Voice が有効な場合、このカートリッジには { $bytes } バイト（SHA-1 { $sha1 }）の{ $slot }（{ $role }）が必要です。ゲームページで選択するか、The Voice を無効にしてください。
# Context: Launch-failure reason: the speech ROM attached to an Odyssey² cartridge does not match the expected image. $slot names the slot, $role is its technical role id, $bytes and $sha1 are the expected length and digest, $found and $found_sha1 those of the attached file. Room: a paragraph.
error-odyssey2-speech-wrong = { $slot }（{ $role }）に添付されたファイルは { $found } バイト（SHA-1 { $found_sha1 }）です。{ $bytes } バイト（SHA-1 { $sha1 }）の画像が必要です。ゲームページで正しい画像を選択してください。
# Context: Launch-failure reason: the chosen speech ROM file is empty or larger than the 32 KiB serial speech window; $size is the size in bytes as plain digits. Room: a paragraph.
error-odyssey2-speech-size = このファイルは { $size } バイトであり、Odyssey² カートリッジの音声 ROM として有効なサイズではありません。

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-odyssey2 = Odyssey²
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-magnavox = Magnavox
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-magnavox-voice = Magnavox （The Voice 装着）
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-g7000 = Videopac G7000
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-g7000-voice = Videopac G7000 （The Voice 装着）
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-c52 = Philips C52
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-c52-voice = Philips C52 （The Voice 装着）
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-brazil = Philips Odyssey
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-brazil-voice = Philips Odyssey （The Voice 装着）
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-north-america = 北米
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-europe = ヨーロッパ
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-france = フランス
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-brazil = ブラジル
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-odyssey2-stock = 純正ファームウェア
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-firmware = 8048 内蔵プログラム ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-c52-firmware = 8048 内蔵プログラム ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-characters = 文字 ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-voice-processor = The Voice の内蔵 ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-voice-speech = The Voice の音声 ROM
