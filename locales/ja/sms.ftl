# SPDX-License-Identifier: MPL-2.0
### Master System.

# Context: Master System General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-sms-tv = 映像方式
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-pal = PAL
# Context: Master System Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-sms-fault-start = 検出を開始
# Context: Master System Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-sms-fault-stop = 検出を停止
# Context: Master System Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-sms-fault-clear = 検出結果を消去
# Context: Master System Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-sms-fault-hint = 検出を開始してから、実行またはステップ実行するとハードウェア上の問題を探せます。
# Context: Master System Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-sms-fault-coverage = ルールごとに結果を1件残し、繰り返しを数えます。検出を停止すると結果は消えます。
# Context: Master System Guest faults panel: empty state while the detectors run. Room: one line.
debug-sms-fault-empty = まだ何も検出されていません。
# Context: Master System Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-sms-fault-copy = プロンプトをコピー
# Context: Master System Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-sms-fault-pc = Z80 命令 { $pc }
# Context: Master System Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-sms-fault-count = 発生回数: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. The panel also serves the Game Gear. Room: a paragraph.
debug-sms-fault-prompt = Master System または Game Gear でこの結果が出た原因を調べ、必要であれば修正案を出してください。
# Context: Master System Guest faults panel, title: the game sent data to the video chip too quickly. Room: ~48 characters.
debug-sms-fault-spacing = VDP へのデータ転送が速すぎます
# Context: Master System Guest faults panel, description (also in the copied prompt): $line is a picture line; the other values are CPU cycle counts, with $bound the minimum Sega documents. VDP is the video chip. Room: a paragraph.
debug-sms-fault-spacing-text = 画面のライン { $line } で、Z80 が { $measured } サイクル後に VDP のデータポートを再び使いました。Sega の資料では、画面の描画中は最短 { $bound } サイクルです。最も短い間隔: { $worst }。実機ではデータが失われる可能性があります。垂直帰線期間に転送するか、ループを遅くしてください。
# Context: Master System Guest faults panel, title: the game changed colours while the picture was drawn. Room: ~48 characters.
debug-sms-fault-palette = 画面の描画中にパレットを変更しました
# Context: Master System Guest faults panel, description (also in the copied prompt): $line and $column are the position in the picture. Room: a paragraph.
debug-sms-fault-palette-text = 画面のライン { $line }、ピクセル { $column } の付近で、Z80 がカラーメモリーに書き込みました。Sega の Game Gear の資料では、画面の描画中にパレットへ書き込むと画面がちらつきます。色は保存されます。垂直帰線期間または水平帰線期間に書き込んでください。
# Context: Master System Guest faults panel, title: the game read an I/O port that no device on this console answers. Room: ~48 characters.
debug-sms-fault-port = 応答のないポートを読み取りました
# Context: Master System Guest faults panel, description (also in the copied prompt): $port is a hexadecimal port number such as $DE. $DC and $DD are port numbers, keep them. Room: a paragraph.
debug-sms-fault-port-text = Z80 が I/O ポート { $port } を読みましたが、この本体ではどのデバイスも応答しません。値は本体のモデルによって変わるため、実機では動作が変わる可能性があります。コントローラーは $DC と $DD で読んでください。

# Context: Input for the SG-1000 Graphic Board, shown after its name in the cartridge menu. Room: ~26 characters.
control-sg-tablet-pen = ペン（マウスまたはタッチ）
