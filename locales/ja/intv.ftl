# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/intv.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the system ROM (called the Executive) of the first Intellivision. Room: ~40 characters.
settings-bios-slot-intv-exec = Intellivision エグゼクティブ ROM
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision that Sears sold. Room: ~40 characters.
settings-bios-slot-intv-exec-sears = Sears 版エグゼクティブ ROM
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision II. Room: ~40 characters.
settings-bios-slot-intv-exec-2 = Intellivision II エグゼクティブ ROM
# Context: BIOS page and launch-failure text: name of the ROM that holds the Intellivision's letters and shapes. Room: ~40 characters.
settings-bios-slot-intv-grom = Intellivision グラフィック ROM
# Context: BIOS page and launch error, resident speech ROM of the optional Intellivoice. Room for about 40 characters.
settings-bios-slot-intv-speech = Intellivoice 音声 ROM
# Context: BIOS page, description of the speech image. Room for one line.
settings-bios-detail-intv-speech = 音声プロセッサー SP0256-012 に内蔵された 2,048 バイトの ROM です。
# Context: One firmware image in error-intv-firmware-missing and error-intv-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-intv-firmware-image = { $slot }、{ $size } バイト、SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the ROM images of the chosen Intellivision model were not found; $images lists them, each as error-intv-firmware-image. Room: a paragraph.
error-intv-firmware-missing = Intellivision のゲームには本体の ROM イメージが必要です。見つからないもの: { $images }。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the file chosen for an Intellivision ROM slot cannot be used; $image is error-intv-firmware-image and $detail a technical sentence. Room: a paragraph.
error-intv-firmware-unusable = この Intellivision の ROM イメージに選択されたファイルは使用できません: { $image }。設定 → BIOS で正しいファイルを選択してください。{ $detail }
# Context: Launch-failure reason: the file is empty, too large or an odd number of bytes; $size is the size in bytes as plain digits. Room: a paragraph.
error-intv-cart-size = このファイルは { $size } バイトで、Intellivision のカートリッジの大きさではありません。
# Context: Launch-failure reason: a cartridge file in the Intellicart container (.rom, or .bin) ends too early or fails its checksum. Room: a paragraph.
error-intv-cart-damaged = このカートリッジファイルは壊れているか、不完全です。
# Context: Launch-failure reason: the .cfg text file next to the cartridge file, which says where its parts go in memory, has a mistake or asks for something unsupported. Room: a paragraph.
error-intv-cart-description = このカートリッジと同じ場所にある .cfg ファイルは使用できません。修正するか、別の場所に移してゲームを起動してください。
# Context: Launch-failure reason: the memory layout of the cartridge asks for more than the file has or uses addresses of the console. Room: a paragraph.
error-intv-cart-map = このカートリッジのメモリ配置は、ファイルまたは本体に合いません。
# Context: Launch-failure reason: the cartridge is made for JLP, a modern cartridge board with extra memory. JLP is its name. Room: a paragraph.
# Context: Intellivision setting: which console runs the game. The Executive ROM is the console's system ROM. Room: ~28 characters.
option-intv-model = 本体
    .help = ゲームを動かす本体です。それぞれ専用のエグゼクティブ ROM が必要です。次にゲームを起動したときに変わります。
# Context: Intellivision console choice: the first model. Its name. Room: ~28 characters.
option-intv-model-intellivision = Intellivision
# Context: Intellivision console choice: the model that Sears sold. Its name. Room: ~28 characters.
option-intv-model-sears = Sears Super Video Arcade
# Context: Intellivision console choice: the smaller, later model. Its name. Room: ~28 characters.
option-intv-model-intellivision-2 = Intellivision II
# Context: Console setting for the optional speech module. Intellivoice is the product name.
option-intv-voice = Intellivoice
    .help = 音声モジュールを接続します。設定 → BIOS で音声 ROM を追加してください。
# Context: Board status when the speech module is attached.
intv-voice-connected = Intellivoice 接続中。
# Context: Board status when the cartridge supports speech but the module is unplugged.
intv-voice-disconnected = このカートリッジは音声に対応しています。本体設定で Intellivoice をオンにすると音声が流れます。
# Context: Intellivision setting: which boot firmware starts the console, the original ROMs or the free replacement that comes with TopEmu. Hardcore, Ranked and Verify are mode names. Room: ~28 characters.
option-intv-firmware = 起動ファームウェア
    .help = オリジナルの ROM を使わない自作ゲームは、TopEmu のオープンな起動ファームウェアで起動できます。標準では、ROM がない場合にだけ使われます。当時のゲームにはオリジナルの ROM が必要です。オープンなファームウェアでは Hardcore、Ranked、Verify を利用できません。変更は次回のゲーム起動時に反映されます。
# Context: Intellivision boot firmware choice, the default: the original ROMs, and the open firmware only if they are missing and the game can run without them. Room: ~28 characters.
option-intv-firmware-auto = オリジナル ROM を優先
# Context: Intellivision boot firmware choice: use the open firmware even if the original ROMs are there. Room: ~28 characters.
option-intv-firmware-open = 常にオープン版
# Context: Board status when the console runs on the open boot firmware that comes with TopEmu. Room: a line or two.
intv-open-firmware = オリジナルの ROM の代わりに TopEmu のオープンな起動ファームウェアで動作しています。Hardcore、Ranked、Verify は利用できません。
# Context: Controls page: horizontal axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-x = ディスク左右
# Context: Controls page: vertical axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-y = ディスク上下
# Context: Intellivision status chip. $keys names bound keys and $panel the keypad panel. Some games also start with the controller disc. Room: ~55 characters.
shell-chip-start-keys-intv-hand = { $keys } またはディスクで開始 · { $panel }
# Context: Controls page: the two upper side action buttons on the Intellivision hand controller (wired as one contact). Room: ~28 characters.
control-intv-hand-top = 上部ボタン
# Context: Controls page: the lower left side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-left = 左下ボタン
# Context: Controls page: the lower right side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-right = 右下ボタン

## The debugger.

# Context: Intellivision debugger, video chip pages, shown when there is no data yet. Room: a line.
debug-intv-none = この時点ではビデオチップを表示できません。
# Context: Intellivision debugger, tab with the picture made of cards behind the objects; also the name of that picture in a list of what an object touched. Room: ~16 characters.
debug-intv-background = 背景
# Context: Intellivision debugger, tab with every card. A card is a picture of 8 by 8 pixels, the console's word for a tile. Room: ~16 characters.
debug-intv-cards = カード
# Context: Intellivision debugger, tab with the eight moving objects (sprites). Room: ~16 characters.
debug-intv-objects = オブジェクト
# Context: Intellivision debugger, tab that shows how far the video chip is in the present frame. Room: ~16 characters.
debug-intv-frame = フレームの進行
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-yes = はい
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-no = いいえ
# Context: Intellivision debugger, background page: the mode in which the background colours come from a stack of four colours. Room: a line.
debug-intv-colour-stack = カラースタックモード
# Context: Intellivision debugger, background page: the mode in which each card has its own foreground and background colour. Room: a line.
debug-intv-two-colours = 前景・背景モード
# Context: Intellivision debugger, background page, name before the four colours of the stack. Room: ~16 characters.
debug-intv-stack = カラースタック
# Context: Intellivision debugger, name before the border's colour; also the border in a list of what an object touched. Room: ~16 characters.
debug-intv-border = ボーダー
# Context: Intellivision debugger, background page: how many pixels the picture moves, and whether the border hides the first column and row of cards. $column and $row are Yes or No. Room: a line.
debug-intv-scroll = 右への移動: { $right } · 下への移動: { $down } · 最初の列を隠す: { $column } · 最初の行を隠す: { $row }
# Context: Intellivision debugger, background and card pages: hint under the picture. Room: a line.
debug-intv-point = カードにポインターを合わせると詳細が表示されます。
# Context: Intellivision debugger, background page, the place under the pointer: its column and row, the address of its word and the word, both hexadecimal. Room: a line.
debug-intv-cell = 列 { $column }、行 { $row } · アドレス { $address } · ワード { $word }
# Context: Intellivision debugger, background page, the card under the pointer with the numbers of its two colours. Room: a line.
debug-intv-cell-card = カード { $card } · 前景色 { $foreground } · 背景色 { $background }
# Context: Intellivision debugger, background page, note on the card under the pointer: from here on the next colour of the stack is the background colour. Room: a line.
debug-intv-cell-advances = ここでカラースタックが次の色に進みます。
# Context: Intellivision debugger, background page, a place with four coloured squares instead of a card; $colours are four colour numbers. Room: a line.
debug-intv-cell-squares = 四角の色 { $colours } · 背景色 { $background }
# Context: Intellivision debugger, card page, heading over the cards of the graphics ROM. Room: ~24 characters.
debug-intv-graphics-rom = グラフィックROM
# Context: Intellivision debugger, card page, heading over the cards of the graphics RAM. Room: ~24 characters.
debug-intv-graphics-ram = グラフィックRAM
# Context: Intellivision debugger, card page, the card under the pointer and its hexadecimal address. Room: a line.
debug-intv-card = カード { $card } · アドレス { $address }
# Context: Intellivision debugger, object page, one of the eight objects in a list of what an object touched. Room: ~12 characters.
debug-intv-object = オブジェクト { $number }
# Context: Intellivision debugger, object page, number of the object's card and of its colour. Room: ~24 characters.
debug-intv-object-card = カード { $card } · 色 { $colour }
# Context: Intellivision debugger, object page, what the object has touched since the program cleared the list. Room: a line.
debug-intv-touched = 接触: { $objects }
# Context: Intellivision debugger, object page, note on an object that is switched off. Room: ~24 characters.
debug-intv-object-off = オフ
# Context: Intellivision debugger, object page, note on an object that is on but not drawn. Room: ~24 characters.
debug-intv-object-hidden = 描画なし
# Context: Intellivision debugger, object page, note on an object that takes no part in collisions. Room: ~24 characters.
debug-intv-object-passes = 衝突判定なし
# Context: Intellivision debugger, object page, note on an object that the background covers. Room: ~24 characters.
debug-intv-object-behind = 背景の後ろ
# Context: Intellivision debugger, object page, note on an object drawn with left and right swapped. Room: ~24 characters.
debug-intv-mirror-x = 左右反転
# Context: Intellivision debugger, object page, note on an object drawn upside down. Room: ~24 characters.
debug-intv-mirror-y = 上下反転
# Context: Intellivision debugger, frame page: machine cycles and scan lines since the video chip asked for its interrupt. Room: a line.
debug-intv-position = サイクル { $cycle } / { $cycles } · 割り込み要求から { $line } ライン目
# Context: Intellivision debugger, frame page: what the processor can use now; $parts is a dash or a list of debug-intv-registers and debug-intv-graphics. Room: a line.
debug-intv-reach = プロセッサーがアクセスできるもの: { $parts }
# Context: Intellivision debugger, frame page: the registers of the video chip, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-registers = レジスター
# Context: Intellivision debugger, frame page: the graphics ROM and RAM, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-graphics = グラフィックメモリー
# Context: Intellivision debugger, frame page, legend of the frame bar: the times when the video chip stops the processor to read a row of cards. Room: ~32 characters.
debug-intv-row-requests = 行ごとのバス要求
# Context: Intellivision debugger, frame page: whether the program asked for a picture, whether the frame has one, and whether the interrupt request is on. Each value is Yes or No. Room: a line.
debug-intv-picture = 画面の要求: { $requested } · 画面の表示: { $picture } · 割り込み要求: { $interrupt }
# Context: Intellivision debugger, frame page: the video chip is not asking for the bus now. Room: a line.
debug-intv-bus-none = バス要求なし
# Context: Intellivision debugger, frame page: the video chip asks the processor for the bus; $cycles is what is left of the request and $granted is Yes or No. Room: a line.
debug-intv-bus = バス要求の残りサイクル: { $cycles } · 時間内の許可: { $granted }
# Context: Intellivision debugger, frame page: the row of cards drawn last, the row of the background table that is read next and the present entry of the colour stack, all counted from 0. Room: a line.
debug-intv-rows = 最後に描画した行: { $row } · テーブルの次の行: { $table } · カラースタックの位置: { $entry }
# Context: Intellivision debugger, frame page: how many rows of cards the picture moved down in this frame because the processor gave the bus too late. Room: a line.
debug-intv-late = バスの許可が遅れて画面が下がった行数: { $rows }
# Context: Intellivision debugger, frame page, heading over the background words of the row of cards drawn last. Room: ~32 characters.
debug-intv-words = 最後の行のワード
# Context: Intellivision debugger, tab with the AY-3-8914 sound chip. Room: ~16 characters.
debug-intv-sound = サウンド
# Context: Intellivision debugger, sound page, shown when there is no data yet. Room: a line.
debug-intv-sound-none = この時点ではサウンドチップを利用できません。
# Context: Intellivision debugger, sound page, heading for the main console sound chip. Room: ~28 characters.
debug-intv-sound-main = 本体 AY-3-8914
# Context: Intellivision debugger, sound page, input clock in Hz and combined channel sum. Room: a line.
debug-intv-sound-clock = クロック: { $clock } Hz · 合成値: { $mix }
# Context: Intellivision debugger, sound page, table column header for channels A, B, C. Room: ~12 characters.
debug-intv-sound-channel = チャンネル
# Context: Intellivision debugger, sound page, table column header for raw and effective tone period. Room: ~16 characters.
debug-intv-sound-period = 周期
# Context: Intellivision debugger, sound page, table column header for frequency and note name. Room: ~16 characters.
debug-intv-sound-pitch = 音高
# Context: Intellivision debugger, sound page, table column header for tone and noise mixer gates. Room: ~16 characters.
debug-intv-sound-gates = ゲート
# Context: Intellivision debugger, sound page, table column header for volume or envelope mode. Room: ~16 characters.
debug-intv-sound-level = レベル
# Context: Intellivision debugger, sound page, table column header for current DAC output. Room: ~12 characters.
debug-intv-sound-output = 出力
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave high. Room: ~12 characters.
debug-intv-sound-tone-high = トーン (高)
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave low. Room: ~12 characters.
debug-intv-sound-tone-low = トーン (低)
# Context: Intellivision debugger, sound page, noise mixer gate enabled. Room: ~12 characters.
debug-intv-sound-noise-gate = ノイズ
# Context: Intellivision debugger, sound page, channel using a fixed volume level (0 to 15) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-fixed = 固定 { $level } ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by the envelope at full scale and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env = エンベロープ ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by an attenuated envelope (divided by 2 or 4) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env-shift = エンベロープ ÷{ $divisor } ({ $raw })
# Context: Intellivision debugger, sound page, section heading for the noise generator. Room: ~20 characters.
debug-intv-sound-noise = ノイズ生成器
# Context: Intellivision debugger, sound page, noise generator raw period, effective period and LFSR hex value. Room: a line.
debug-intv-sound-noise-state = 周期: { $raw } (実効 { $period }) · LFSR: { $lfsr }
# Context: Intellivision debugger, sound page, section heading for the envelope generator. Room: ~20 characters.
debug-intv-sound-envelope = エンベロープ生成器
# Context: Intellivision debugger, sound page, envelope period, shape flags, current level and state. Room: a line.
debug-intv-sound-envelope-state = 周期: { $period } · 波形: { $shape } · レベル: { $level } · { $state }
# Context: Intellivision debugger, sound page, envelope generator is ascending. Room: ~12 characters.
debug-intv-sound-env-rising = 上昇
# Context: Intellivision debugger, sound page, envelope generator is descending. Room: ~12 characters.
debug-intv-sound-env-falling = 下降
# Context: Intellivision debugger, sound page, envelope generator is held. Room: ~12 characters.
debug-intv-sound-env-held = 保持
# Context: Intellivision debugger, sound page, section heading for the two controller I/O ports. Room: ~20 characters.
debug-intv-sound-ports = I/O ポート
# Context: Intellivision debugger, sound page, I/O port configured as input. Room: ~10 characters.
debug-intv-sound-port-in = 入力
# Context: Intellivision debugger, sound page, I/O port configured as output. Room: ~10 characters.
debug-intv-sound-port-out = 出力
# Context: Intellivision debugger, sound page, one I/O port line with port letter, bus address, direction and hex byte. Room: a line.
debug-intv-sound-port-row = ポート { $port } ({ $address }): { $direction } · { $value }
# Context: Intellivision debugger, sound page, section heading for raw registers in machine bus address order. Room: ~32 characters.
debug-intv-sound-registers = レジスター (バスアドレス順)
