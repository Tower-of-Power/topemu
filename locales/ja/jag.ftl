# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = このファイルは Jaguar 用ではありません。{ -product-name } が開けるのは、カートリッジイメージ（.j64、.jag、.rom）か、ABS、COFF、JagServer 形式の実行ファイルです。Jaguar のカートリッジだとわかっている場合は、カートリッジのシステムを選んでもう一度開いてください。
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = { $size } MB カートリッジ（ヘッダーなし）
# Context: Library table, list, grid and details badge: a cartridge image without its first 8 KiB, beside a whole image with the same title. Room: ~16 characters.
library-badge-no-boot-header = ヘッダーなし
# Context: Library row, a sentence for screen readers only.
library-row-no-boot-header = ブートヘッダーなし。
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = { $format } 実行ファイル
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-open-boot = このカートリッジファイルにはブートヘッダーがないため、TopEmu のブートROMで起動しました。
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-no-boot-rom = Jaguar のブートROMが見つからないため、このカートリッジを TopEmu のブートROMで起動しました。
# Context: Launch-failure reason: a program file (ABS, COFF or JagServer) without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = これは Jaguar のプログラムファイルで、カートリッジではありません。開発用本体のブートROMでしか起動できませんが、見つかりませんでした。{ $newer } または { $older } を BIOS フォルダー（{ $folder }）に入れてください。通常の本体のブートROMでは起動できません。
# Context: Launch-failure reason: the game's Boot ROM setting holds a name that this build does not have. $value is that name, not translated. Room: a paragraph.
jaguar-unknown-boot-rom = このバージョンの { -product-name } は、「ブートROM」の設定値「{ $value }」に対応していません。このゲームの設定で別のブートROMを選んでください。

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = 実行プロファイル
    .help = 「最速」は処理時間を短縮します。「高精度」はハードウェアのタイミングを一つずつ再現するため大幅に遅くなりますが、タイミングデバッガーと整合性の認証に必要です。設定はゲームを開いたときに適用されます。
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = 高精度
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-jag-execution-profile-play = 最速

# Context: An integrity claim was attempted while running the Fastest profile.
jaguar-claim-play = 整合性の認証には Jaguar の「高精度」プロファイルが必要です。
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = スロット { $slot } には Jaguar の「高精度」プロファイルが必要です。「高精度」を選んでゲームを開き直してください。
# Context: A savestate needs the Fastest schedule. The slot is a number.
jaguar-state-requires-play = スロット { $slot } には Jaguar の「最速」プロファイルが必要です。対応するバージョンで「最速」を選び、ゲームを開き直してください。

# Context: A timing debugger command requires the reference model.
jaguar-debugger-requires-exact = Jaguar のタイミングデバッガーを使うには、「高精度」を選び、ゲームを開き直してください。

# Context: A savestate requires the older build that created it. The slot is a number.
jaguar-state-requires-older-play = スロット { $slot } には、保存時に使用した旧バージョンの Jaguar が必要です。

## CD BIOS call trace

# Context: CD BIOS debugger heading for the current hardware used by the CD player and Virtual Light Machine.
debug-jag-player-live = CD プレーヤーと VLM のハードウェア（現在）
# Context: CD BIOS debugger heading for a snapshot taken when the named function began. $call is its name.
debug-jag-player-entry = { $call } 呼び出し時のハードウェア
# Context: The CD mechanism reset line is asserted while the console continues to run.
debug-jag-player-reset = ドライブをリセット中
# Context: The CD drive is starting the disc motor.
debug-jag-player-spin-up = 回転開始中
# Context: The CD drive is moving to a requested position.
debug-jag-player-seeking = シーク中
# Context: CD drive volume. $volume is the raw level, from 0 to 255.
debug-jag-player-volume = 音量 { $volume }/255
# Context: Position from CD subchannel Q. $track and $index are numbers, $kind is audio or data, $relative and $absolute are times in minutes, seconds and frames.
debug-jag-player-position = Q · トラック { $track }（{ $kind }）· インデックス { $index } · トラック時間 { $relative } · ディスク時間 { $absolute }
# Context: No trustworthy position frame in the staged Q subchannel during playback or pause.
debug-jag-player-no-position = 有効な Q 位置情報なし

# Context: Title and menu item of the debugger panel that lists CD BIOS calls.
debug-jag-bios = CD BIOS の呼び出し
# Context: CD BIOS calls panel, explanation above the list. $3000 is a memory address.
debug-jag-bios-note = $3000 のジャンプテーブルに入る呼び出しです。名前は開発者向け資料に従います。独自のコードをそこに置くプログラムも表示されます。
# Context: CD BIOS calls panel when nothing was recorded.
debug-jag-bios-empty = まだ呼び出しの記録がありません。このページを開いたままゲームを実行してください。
# Context: CD BIOS calls panel: names of the six list columns, in order. Ticks are time units.
debug-jag-bios-columns = 開始ティック · 戻り先 · 呼び出し · 引数 · 結果 · 所要ティック
# Context: CD BIOS calls panel, duration column: the call has not returned.
debug-jag-bios-running = 実行中
# Context: CD BIOS calls panel, duration column: a console reset ended the call.
debug-jag-bios-reset = リセット
# Context: CD BIOS calls panel, duration column: the program left the call without returning from it.
debug-jag-bios-abandoned = 戻らず終了
# Context: CD BIOS calls panel: heading above the drive commands and sectors seen during the selected call. $call is a function name.
debug-jag-bios-traffic = { $call } 中のドライブ通信
# Context: CD BIOS calls panel, selected call: the raw version value found in memory at $3004. $word is a hexadecimal number.
debug-jag-bios-version = $3004 のバージョンワード: { $word }
# Context: CD BIOS calls panel, selected call: the drive did nothing in that time.
debug-jag-bios-no-traffic = ドライブのコマンド、応答、セクターの記録はありません。
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-single = 等速
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-double = 倍速
# Context: CD BIOS call argument: the drive reads audio, not data.
debug-jag-bios-audio = オーディオ
# Context: CD BIOS call argument: the drive reads data, not audio.
debug-jag-bios-data = データ
# Context: CD BIOS call argument: CD data is sent to Jerry, a chip.
debug-jag-bios-jerry-on = Jerry へ送る
# Context: CD BIOS call argument: CD data is not sent to Jerry, a chip.
debug-jag-bios-jerry-off = Jerry へ送らない
# Context: CD BIOS call argument: the call returns before the drive finishes.
debug-jag-bios-at-once = すぐに戻る
# Context: CD BIOS call argument: the call waits for the drive.
debug-jag-bios-wait = 待つ
# Context: CD BIOS call argument: move to the position without storing data.
debug-jag-bios-seek = シークのみ

# Context: Jaguar General tab, the circuit board the cartridge image is put on. Room: ~24 characters.
option-jag-cartridge-board = カートリッジ基板
    .help = Skunkboard には「設定 → BIOS」でファームウェアを指定してください。緑の画面で上を押します。4 MB を超えるゲームでは A と上を押します。GameDrive は最大 16 MB のイメージに対応します。どちらもデバッガーのテキストコンソールに出力できます。ファイル付きまたはメモリーカード付きを選ぶと、セーブフォルダーにセーブデータと同名の .jag.zip があれば読み込みます。テキストコンソールで変更内容の書き出しや Skunkboard への入力ができます。Hardcore モードでは使えません。
# Context: Cartridge board choice: the board games were sold on.
option-jag-cartridge-board-standard = 標準
# Context: Cartridge board choice: Skunkboard is a product name.
option-jag-cartridge-board-skunkboard = Skunkboard
# Context: Cartridge board choice: the Skunkboard, connected to a computer that shows the program's text. Room: ~32 characters.
option-jag-cartridge-board-skunkboard-console = Skunkboard（テキストコンソール付き）
# Context: Cartridge board choice: GameDrive is a product name.
option-jag-cartridge-board-gamedrive = GameDrive
# Context: Cartridge board choice with file and keyboard services enabled.
option-jag-cartridge-board-skunkboard-files = Skunkboard（ファイルと入力付き）
# Context: Cartridge board choice with a virtual memory card inserted.
option-jag-cartridge-board-gamedrive-card = GameDrive（メモリーカード付き）
# Context: Text console button that saves a snapshot of all virtual files.
debug-jag-export = ファイルを ZIP に書き出す…
# Context: Skunkboard text field label with maximum line length.
debug-jag-input = 入力（255 バイト）
# Context: Button to queue one line for the next Skunkboard input request.
debug-jag-send = 1 行送信
# Context: Launch error for an invalid development cartridge ZIP at $path.
jaguar-host-invalid = { $path } を読み込めません。ファイル数が 32 個以内、データが合計 512 KiB 以内の ZIP を使用してください。名前には 64 バイト以内の相対パスを指定してください。
# Context: Debugger button and window title: text a program sends through its development cartridge. Room: ~24 characters.
debug-jag-console = テキストコンソール
# Context: Debugger text console, checkbox that turns the console on.
debug-jag-console-capture = プログラムのテキストを記録
# Context: Debugger text console with no text yet.
debug-jag-console-waiting = プログラムからのテキストを待っています。
# Context: Launch-failure reason: a development board is chosen and Hardcore is on. $board is Skunkboard or GameDrive. Room: a paragraph.
jaguar-board-hardcore = { $board } カートリッジは RetroAchievements の Hardcore モードでは実行できません。Hardcore をオフにするか、カートリッジ基板で「標準」を選んでください。
# Context: BIOS settings row and launch-failure text: the Skunkboard development cartridge's own program. Room: ~32 characters.
settings-bios-slot-jag-skunkboard = Skunkboard ファームウェア
# Context: BIOS settings row, description of the Skunkboard firmware. Room: one line.
jaguar-bios-skunkboard-detail = Skunkboard のフラッシュにあるプログラム。任意で、この基板に設定したゲームが使います。
# Context: Launch-failure reason: the Skunkboard is chosen without its firmware. $folder is a path. Room: a paragraph.
jaguar-need-skunkboard = このゲームは Skunkboard に設定されていますが、Skunkboard のファームウェアが見つかりません。「設定 → BIOS」で選ぶか、BIOS フォルダー（{ $folder }）に入れてください。カートリッジ基板で「標準」を選ぶこともできます。
