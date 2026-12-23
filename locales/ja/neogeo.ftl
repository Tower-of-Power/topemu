# SPDX-License-Identifier: MPL-2.0
### Neo Geo family.

# Context: Neo Geo Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-neo-fault-start = 検出を開始
# Context: Neo Geo Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-neo-fault-stop = 検出を停止
# Context: Neo Geo Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-neo-fault-clear = 検出結果を消去
# Context: Neo Geo Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-neo-fault-hint = 検出を開始してから、実行またはステップ実行するとハードウェア上の問題を探せます。
# Context: Neo Geo Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-neo-fault-coverage = ルールごとに結果を1件残し、繰り返しを数えます。検出を停止すると結果は消えます。
# Context: Neo Geo Guest faults panel: how many times the detectors lost sight of the game, for example after loading a state. Room: one line.
debug-neo-fault-gaps = 観測の途切れ: { $count }
# Context: Neo Geo Guest faults panel: empty state while the detectors run. Room: one line.
debug-neo-fault-empty = まだ何も検出されていません。
# Context: Neo Geo Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-neo-fault-copy = プロンプトをコピー
# Context: Neo Geo Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-neo-fault-pc = 68000 命令 { $pc }
# Context: Neo Geo Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-neo-fault-count = 発生回数: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-neo-fault-prompt = Neo Geo でこの結果が出た原因を調べ、必要であれば修正案を出してください。
# Context: Neo Geo Guest faults panel, title: the game used the video memory ports too quickly. Room: ~48 characters.
debug-neo-fault-vram-spacing = VRAM アクセスの間隔が短すぎます
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): all three values are CPU cycle counts; $bound is the minimum SNK documents. Register and chip names stay as written. Room: a paragraph.
debug-neo-fault-vram-spacing-text = 68000 が { $measured } CPUサイクル後に LSPC のビデオメモリーポートを再び使いました。SNK の資料では最短 { $bound } サイクルです。最も短い間隔: { $worst }。実機ではアクセスが失われる可能性があります。
# Context: Neo Geo Guest faults panel, title: the reset timer that the game must keep restarting nearly ran out. Room: ~48 characters.
debug-neo-fault-watchdog = ウォッチドッグがリセット寸前です
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): both values are percentages of the timer period. Room: a paragraph.
debug-neo-fault-watchdog-text = ゲームがウォッチドッグを周期の { $percent }% まで放置しました。最も長い待ち時間: { $worst }%。$300001 への書き込みを増やさないと本体がリセットされます。
# Context: Neo Geo Guest faults panel, title: too many sprites on one line of the picture. Room: ~48 characters.
debug-neo-fault-sprites = 1ラインのスプライトが多すぎます
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $worst is the highest number of sprites, $line the picture line, $bound the hardware limit. Room: a paragraph.
debug-neo-fault-sprites-text = 画面のライン { $line } に最大 { $worst } 個のスプライトが重なりました。ハードウェアは最初の { $bound } 個だけを描画し、残りは表示しません。
# Context: Neo Geo Guest faults panel, title: a sound command may not have been noticed. Room: ~48 characters.
debug-neo-fault-command = NMI が無効のときにサウンドコマンドを送信
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $value is the command byte in hex. NMI is the name of a CPU signal. Room: a paragraph.
debug-neo-fault-command-text = Z80 の NMI が無効の間に、68000 がサウンドコマンド { $value } を送りました。そのため、コマンドはサウンドプログラムに割り込みませんでした。先にサウンドプログラムの準備ができているか確認してください。
# Context: Neo Geo Guest faults panel, title: a write to a video chip register had no effect. LSPC is the chip name. Room: ~48 characters.
debug-neo-fault-low-byte = LSPC レジスターの半分へのバイト書き込み
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is the hex address of the ignored write. Room: a paragraph.
debug-neo-fault-low-byte-text = 68000 が LSPC レジスターの下位側 { $address } に1バイトを書きました。チップはこの書き込みを無視します。レジスター全体を16ビットで書いてください。
# Context: Neo Geo Guest faults panel, title: the game changed or read colours while the picture was drawn. Room: ~48 characters.
debug-neo-fault-palette = 画面の描画中にパレットへアクセス
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address, $line the picture line. Room: a paragraph.
debug-neo-fault-palette-text = 画面の { $line } ライン目で、68000 がパレット RAM の { $address } にアクセスしました。実機では、その色が一瞬画面に出ることがあります。パレットは垂直ブランキング中に更新してください。
# Context: Neo Geo Guest faults panel, title: the game read an address where no hardware answers. Room: ~48 characters.
debug-neo-fault-open = 応答のないアドレスを読み取りました
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address. Room: a paragraph.
debug-neo-fault-open-text = 68000 が { $address } を読みましたが、どのデバイスも応答しません。返る値はエミュレーターごとに異なり、実機の値は確認されていません。ポインターを確認するか、書き込み専用レジスターの値を RAM に控えておいてください。
