# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } bios または bios_dir に対応する Atari XEGS のファームウェアを指定してください。

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Atari XEGS のカートリッジを指定し、種類を判別できない場合は cart_type を指定してください。

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = このカートリッジは別のシステム用です。Atari XEGS 用のカートリッジを指定してください。

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = Atari XEGS のポート { $port } では { $device } を使用できません。empty、joystick、paddles のいずれかを指定してください。

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 カートリッジ|- フレーム数 [top-run --help の XEGS オプション]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Atari XEGS のオプションを使用するには system に a8 を指定してください。

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = path に Atari XEGS のカートリッジを指定してください。

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Atari XEGS のファームウェアは bios または a8 オプションのどちらか一方に指定してください。

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA とマップ

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = この時点では PIA とメモリーマップを表示できません。

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = ポート

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = 読み出し

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = ラッチ

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = 方向

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = 制御

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = メモリーマッパーから見た PORTB: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = PORTB に書き込んだ命令を表示するには、最終書き込みの追跡をオンにしてください。

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = 追跡の開始以降、PORTB への書き込みはありません。

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = PORTB への最終書き込み { $pc }: { $value }、ティック { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = PORTB への最終書き込み: { $value }、ティック { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = メモリーマップ

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY と ANTIC は同じマップを使います。

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = OS ROM

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = セルフテスト ROM

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = BASIC ROM

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = 内蔵ゲーム ROM

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = カートリッジ ROM

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = カートリッジ ROM、バンク { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = カートリッジ制御

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = 拡張

# Context: Atari XEGS cartridge type with no known board name; $number is its catalogue number. Room: ~40 characters.
a8-type-other = カートリッジ タイプ { $number }

# Context: Atari XEGS cartridge type: $board is a board maker or family name, not translated; $size is in KB. Room: ~40 characters.
a8-type-named = { $board } カートリッジ、{ $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge without bank switching; $size is in KB. Room: ~40 characters.
a8-type-standard = 標準、{ $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge seen in the lower half of the cartridge area; $size is in KB. Room: ~40 characters.
a8-type-low = 下位バンク、{ $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board (XEGS is a name, not translated); $size is in KB. Room: ~40 characters.
a8-type-banked = XEGS バンク切り替え、{ $size } KB

# Context: Atari XEGS cartridge type: the other wiring of a bank-switched XEGS board; $size is in KB. Room: ~40 characters.
a8-type-banked-alternate = XEGS バンク切り替え（別配線）、{ $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board that the program can turn off; $size is in KB. Room: ~40 characters.
a8-type-banked-switchable = XEGS バンク切り替え（切り離し可）、{ $size } KB

# Context: Atari XEGS cartridge type: a file holding the chip contents in the order the chip stores them; $board is a board name, $size is in KB. Room: ~40 characters.
a8-type-raw = { $board } カートリッジ（チップの生データ順）、{ $size } KB

# Context: Window and library title of a console started without a cartridge, running its built-in game.
a8-start-game-name = Atari XEGS（内蔵ゲーム）

# Context: Window and library title of a console started without a cartridge, running its built-in BASIC (a name, not translated).
a8-start-basic-name = Atari XEGS（BASIC）

# Context: Entry of the "Start console without a game" menu: the Atari XEGS with its built-in game. Room: ~40 characters.
a8-menu-start-game = Atari XEGS（内蔵ゲーム）

# Context: Entry of the "Start console without a game" menu: the Atari XEGS in its built-in BASIC. Room: ~40 characters.
a8-menu-start-basic = Atari XEGS（BASIC）

# Context: Title of the Atari XEGS cartridge type dialog; $title is the game file name. Room: one or two lines.
a8-type-title = { $title } のカートリッジの種類を選んでください

# Context: Body of the Atari XEGS cartridge type dialog. Room: three lines.
a8-type-body = このファイルは複数の種類のカートリッジに当てはまります。ゲームが起動しない場合や表示がおかしい場合は、ゲームの設定で種類を変えてください。

# Context: Launch-failure reason: no Atari XEGS operating system ROM was found. "Settings → BIOS" is the screen. Room: a paragraph.
a8-error-firmware-os = Atari XEGS のファームウェアが見つかりません。「設定」→「BIOS」で 32 KB の一体型 ROM か、16 KB の OS ROM を追加してください。

# Context: Launch-failure reason: BASIC (a name, not translated) was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-basic = Atari BASIC が見つかりません。「設定」→「BIOS」で 8 KB の BASIC ROM か、32 KB の一体型 ROM を追加してください。

# Context: Launch-failure reason: the built-in game was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-game = 内蔵ゲームが見つかりません。「設定」→「BIOS」で 8 KB のゲーム ROM か、32 KB の一体型 ROM を追加してください。

# Context: Launch-failure reason: a firmware file exists but cannot be used; $slot names it and $detail is the cause. Room: a paragraph.
a8-error-firmware-unusable = { -product-name } は { $slot } を使えませんでした。「設定」→「BIOS」でファイルを確認してください。{ $detail }

# Context: Launch-failure reason: an Atari XEGS cartridge file is cut short. Room: a paragraph.
a8-error-cart-truncated = このファイルは不完全です。ゲームの完全なコピーを用意してください。

# Context: Launch-failure reason: the file header names a cartridge type that is not supported; $number is that type. Room: a paragraph.
a8-error-cart-unsupported = このファイルはカートリッジ タイプ { $number } 用で、対応していません。

# Context: Launch-failure reason: the cartridge type saved for this game does not fit its file. "Cartridge type" and "Auto" are settings labels. Room: a paragraph.
a8-error-cart-wrong-choice = このゲームに選んだカートリッジの種類はファイルに合いません。ゲームの設定で「カートリッジの種類」を「自動」にしてください。

# Context: Launch-failure reason: the file size matches no Atari XEGS cartridge; $bytes is the size. Room: a paragraph.
a8-error-cart-size = このファイルは { $bytes } バイトで、Atari XEGS のカートリッジの大きさではありません。

# Context: Launch-failure reason: the file fits several Atari XEGS cartridge types. Room: a paragraph.
a8-error-cart-ambiguous = このファイルは複数の種類のカートリッジに当てはまります。ゲームの設定でカートリッジの種類を選んでください。

# Context: Console switch name: the momentary Start key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-start = Start

# Context: Console switch name: the momentary Option key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-option = Option

# Context: Tooltip of the Atari XEGS Reset button. Room: one line.
a8-console-reset-hint = 本体の Reset ボタンを押します。電源は切れません。

# Context: Checkbox and menu item: whether the XEGS keyboard is plugged into the console. Room: ~16 characters.
a8-console-keyboard = キーボード

# Context: Tooltip of the Keyboard checkbox of the Atari XEGS. Room: one line.
a8-console-keyboard-hint = XEGS のキーボードを本体に接続したり、外したりします。

# Context: Button and menu item that opens the on-screen keyboard. Room: ~24 characters.
a8-console-screen-keyboard = 画面キーボード

# Context: Title of the Atari XEGS on-screen keyboard window. Room: ~24 characters.
a8-keyboard-title = XEGS キーボード

# Context: On-screen keyboard window, when the keyboard is unplugged from the console. Room: one line.
a8-keyboard-detached = キーボードが本体に接続されていません。

# Context: On-screen keyboard window button that plugs the keyboard in. Room: ~16 characters.
a8-keyboard-attach = 接続する

# Context: Help line under the on-screen keyboard. Shift and Control are key names, not translated. Room: two lines.
a8-keyboard-hint = Shift と Control は次のキー入力まで有効です。コントローラーでは十字キーで移動し、決定ボタンで押し、戻るボタンで閉じます。

# Context: Atari XEGS General tab: the television standard of the console. Room: ~24 characters.
option-a8-video = TV 方式
    .help = NTSC の本体はアメリカ大陸で、PAL の本体はヨーロッパで販売されました。

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-ntsc = NTSC

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-pal = PAL

# Context: Atari XEGS General tab: run-ahead, an input lag reduction. Room: ~24 characters.
option-a8-run-ahead = ランアヘッド
    .help = 次のフレームを先に表示して、入力の遅れを隠します。

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-0 = オフ

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-1 = 1 フレーム

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-2 = 2 フレーム

# Context: Atari XEGS Controls tab: the device plugged into port 1. Room: ~24 characters.
option-a8-port1 = ポート 1
    .help = 本体のこのポートに接続する機器です。

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-joystick = ジョイスティック

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-paddles = Atari パドル

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-lightgun = XG-1 光線銃

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-empty = なし

# Context: Atari XEGS Controls tab: the device plugged into port 2. Room: ~24 characters.
option-a8-port2 = ポート 2
    .help = 本体のこのポートに接続する機器です。

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-joystick = ジョイスティック

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-paddles = Atari パドル

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-lightgun = XG-1 光線銃

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-empty = なし

# Context: Atari XEGS Controls tab: whether the keyboard peripheral is plugged in. Room: ~24 characters.
option-a8-keyboard = キーボード
    .help = XEGS のキーボードは本体に接続する周辺機器です。「自動」では BASIC のときに接続します。

# Context: Keyboard choice. Room: ~16 characters.
option-a8-keyboard-auto = 自動

# Context: Keyboard choice: plugged in. Room: ~16 characters.
option-a8-keyboard-attached = 接続

# Context: Keyboard choice: unplugged. Room: ~16 characters.
option-a8-keyboard-detached = 取り外し

# Context: Atari XEGS Video tab: the borders around the picture. Room: ~24 characters.
option-a8-crop = ボーダー
    .help = 「非表示」はテレビで見える範囲を表示します。「表示」は見えるオーバースキャン領域も含めます。

# Context: Border choice. Room: ~16 characters.
option-a8-crop-active = 非表示

# Context: Border choice. Room: ~16 characters.
option-a8-crop-full = 表示

# Context: Atari XEGS Video tab: the shape of the picture. Room: ~24 characters.
option-a8-aspect = 縦横比
    .help = 画面の形です。

# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a8-aspect-television = TV

# Context: Aspect choice. Room: ~24 characters.
option-a8-aspect-square = 正方形ピクセル

# Context: BIOS settings row and launch-failure text: the Atari XEGS operating system ROM. Room: ~32 characters.
settings-bios-slot-a8-os-16k = Atari XEGS の OS

# Context: BIOS settings row and launch-failure text: the BASIC ROM. Room: ~32 characters.
settings-bios-slot-a8-basic = Atari BASIC

# Context: BIOS settings row and launch-failure text: the ROM of the built-in game. Room: ~32 characters.
settings-bios-slot-a8-xegs-game = Atari XEGS 内蔵ゲーム

# Context: BIOS settings row and launch-failure text: one ROM holding the operating system, BASIC and the game. Room: ~32 characters.
settings-bios-slot-a8-xegs-combined = Atari XEGS 一体型ファームウェア

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-os-16k = 16 KB の OS ROM。32 KB の一体型 ROM があれば不要です。

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-basic = 8 KB の BASIC ROM。一体型 ROM なしで BASIC を起動するのに必要です。

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-game = 8 KB のゲーム ROM。一体型 ROM なしで内蔵ゲームを起動するのに必要です。

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-combined = OS、BASIC、内蔵ゲームをまとめた 32 KB の ROM。

# Context: Guest faults button to start tracking. Room: ~24 characters.
debug-a8-fault-start = 検出を開始

# Context: Guest faults button to stop tracking. Room: ~24 characters.
debug-a8-fault-stop = 検出を停止

# Context: Guest faults button to clear findings. Room: ~24 characters.
debug-a8-fault-clear = 検出結果を消去

# Context: Guest faults hint displayed while tracking is off. Room: two lines.
debug-a8-fault-hint = 検出を開始してから、実行またはステップ実行するとハードウェア上の問題を探せます。

# Context: Guest faults status displayed while tracking is on. Room: two lines.
debug-a8-fault-coverage = ルールごとに結果を1件残し、繰り返しを数えます。検出を停止すると結果は消えます。

# Context: Instruction address in hexadecimal. SALLY is the CPU name. Room: ~32 characters.
debug-a8-fault-pc = SALLY 命令 { $pc }

# Context: Number of times the rule fired. Room: ~32 characters.
debug-a8-fault-count = 発生回数: { $count }

# Context: Question at the end of the copied prompt. Room: a paragraph.
debug-a8-fault-prompt = Atari XEGS でこの結果が出た原因を調べ、必要であれば修正案を出してください。

# Context: Title for a write ignored by firmware ROM. Room: ~48 characters.
debug-a8-fault-rom = ファームウェア ROM への書き込みを無視

# Context: Description of an ignored ROM write. $value and $address are hexadecimal.
debug-a8-fault-rom-text = ファームウェア ROM が RAM を覆っているときに、SALLY が { $address } に { $value } を書き込みました。RAM は変化しませんでした。

# Context: Title for a write to cartridge control while the slot is empty. Room: ~48 characters.
debug-a8-fault-empty-cart = 空のカートリッジスロットへの書き込み

# Context: Description of a write to an empty cartridge slot. $value and $address are hexadecimal.
debug-a8-fault-empty-cart-text = カートリッジが装着されていない状態で、SALLY がカートリッジ制御アドレス { $address } に { $value } を書き込みました。

# Context: Title for a CPU halted on JAM. Room: ~48 characters.
debug-a8-fault-jam = JAM オペコードで CPU が停止

# Context: Description of SALLY halting. $value and $address are hexadecimal.
debug-a8-fault-jam-text = SALLY が { $address } でオペコード { $value } を読み取り、リセットまで停止しました。
