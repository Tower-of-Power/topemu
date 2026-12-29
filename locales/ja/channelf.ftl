# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/channelf.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the first of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-1 = Channel F ファームウェア ROM 1
# Context: BIOS page and launch-failure text: name of the second of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-2 = Channel F ファームウェア ROM 2
# Context: One ROM chip in error-channelf-firmware-missing and error-channelf-firmware-unusable; $slot is the slot's name, $size is a plain number, $images holds chip names with their SHA-1, separated by slashes: any one of them will do. Room: a line.
error-channelf-firmware-image = { $slot }、{ $size } バイト: { $images }
# Context: Launch-failure reason: one or both of the Channel F's ROM images were not found; $images lists them, each as error-channelf-firmware-image. Room: a paragraph.
error-channelf-firmware-missing = Channel F のゲームには本体の 2 つの ROM イメージが必要です。見つからないもの: { $images }。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the file chosen for a Channel F ROM slot cannot be used; $image is error-channelf-firmware-image and $detail a technical sentence. Room: a paragraph.
error-channelf-firmware-unusable = この Channel F の ROM イメージに選択されたファイルは使用できません: { $image }。設定 → BIOS で正しいファイルを選択してください。{ $detail }
# Context: Launch-failure reason: the cartridge file holds no program. Room: a paragraph.
error-channelf-cart-empty = このファイルにはカートリッジのプログラムがありません。
# Context: Launch-failure reason: the cartridge file is longer than any Channel F cartridge can be. Room: a paragraph.
error-channelf-cart-size = このファイルは Channel F のカートリッジには大きすぎます。
# Context: Launch-failure reason: a cartridge file in the .chf container ends too early or contradicts itself. Room: a paragraph.
error-channelf-cart-damaged = このカートリッジファイルは壊れているか、不完全です。
# Context: Launch-failure reason: the .chf file asks for a cartridge board, a chip or a format version that TopEmu does not know. Room: a paragraph.
error-channelf-cart-board = このカートリッジファイルには、エミュレートされていないカートリッジ基板が必要です。
# Context: Library, title of the Fairchild Channel F with no cartridge in it: the two games in its firmware. The names are those of the games: keep them. Room: ~60 characters, cut at the end if longer.
game-channelf-empty = 内蔵ゲーム: Tennis、Hockey

# Context: Channel F debugger. Tab for the F8 CPU and address registers.
debug-channelf-processor = F8 レジスター
# Context: Channel F debugger. Tab for the bus log. ROMC is a signal name.
debug-channelf-romc = ROMC トレース
# Context: Channel F debugger. Tab for the stored picture and write circuit.
debug-channelf-video = フレームバッファー
# Context: Channel F debugger. Tab for the four ports, controllers and tone circuit.
debug-channelf-ports = ポートとサウンド
# Context: Channel F debugger. Bus driver column when no device drives the data lines.
debug-channelf-undriven = バス未駆動
# Context: Channel F debugger. Bus driver column when several devices drive the data lines.
debug-channelf-conflict = 競合
# Context: Channel F debugger. Column for a chip that owns registers or drives the bus.
debug-channelf-device = デバイス
# Context: Channel F debugger. No unique opcode address can be recovered at this cut.
debug-channelf-no-fetch = フェッチアドレス不明
# Context: Channel F debugger. Warning above the per-device counters when the copies differ.
debug-channelf-divergent = デバイスごとに PC0 の値が異なります。
# Context: Channel F debugger. Heading above the 64 scratchpad bytes. ISAR points to one byte.
debug-channelf-scratch = スクラッチパッド（ISAR を強調）
# Context: Channel F debugger. Precedes a hexadecimal byte index in the scratchpad.
debug-channelf-watch-scratch = 書き込み時に停止するバイト
# Context: Channel F debugger. Precedes a five-bit bus state code in hex.
debug-channelf-watch-romc = 停止する ROMC 状態
# Context: Channel F debugger. Precedes the port number in hex.
debug-channelf-watch-port = 書き込み時に停止するポート
# Context: Channel F debugger. Button to create a debugger rule at the selected address.
debug-channelf-add-stop = ブレークポイントを追加
# Context: Channel F debugger. Checkbox that enables ROMC cycle capture.
debug-channelf-record = サイクルを記録
# Context: Channel F debugger. Button to discard recorded cycles.
debug-channelf-clear = トレースを消去
# Context: Channel F debugger. Caption for the cycle log. Phi counts CPU clocks.
debug-channelf-recent = 新しい順 · Φ 終了クロック · ΔΦ 長さ
# Context: Channel F debugger. Port output latch column.
debug-channelf-latch = ラッチ
# Context: Channel F debugger. Port input column, as a program would read it.
debug-channelf-read = 読み取り値
# Context: Channel F debugger. Port 0 bit 6 disables only part of the controller inputs.
debug-channelf-gated = P0.6 により P4 と P1 のビット 6～7 が無効です。
# Context: Channel F debugger. Port 0 bit 6 is clear.
debug-channelf-enabled = コントローラーバッファー有効
# Context: Channel F debugger. Five console switches in hardware order. One means pressed.
debug-channelf-buttons = 本体ボタン（1 で押下）
# Context: Channel F debugger. Hand controller bits from 7 to 0. P1 is the right controller and P4 the left.
debug-channelf-switches = P1 右 · P4 左 · 押す、引く、右回転、左回転、前、後、左、右
# Context: Channel F debugger. Vertical counter tap selected by port 5 and digital level.
debug-channelf-tone = 音源のタップとレベル
# Context: Channel F debugger. RC envelope. $charge is a 16.16 hex value and $output is a sample level.
debug-channelf-decay = RC 電荷 { $charge } · 出力 { $output }
# Context: Channel F debugger. Show the video circuit’s resolved colors.
debug-channelf-colour = 表示色
# Context: Channel F debugger. Show the 2-bit cell values as shades of grey.
debug-channelf-raw = セルの生データ
# Context: Channel F debugger. Yellow outline. $x through $x_end and $y through $y_end are inclusive cell coordinates.
debug-channelf-window = 黄色の枠が表示範囲 · X { $x }～{ $x_end } · Y { $y }～{ $y_end }
# Context: Channel F debugger. Current scanline $line and cell row $row.
debug-channelf-counters = 走査線 { $line } · セル行 { $row }
# Context: Channel F debugger. The port 0 write strobe is high.
debug-channelf-strobe = ストローブがハイ · シーケンサーはリセット中
# Context: Channel F debugger. The next retrace will sample the cell latches.
debug-channelf-pending = 次の水平帰線で書き込み予定
# Context: Channel F debugger. No write was requested.
debug-channelf-idle = 書き込み待機中

# Context: Channel F General tab, board and television standard. Room: ~24 characters.
option-channelf-model = 本体
    .help = System II には SL90025 が必要です。
# Context: Original console, product name. Room: ~32 characters.
option-channelf-model-ntsc = Channel F (NTSC)
# Context: Second console, product name. Room: ~32 characters.
option-channelf-model-system2 = Channel F System II (NTSC)
# Context: First PAL model. Room: ~32 characters.
option-channelf-model-pal = 第1世代 (PAL)
# Context: Second PAL model. Room: ~32 characters.
option-channelf-model-pal2 = 第2世代 (PAL)
# Context: BIOS page, accepted first firmware chip. Room: a line.
settings-bios-detail-channelf-1 = SL31253 または SL90025 を使用します。System II には SL90025 が必要です。
# Context: BIOS page, shared second firmware chip. Room: a line.
settings-bios-detail-channelf-2 = すべてのモデルで SL31254 が必要です。
# Context: BIOS page, incompatible first chip selected. Room: a line.
settings-bios-channelf-system2 = System II には SL90025 が必要です。
# Context: Reason a RAM cheat cannot be enabled on this Channel F cartridge. Room: two lines.
cheats-channelf-unmounted = このカートリッジの指定したアドレスには書き込み可能な RAM がありません。

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-channelf = Channel F
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-channelf-original = 初代
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-channelf-system2 = System II
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-channelf-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-channelf-pal = PAL
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-channelf-channelf-1 = ROM 1
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-channelf-channelf-2 = ROM 2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-channelf-sl31253 = SL31253 + SL31254
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-channelf-sl90025 = SL90025 + SL31254
