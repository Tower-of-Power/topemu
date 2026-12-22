# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/dialogs.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the About dialog. Room: one line.
dialog-about-title = { -product-name } について
# Context: Default button that dismisses a message dialog. Room: ~10 characters.
dialog-ok = OK
# Context: Button that dismisses a dialog without acting. Room: ~10 characters.
dialog-cancel = キャンセル

## Launch-failure dialog for a file that is gone. Added in UX-A5.

# Context: Launch-failure dialog, primary button when the game's file is missing: opens a file picker to find where it is now. Room: ~20 characters.
dialog-locate-file = ファイルを探す…
# Context: Launch-failure dialog, secondary button when the game's file is missing: drops the entry from the library or Recently played. Room: ~24 characters.
dialog-remove-from-library = ライブラリから削除
# Context: Default button that closes a notice or error dialog. Room: ~10 characters.
dialog-done = 完了
# Context: Error dialogs, quiet line under the reason; $detail is the error as the program reports it, never translated. Room: a paragraph.
dialog-technical-detail = 技術的な詳細: { $detail }

## Shell dialogs. Migrated in UX-B1.

# Context: About dialog line under the version: what the product name means. "Tower of Power" is the nickname, kept in English inside the quotes. Room: a paragraph.
dialog-about-name = { -product-name } は Tower of Power Emulator の略です。Mega Drive、Mega CD、32X を積み重ねた姿の愛称「Tower of Power」に由来します。
# Context: Title of the dialog shown while a companion disc is prepared before a game starts. Room: one line.
dialog-preparing-companion-disc = 組み合わせるディスクを準備中
# Context: Title of the dialog shown while an MD+ music pack is prepared. MD+ is a product name. Room: one line.
dialog-preparing-mdplus = MD+ 音楽を準備中
# Context: Button of the preparing dialogs: stops the launch and keeps the current game. Room: ~16 characters.
dialog-cancel-launch = 起動を中止
# Context: Title of the dialog that links two Game Gears. Room: one line.
dialog-link-game-gears-title = Game Gear を 2 台接続
# Context: Line of the link dialog; $title is the first Game Gear's game. Room: one line.
dialog-link-game-gears-first = Game Gear A · { $title }
# Context: Line of the link dialog under the first game. Room: one line.
dialog-link-game-gears-choose = Game Gear B のカートリッジを選んでください。
# Context: Link dialog button: the second Game Gear plays the same cartridge. Room: ~24 characters.
dialog-link-game-gears-same = 同じカートリッジを使う
# Context: Link dialog button: opens a file picker for the second cartridge. Room: ~24 characters.
dialog-link-game-gears-other = カートリッジを選ぶ…
# Context: Title of the MD+ consent dialog; $game is the game's title. MD+ is a product name. Room: one line.
dialog-mdplus-title = { $game } を MD+ 音楽で遊びますか？
# Context: Body of the MD+ consent dialog; $cue is the music pack's file name. MegaSD is a product name; Game settings → Cartridge names the settings page. Room: a paragraph.
dialog-mdplus-body = ゲームと同じ場所に { $cue } があります。その曲はエミュレートされた MegaSD カートリッジで再生されます。あとから「ゲームの設定 → カートリッジ」で変更できます。
# Context: MD+ consent dialog, primary button. Room: ~24 characters.
dialog-mdplus-yes = MD+ 音楽で遊ぶ
# Context: MD+ consent dialog, secondary button: plays the game without the pack. Room: ~16 characters.
dialog-mdplus-no = 使わずに遊ぶ
# Context: MD+ consent dialog button: opens a picker for another pack. Room: ~24 characters.
dialog-mdplus-choose = 別のパックを選ぶ…
# Context: Title of the dialog asking which console a disc belongs to; $title is the disc's title. Room: one line.
dialog-choose-system-title = { $title } のシステムを選択

# Context: Title of the dialog asking which bank layout an unlisted raw Atari Lynx .lyx file uses; $title is the game's title. Room: one line.
dialog-lynx-geometry-title = { $title } のカートリッジ構成を選択
# Context: Body of the Atari Lynx raw geometry dialog; $bytes is the file size in bytes as plain digits. Room: two lines.
dialog-lynx-geometry-body = この { $bytes } バイトの生 .lyx イメージは複数のカートリッジ構成に一致します。起動する構成を選んでください。

## Hosted libretro core picker dialog (E3.8-2).

# Context: Title of the modal dialog asking which libretro core to launch a ROM with; $title is the ROM title. Room: one line.
dialog-libretro-picker-title = { $title } に使う libretro コアを選択
# Context: Subtitle under the picker title when the file has an extension; $extension is without leading dot (e.g. "nes"). Room: one line.
dialog-libretro-picker-subtitle = この .{ $extension } ファイルを開く libretro コアを選んでください。
# Context: Subtitle under the picker title when the file has no extension. Room: one line.
dialog-libretro-picker-subtitle-generic = このファイルを開く libretro コアを選んでください。
# Context: Empty state in the core picker when no installed core matches the file. Room: two lines.
dialog-libretro-picker-empty = 一致する libretro コアが見つかりません。「コアを参照…」からコアファイルを選んでください。
# Context: Checkbox in the core picker to save the selected core as default for this extension; $extension is without leading dot. Room: one line.
dialog-libretro-picker-remember = .{ $extension } ファイルでこのコアを記憶する
# Context: Secondary button in the core picker that opens a file dialog for a core binary. Room: ~20 characters.
dialog-libretro-picker-browse = コアを参照…
# Context: Primary button in the core picker that starts the ROM with the chosen core. Room: ~12 characters.
dialog-libretro-picker-launch = 起動

## NES / Famicom board ambiguity dialog (#690).

# Context: Title of the dialog asking which board wiring an ambiguous legacy iNES 1.0 cartridge uses; $title is the game's title. Room: one line.
dialog-nes-board-title = { $title } のカートリッジ基板を選択
# Context: Body of the NES / Famicom board ambiguity dialog; $reason explains why the header is ambiguous. Room: two lines.
dialog-nes-board-body = この旧形式のカートリッジイメージは複数の基板配線に一致します（{ $reason }）。起動する基板を選んでください。
# Context: Title of the dialog asking which cartridge board an Atari 7800 image uses; $title is the game's title. Room: one line.
dialog-a7800-board-title = { $title } のカートリッジ基板を選択
# Context: Body of the Atari 7800 board dialog for a file that does not say which board it uses; $size is the file's size as a plain number. Room: two lines.
dialog-a7800-board-body = この { $size } KiB のファイルには基板の情報がありません。ゲームを起動する基板を選んでください。選択はこのゲームに保存されます。
# Context: Body of the Atari 7800 board dialog when the file's header and the cartridge database name different boards. Room: two lines.
dialog-a7800-board-conflict-body = ファイルのヘッダーとカートリッジデータベースで、このゲームの基板が一致しません。使う方を選んでください。選択はこのゲームに保存されます。
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-header = ファイルのヘッダーに従う
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-catalogue = カートリッジデータベースに従う
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear = フラット ROM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-ram16 = フラット ROM + 16 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame = SuperGame バンク
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram16 = SuperGame + 16 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram32 = SuperGame + 32 KiB RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-exrom = SuperGame + 追加 ROM バンク
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-bankset = バンクセット（フラット ROM）
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-bankset = バンクセット SuperGame
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-activision = Activision バンク
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-absolute = Absolute バンク

## PC Engine card file order dialog (#542).

# Context: Title of the dialog asking which way round a PC Engine game file was copied; $title is the game's title. Room: one line.
dialog-pce-order-title = { $title } のファイルの並びはどちらですか？
# Context: Body of that dialog, in plain words for a player. Room: four lines.
dialog-pce-order-body = このゲームファイルは 2 通りの方法でカードから吸い出された可能性があり、ファイルからは判別できません。どちらかを選んで起動してください。黒い画面や乱れた表示になる場合は、ゲーム設定の「ファイルの並び」を変更してください。
# Context: Primary button of that dialog, the usual file order. Room: ~28 characters.
dialog-pce-order-standard = 標準（ほとんど）
# Context: Second button of that dialog, the flipped file order. Room: ~36 characters.
dialog-pce-order-flipped = 反転（一部の北米版）

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Title of the dialog asking which kind of Atari 5200 cartridge a file is; $title is the game's title. Room: one line.
dialog-a5200-type-title = { $title } のカートリッジの種類を選んでください
# Context: Body of the Atari 5200 cartridge type dialog. Room: three lines.
dialog-a5200-type-body = このファイルは 2 種類のカートリッジに当てはまります。ゲームが起動しない、または表示がおかしい場合は、ゲームの設定で種類を変えてください。
# Context: Atari 5200 cartridge type; $size is in KB. Room: ~32 characters.
dialog-a5200-type-plain = { $size } KB
# Context: Atari 5200 cartridge type: a board with one memory chip; $size is in KB. Room: ~32 characters.
dialog-a5200-type-one-chip = { $size } KB（チップ 1 個）
# Context: Atari 5200 cartridge type: a board with two memory chips; $size is in KB. Room: ~32 characters.
dialog-a5200-type-two-chip = { $size } KB（チップ 2 個）
# Context: Atari 5200 cartridge type made for the game Bounty Bob (a game name, not translated). Room: ~32 characters.
dialog-a5200-type-bounty-bob = Bounty Bob
# Context: The second arrangement of the Bounty Bob cartridge type. Room: ~32 characters.
dialog-a5200-type-bounty-bob-alt = Bounty Bob（別の並び）
# Context: Atari 5200 cartridge type for large modern cartridges; Super Cart is a product name, $size is in KB. Room: ~32 characters.
dialog-a5200-type-super-cart = Super Cart { $size } KB
