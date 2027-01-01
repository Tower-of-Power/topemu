# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/living_room.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Living-room home screen, heading of the game shelf. Room: ~20 characters at a large size.
living-room-library = ライブラリ
# Context: Living-room button hint: the controller button that starts the selected game. Room: ~8 characters.
living-room-hint-play = 遊ぶ
# Context: Living-room button hint: the controller button that goes back. Room: ~8 characters.
living-room-hint-back = 戻る

## Controller controls named by position (ADR-0024 §5.4). Screen readers and
## translated text use these, never a vendor's printed label.

# Context: Name of the bottom face button on any controller, read by screen readers and used in hints when the pad type is unknown. Room: ~16 characters.
pad-control-south = 下ボタン
# Context: Name of the right face button on any controller. Room: ~16 characters.
pad-control-east = 右ボタン
# Context: Name of the left face button on any controller. Room: ~16 characters.
pad-control-west = 左ボタン
# Context: Name of the top face button on any controller. Room: ~16 characters.
pad-control-north = 上ボタン
# Context: Name of the left shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-left-shoulder = L ボタン
# Context: Name of the right shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-right-shoulder = R ボタン
# Context: Name of the left analog trigger on a controller. Room: ~16 characters.
pad-control-left-trigger = 左トリガー
# Context: Name of the right analog trigger on a controller. Room: ~16 characters.
pad-control-right-trigger = 右トリガー
# Context: Name of the small left-centre button (Back, Select or View) on a controller. Room: ~16 characters.
pad-control-back = バックボタン
# Context: Name of the small right-centre button (Start, Menu or Options) on a controller. Room: ~16 characters.
pad-control-start = スタートボタン
# Context: Name of the central system button (Guide or Home) on a controller. Room: ~16 characters.
pad-control-guide = ガイドボタン
# Context: Name of the directional pad on a controller. Room: ~16 characters.
pad-control-dpad = 十字キー
# Context: Name of the left analog stick on a controller. Room: ~16 characters.
pad-control-left-stick = 左スティック
# Context: Name of the right analog stick on a controller. Room: ~16 characters.
pad-control-right-stick = 右スティック

## Living-room screens (UX-D2). Read from a sofa: short words, large type.

# Context: Product name at the top-left of every living-room screen. Keep the brand as is. Room: ~12 characters.
living-room-wordmark = TopEmu
# Context: Living-room top bar, the name of the start screen. Room: ~16 characters.
living-room-home = ホーム
# Context: Living-room Home when the library has no games. Room: ~120 characters over three lines.
living-room-empty = ゲームがまだありません。Start を押してメニューを開き、ゲームのフォルダーを追加してください。
# Context: Living-room Home, the caption under the focused shelf naming the shelf below it. $shelf is a shelf name such as "Mega Drive". Room: ~40 characters.
living-room-next-shelf = 次: { $shelf }
# Context: Living-room Home shelf of the games played last, with their latest save states. Room: ~24 characters.
living-room-shelf-continue = 続きから遊ぶ
# Context: Living-room Home shelf of the games added to the library last. Room: ~24 characters.
living-room-shelf-recent = 最近追加したゲーム
# Context: Living-room Home shelf of the games the player marked as favourites. Room: ~24 characters.
living-room-shelf-favourites = お気に入り
# Context: Living-room badge under a game's title when the player marked it as a favourite. Room: ~16 characters.
living-room-favourite-badge = お気に入り
# Context: Living-room game page status while the game starts. Room: ~16 characters.
living-room-starting = 起動中…
# Context: Living-room game page status while the game waits for a file that a cloud service downloads; $file is the file's name, never translated. Room: one line.
living-room-downloading = { $file } をクラウドからダウンロード中…

# Context: Living-room button hint: the controller button that opens the selected game's page. Room: ~10 characters.
living-room-hint-open = 開く
# Context: Living-room button hint: the controller button that activates the selected item. Room: ~10 characters.
living-room-hint-select = 決定
# Context: Living-room button hint: the shoulder buttons that jump between console shelves. Room: ~10 characters.
living-room-hint-consoles = 本体
# Context: Living-room button hint: the controller button that opens search. Room: ~10 characters.
living-room-hint-search = 検索
# Context: Living-room button hint: the controller button that opens the menu. Room: ~10 characters.
living-room-hint-menu = メニュー
# Context: Living-room button hint in the picture viewer: the D-pad moves to the previous or next picture. Room: ~10 characters.
living-room-hint-browse = めくる

# Context: Living-room game page button: start the game from its latest save state. Room: ~14 characters.
living-room-action-continue = 続きから
# Context: Living-room game page button: start the game from the beginning. Room: ~14 characters.
living-room-action-play = 遊ぶ
# Context: Living-room game page button: mark the game as a favourite. Room: ~24 characters.
living-room-action-favourite = お気に入りに追加
# Context: Living-room game page button: unmark the game as a favourite. Room: ~24 characters.
living-room-action-unfavourite = お気に入りから削除
# Context: Living-room game page button: set up the controllers for this game. Room: ~14 characters.
living-room-action-controllers = コントローラー
# Context: Living-room game page section of the game's save states. Room: ~16 characters.
living-room-section-states = ステートセーブ
# Context: Living-room game page section of the game's music tracks. Room: ~16 characters.
living-room-section-soundtrack = サウンドトラック
# Context: Living-room game page section of the game's box art and screenshots. Room: ~16 characters.
living-room-section-pictures = 画像
# Context: Living-room game page section of the running game's cheats. Room: ~16 characters.
living-room-section-cheats = チート
# Context: Living-room save state tile. $number is the slot number, 1 to 10. Room: ~10 characters.
living-room-slot = スロット { $number }
# Context: Living-room soundtrack tile of a track with no name. $number counts from 1. Room: ~12 characters.
living-room-track = トラック { $number }
# Context: Living-room soundtrack tile state of the track playing now. Room: ~10 characters.
living-room-track-playing = 再生中
# Context: Living-room soundtrack tile state of the selected track while paused. Room: ~10 characters.
living-room-track-paused = 一時停止
# Context: Living-room cheat tile state: the cheat is on. Room: ~6 characters.
living-room-cheat-on = オン
# Context: Living-room cheat tile state: the cheat is off. Room: ~6 characters.
living-room-cheat-off = オフ
# Context: Living-room picture viewer, which picture of how many. Room: ~12 characters.
living-room-picture-position = { $index } / { $count }

# Context: Living-room list answer that leaves the screen without choosing. Room: ~24 characters.
living-room-back = 戻る
# Context: Living-room first run, title of the language screen. Room: ~30 characters.
living-room-first-run-language-title = 言語を選んでください
# Context: Living-room first run, the language screen's explanation. Room: ~120 characters.
living-room-first-run-language-message = あとから「設定」で変更できます。
# Context: Living-room first run, title of the screen that asks for the games folder. Room: ~30 characters.
living-room-first-run-folders-title = ゲームはどこにありますか？
# Context: Living-room first run, the folders screen's explanation. Room: ~160 characters.
living-room-first-run-folders-message = ゲームファイルのあるフォルダーを選んでください。TopEmu はそこで見つけたゲームをすべて表示し、ファイルを変更することはありません。
# Context: Living-room first run answer that opens the folder browser. Room: ~30 characters.
living-room-first-run-choose-folder = フォルダーを選ぶ
# Context: Living-room first run answer that skips choosing a folder. Room: ~30 characters.
living-room-first-run-skip = 今はスキップ
# Context: Living-room first run, title of the controllers screen. Room: ~30 characters.
living-room-first-run-pads-title = コントローラーの準備ができました
# Context: Living-room first run, the controllers screen's explanation. Room: ~160 characters.
living-room-first-run-pads-message = ライブラリの操作に使います。ボタンはあとから各ゲームの「コントローラー」ボタンで変更できます。
# Context: Living-room first run answer that ends the first run and shows Home. Room: ~30 characters.
living-room-first-run-done = 遊び始める
# Context: Living-room title when a game needs a BIOS file that is missing. Room: ~40 characters.
living-room-bios-title = BIOS ファイルがありません
# Context: Living-room missing BIOS explanation. $system is a console name; $detail is a sentence that names the BIOS file and its SHA-1 hash. Room: ~240 characters.
living-room-bios-message = { $system } には BIOS ファイルが必要です。{ $detail } それがあるフォルダーを選んでください。
# Context: Living-room missing BIOS answer that opens the folder browser. Room: ~30 characters.
living-room-bios-choose = BIOS フォルダーを選ぶ
# Context: Living-room title when the player must choose which disc or file to start. Room: ~40 characters.
living-room-media-title = 起動するものを選択
# Context: Living-room title when a game could not start. Room: ~40 characters.
living-room-launch-error-title = ゲームを起動できませんでした
# Context: Living-room answer that tries to start the game again. Room: ~30 characters.
living-room-retry = 再試行
# Context: Living-room answer that opens the folder browser to pick a different game file. Room: ~30 characters.
living-room-choose-file = 別のファイルを選ぶ
# Context: Living-room title when Continue started the game but could not load its save state. Room: ~40 characters.
living-room-continue-failed-title = セーブを読み込めませんでした
# Context: Living-room answer that starts the game from the beginning instead. Room: ~30 characters.
living-room-play-from-start = 最初から遊ぶ

# Context: Living-room folder browser title when choosing a folder of games. Room: ~30 characters.
living-room-folders-title-library = ゲームフォルダーを選ぶ
# Context: Living-room folder browser title when choosing the BIOS folder. Room: ~30 characters.
living-room-folders-title-bios = BIOS フォルダーを選ぶ
# Context: Living-room folder browser title when choosing one game file. Room: ~30 characters.
living-room-folders-title-file = ゲームファイルを選ぶ
# Context: Living-room folder browser, the message at the starting places (home folder, drives). Room: ~80 characters.
living-room-folders-places = ここから始める場所を選んでください。
# Context: Living-room folder browser when there is no place to start from. Room: ~80 characters.
living-room-folders-none = 利用できるフォルダーがありません。
# Context: Living-room folder browser when the folder shown holds nothing to choose. Room: ~80 characters.
living-room-folders-empty = このフォルダーには選べるものがありません。
# Context: Living-room folder browser row that chooses the folder shown. Room: ~30 characters.
living-room-folders-use = このフォルダーを使う
# Context: Living-room folder browser row that shows the parent folder. Room: ~30 characters.
living-room-folders-up = 1 つ上へ
# Context: Living-room folder browser, what a screen reader adds to a folder row. Room: ~12 characters.
living-room-folders-folder = フォルダー
# Context: Living-room folder browser, what a screen reader adds to a file row. Room: ~12 characters.
living-room-folders-file = ファイル

## The quick menu over a running game (UX-D3, ADR-0024 §6).

# Context: Living-room button hint on Home and a game page while a game runs in the background: Guide returns to it. Room: ~16 characters.
living-room-hint-return = ゲームに戻る
# Context: Living-room button hint: the D-pad moves between items. Room: ~10 characters.
living-room-hint-move = 移動
# Context: Living-room quick menu button hint: closes the menu and plays on. Room: ~10 characters.
living-room-hint-resume = 再開
# Context: Living-room save states button hint: the button that saves into the selected slot. Room: ~10 characters.
living-room-hint-save = セーブ
# Context: Living-room save states button hint: the button that loads the selected slot and plays. Room: ~10 characters.
living-room-hint-load = ロード
# Context: Living-room button hint in the quick menu's display options and in Settings: the buttons that change the selected option or step a setting to its next value. Room: ~10 characters.
living-room-hint-change = 変更
# Context: Living-room game page button while the game runs in the background: bring it back in front. Room: ~14 characters.
living-room-action-resume = 再開
# Context: Living-room quick menu action: close the menu and play on. Room: ~24 characters.
living-room-quick-resume = 再開
# Context: Living-room quick menu action: save the game's state into the selected slot. Room: ~24 characters.
living-room-quick-save-state = ステートセーブ
# Context: Living-room quick menu action: load the selected slot's state and play. Room: ~24 characters.
living-room-quick-load-state = ステートロード
# Context: Living-room quick menu action: open every save slot with its picture. Room: ~24 characters.
living-room-quick-states = すべてのステートセーブ
# Context: Living-room quick menu action: step the game back one moment. Room: ~24 characters.
living-room-quick-rewind = 巻き戻し
# Context: Living-room quick menu action: restart the game, like the console's reset button. Room: ~24 characters.
living-room-quick-reset = リセット
# Context: Living-room quick menu action: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
living-room-quick-console-panel = 本体のスイッチ
# Context: Living-room quick menu action and panel title: which controller each player uses. Room: ~24 characters.
living-room-quick-controllers = コントローラー
# Context: Living-room quick menu action and panel title: picture options that change while playing. Room: ~24 characters.
living-room-quick-display = 画面
# Context: Living-room quick menu action: open the full settings over the paused game. Room: ~24 characters.
living-room-quick-settings = 設定
# Context: Living-room quick menu action: leave the game paused in the background and show Home. Room: ~24 characters.
living-room-quick-back-home = ホームに戻る
# Context: Living-room quick menu action and confirmation answer: end the game. Room: ~24 characters.
living-room-quick-quit = ゲームを終了
# Context: Living-room quick menu subtitle while the game is still pausing; nothing can be chosen yet. Room: ~40 characters.
living-room-quick-pausing = 一時停止中…
# Context: Living-room quick menu subtitle. $facts is the console, year and region line, possibly empty. Room: ~60 characters.
living-room-quick-paused = 一時停止中 · { $facts }
# Context: Living-room quick menu subtitle when the game has no console, year or region line. Room: ~20 characters.
living-room-quick-paused-plain = 一時停止中
# Context: Living-room quick menu, label above the running game's name. Room: ~20 characters.
living-room-quick-now-playing = プレイ中
# Context: Living-room quick menu: a save waits until the game runs again to be written. $number is the slot number. Room: ~60 characters.
living-room-quick-save-queued = ゲーム再開時にスロット { $number } へ保存します
# Context: Living-room save state tile: its save waits until the game runs again. Room: ~24 characters.
living-room-quick-save-queued-short = 再開時に保存
# Context: Living-room save state tile of a slot that holds a state with no known save time. Room: ~16 characters.
living-room-quick-slot-saved = 保存済み
# Context: Living-room save state tile of a slot with no state. Room: ~16 characters.
living-room-quick-slot-empty = 空き
# Context: Living-room Controllers panel when the running game has no player rows to change. Room: ~120 characters.
living-room-quick-controllers-none = このゲームにはここで設定できるコントローラーがありません。操作は「設定」で変更してください。
# Context: Living-room Controllers panel button: give this player the controller that presses it. Room: ~24 characters.
living-room-quick-use-controller = このコントローラーを使う
# Context: Living-room Controllers panel button: exchange controllers with another player. $player is that player's name, such as "Player 2". Room: ~24 characters.
living-room-quick-swap = { $player } と交換
# Context: Living-room Display panel option: scale the picture by whole multiples only. Room: ~30 characters.
living-room-quick-integer-scaling = 整数倍拡大
# Context: Living-room Display panel option: the picture effect, such as scanlines. Room: ~30 characters.
living-room-quick-shader = シェーダー
# Context: Living-room Display panel value of an option that is on. Room: ~8 characters.
living-room-quick-value-on = オン
# Context: Living-room Display panel value of an option that is off, and the shader preset Off. Room: ~8 characters.
living-room-quick-value-off = オフ
# Context: Living-room question before ending a game. $title is the game's name. Room: ~40 characters.
living-room-quick-quit-title = { $title } を終了しますか？
# Context: Living-room question before ending a game, its explanation. Room: ~120 characters.
living-room-quick-quit-message = 最後にセーブしてからの進行状況は失われます。
# Context: Living-room answer that keeps the game running instead of quitting. Room: ~24 characters.
living-room-quick-keep-playing = 遊び続ける

## Home menu (UX-D5): Start on any living-room screen.

# Context: Living-room top bar, the name of the menu the Start button opens. Room: ~16 characters.
living-room-menu = メニュー
# Context: Living-room Home menu answer that leaves the living room for the desktop interface. Room: ~30 characters.
living-room-menu-desktop = デスクトップに切り替え
# Context: Living-room Home menu answer that brings the game running in the background back. Room: ~30 characters.
living-room-menu-return = ゲームに戻る
# Context: Living-room Home menu answer that quits the application. Keep the brand as is. Room: ~30 characters.
living-room-menu-quit = TopEmu を終了
# Context: Living-room Home menu answer that opens the living room's Settings screen. Room: ~30 characters.
living-room-menu-settings = 設定

## Settings, Controllers and Search (UX-D4): the settings tree, player
## controls and an on-screen keyboard, driven by a pad.

# Context: Living-room button hint: the D-pad steps the focused setting left or right. Room: ~10 characters.
living-room-hint-adjust = 調整
# Context: Living-room button hint: the shoulder buttons show the next tab of settings. Room: ~10 characters.
living-room-hint-tabs = タブ
# Context: Living-room button hint: Guide cancels the wait for a button press. Room: ~10 characters.
living-room-hint-cancel = キャンセル
# Context: Living-room button hint: Guide leaves the controller test. Room: ~12 characters.
living-room-hint-stop-test = テスト終了
# Context: Living-room button hint: the shoulder buttons show the next player's buttons. Room: ~10 characters.
living-room-hint-player = 次のプレイヤー
# Context: Living-room button hint: the shoulder buttons move between player cards. Room: ~10 characters.
living-room-hint-players = プレイヤー
# Context: Living-room button hint: the button that types the focused key of the on-screen keyboard. Room: ~10 characters.
living-room-hint-type = 入力
# Context: Living-room button hint: the button that deletes the last character typed. Room: ~10 characters.
living-room-hint-delete = 削除
# Context: Living-room button hint: the button that types a space. Room: ~10 characters.
living-room-hint-space = スペース
# Context: Living-room button hint: the triggers jump to the games of the next or previous letter. Room: ~12 characters.
living-room-hint-letter = 頭文字へ移動

# Context: Living-room Settings screen title. Room: ~20 characters.
living-room-settings-title = 設定
# Context: Living-room Settings, the value of a setting that is on. Room: ~8 characters.
living-room-settings-on = オン
# Context: Living-room Settings, the value of a setting that is off. Room: ~8 characters.
living-room-settings-off = オフ
# Context: Living-room Settings, a value in percent, such as a volume or an interface scale. Room: ~8 characters.
living-room-settings-percent = { $percent }%
# Context: Living-room Settings, a duration in milliseconds, such as the audio latency. Room: ~10 characters.
living-room-settings-milliseconds = { $milliseconds } ms
# Context: Living-room Settings page: the game folders and pictures. Room: ~20 characters.
living-room-settings-page-library = ライブラリ
# Context: Living-room Settings page: volume and audio output. Room: ~20 characters.
living-room-settings-page-audio = 音声
# Context: Living-room Settings page: video output. Room: ~20 characters.
living-room-settings-page-video = 映像
# Context: Living-room Settings page: interface size, TV margins, motion and language. Room: ~20 characters.
living-room-settings-page-display = 表示
# Context: Living-room Settings, motion value: follow the operating system's reduce-motion setting. Room: ~20 characters.
living-room-settings-motion-os = システムに従う
# Context: Living-room Settings, motion value: all animations. Room: ~20 characters.
living-room-settings-motion-full = すべて
# Context: Living-room Settings, motion value: fewer animations. Room: ~20 characters.
living-room-settings-motion-reduced = 控えめ
# Context: Living-room Settings row that adds a games folder with the controller folder browser. Room: ~30 characters.
living-room-settings-add-folder = ゲームフォルダーを追加
# Context: Living-room Settings help line for adding a games folder. Room: ~90 characters.
living-room-settings-add-folder-help = コントローラーでゲームのフォルダーを選びます。そのゲームがライブラリに加わります。
# Context: Living-room Settings row that scans the games folders again. Room: ~30 characters.
living-room-settings-rescan = フォルダーを再スキャン
# Context: Living-room Settings, the value shown while the folders are being scanned. Room: ~16 characters.
living-room-settings-scanning = スキャン中…
# Context: Living-room Settings help line for scanning the folders again. Room: ~90 characters.
living-room-settings-rescan-help = フォルダーに追加・削除されたゲームを探します。
# Context: Living-room Settings row: download box art and screenshots from the internet. Room: ~30 characters.
living-room-settings-pictures = 画像をダウンロード
# Context: Living-room Settings help line for downloading pictures. Room: ~90 characters.
living-room-settings-pictures-help = ゲームのパッケージ画像、スクリーンショット、背景をこのコンピューターに保存します。
# Context: Living-room Settings row: look games up in the online games database. Room: ~30 characters.
living-room-settings-online = オンラインのゲーム情報
# Context: Living-room Settings help line for the online games database. Room: ~90 characters.
living-room-settings-online-help = ゲームの名前、発売年、画像をオンラインで調べます。
# Context: Living-room Settings, a folder row's value after the first press: the next press removes it. Room: ~24 characters.
living-room-settings-remove-again = もう一度押すと削除
# Context: Living-room Settings help line for a games folder row. Room: ~90 characters.
living-room-settings-folder-help = 2 回押すと、このフォルダーをライブラリから削除します。ファイルはそのまま残ります。
# Context: Living-room Settings row: the volume of everything TopEmu plays. Room: ~30 characters.
living-room-settings-volume = 音量
# Context: Living-room Settings help line for the volume. Room: ~90 characters.
living-room-settings-volume-help = 左右で音量を下げたり上げたりします。
# Context: Living-room Settings row: silence all sound. Room: ~30 characters.
living-room-settings-mute = ミュート
# Context: Living-room Settings help line for mute. Room: ~90 characters.
living-room-settings-mute-help = すべてのゲームとインターフェースの音を消します。
# Context: Living-room Settings row: the speakers or headphones sound plays on. Room: ~30 characters.
living-room-settings-device = オーディオ出力
# Context: Living-room Settings, audio output value: the operating system's default device. Room: ~24 characters.
living-room-settings-device-default = システムの既定
# Context: Living-room Settings help line for the audio output. Room: ~90 characters.
living-room-settings-device-help = 音を出す場所です。すぐに切り替わります。
# Context: Living-room Settings row: how far ahead sound is prepared. Room: ~30 characters.
living-room-settings-latency = オーディオ遅延
# Context: Living-room Settings, audio latency value: chosen automatically. Room: ~16 characters.
living-room-settings-latency-auto = 自動
# Context: Living-room Settings help line for the audio latency. Room: ~90 characters.
living-room-settings-latency-help = 低いほど反応が速くなります。音が途切れる場合は上げてください。
# Context: Living-room Settings row: wait for the display before showing each frame. Room: ~30 characters.
living-room-settings-vsync = 垂直同期
# Context: Living-room Settings help line for vertical sync. Room: ~90 characters.
living-room-settings-vsync-help = 画面のちらつき（ティアリング）を防ぎます。ゲームの反応が遅いと感じる場合だけオフにしてください。
# Context: Living-room Settings row: how large text and buttons are. Room: ~30 characters.
living-room-settings-scale = UI の大きさ
# Context: Living-room Settings help line for the interface size. Room: ~90 characters.
living-room-settings-scale-help = この画面の文字とボタンを大きく、または小さくします。
# Context: Living-room Settings row: the empty margin kept around the edges of the TV. Room: ~30 characters.
living-room-settings-safe-area = TV の余白
# Context: Living-room Settings help line for the TV margins. Room: ~90 characters.
living-room-settings-safe-area-help = TV で画面の端が切れる場合は上げてください。
# Context: Living-room Settings row: how much the interface animates. Room: ~30 characters.
living-room-settings-motion = 動き
# Context: Living-room Settings help line for motion. Room: ~90 characters.
living-room-settings-motion-help = 「控えめ」では UI が静止し、タイルの拡大や棚のスライドがなくなります。
# Context: Living-room Settings row: the language of the interface. Room: ~30 characters.
living-room-settings-language = 言語
# Context: Living-room Settings help line for the language. Room: ~90 characters.
living-room-settings-language-help = UI の言語をすぐに切り替えます。
# Context: Living-room Settings row that opens the controllers screen of a console. Room: ~30 characters.
living-room-settings-controllers = コントローラーとボタン
# Context: Living-room Settings help line for the controllers row; $system is a console name. Room: ~90 characters.
living-room-settings-controllers-help = { $system } で誰がどのコントローラーで遊ぶかを選び、ボタンを設定します。
# Context: Living-room Settings help line for a setting that cannot change now; $help is the setting's own help. Room: ~90 characters.
living-room-settings-locked = ロック中: { $help }
# Context: Living-room Settings, a page with nothing to set. Room: ~90 characters.
living-room-settings-empty = ここで設定する項目はありません。

# Context: Living-room Controllers screen title; $system is a console name. Room: ~40 characters.
living-room-controllers-title = コントローラー · { $system }
# Context: Living-room Controllers row: give this player the controller of the next button pressed. Room: ~30 characters.
living-room-controllers-assign = 押して割り当て
# Context: Living-room Controllers help for assigning by press; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-assign-help = { $player } が使うコントローラーのボタンを押してください。
# Context: Living-room Controllers, full-screen prompt while waiting to assign a controller; $player is "Player 1" and so on. Room: ~60 characters.
living-room-controllers-assign-prompt = { $player } のコントローラーのボタンを押してください
# Context: Living-room Controllers row: exchange controllers with another player; $player is "Player 2" and so on. Room: ~30 characters.
living-room-controllers-swap = { $player } と交換
# Context: Living-room Controllers help for swapping players; $player is "Player 2" and so on. Room: ~90 characters.
living-room-controllers-swap-help = このプレイヤーと { $player } でコントローラーを交換します。
# Context: Living-room Controllers row: set every button one by one. Room: ~30 characters.
living-room-controllers-guided = すべてのボタンを設定
# Context: Living-room Controllers help for setting up all buttons. Room: ~90 characters.
living-room-controllers-guided-help = 指示に従って各ボタンを押してください。ガイドで中止します。設定済みのボタンはそのまま残ります。
# Context: Living-room Controllers, under the prompt during "Set up all buttons": which button of how many. Room: ~60 characters.
living-room-controllers-guided-progress = ボタン { $step } / { $steps }。ガイドで中止します。設定済みのボタンはそのまま残ります。
# Context: Living-room Controllers row: light up the buttons each press drives. Room: ~30 characters.
living-room-controllers-test = ボタンをテスト
# Context: Living-room Controllers help for testing buttons. Room: ~90 characters.
living-room-controllers-test-help = ボタンを押すと働きを確認できます。ガイドでテストを終了します。
# Context: Living-room Controllers row: return a player's buttons to the defaults. Room: ~30 characters.
living-room-controllers-reset = 既定に戻す
# Context: Living-room Controllers help for the reset; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-reset-help = { $player } のボタンを既定に戻します。
# Context: Living-room Controllers help for a button row. Room: ~90 characters.
living-room-controllers-binding-help = 選んでから、割り当てたいボタンを押してください。
# Context: Living-room Controllers, full-screen prompt while waiting for a button; $action is the console's button, such as "Start"; $player is "Player 1". Room: ~60 characters.
living-room-controllers-press = { $player } の { $action } に使うボタンを押してください
# Context: Living-room Controllers, under the prompt: how to cancel. Room: ~60 characters.
living-room-controllers-cancel-help = ガイドを押すとキャンセルします。
# Context: Living-room Controllers, the note after a wait was cancelled. Room: ~60 characters.
living-room-controllers-cancelled = キャンセルしました。何も変更していません。
# Context: Living-room Controllers, a button row's value while it waits for a press. Room: ~20 characters.
living-room-controllers-waiting = 待機中…
# Context: Living-room Controllers, conflict answer: the other button takes this one's old control. Room: ~30 characters.
living-room-controllers-conflict-swap = 2 つのボタンを入れ替える
# Context: Living-room Controllers, conflict answer: one control presses both buttons. Room: ~30 characters.
living-room-controllers-conflict-keep = 両方残す
# Context: Living-room Controllers when the console has no player ports. Room: ~90 characters.
living-room-controllers-empty = この本体には設定できるコントローラーがありません。

# Context: Living-room Search screen title. Room: ~20 characters.
living-room-search-title = 検索
# Context: Living-room Search, the query box before anything is typed. Room: ~30 characters.
living-room-search-placeholder = ゲーム名を入力
# Context: Living-room Search, on-screen keyboard key that types a space. Room: ~10 characters.
living-room-search-space = スペース
# Context: Living-room Search, on-screen keyboard key that deletes the last character. Room: ~8 characters.
living-room-search-delete = 削除
# Context: Living-room Search, on-screen keyboard key that empties the query. Room: ~8 characters.
living-room-search-clear = クリア
# Context: Living-room Search, on-screen keyboard key that moves to the results. Room: ~8 characters.
living-room-search-done = 完了
# Context: Living-room Search, how many games match. Room: ~24 characters.
living-room-search-count =
    { $count ->
        [0] ゲームなし
       *[other] { $count } 本
    }
# Context: Living-room Search, what a screen reader adds to each key: the query so far and how many games match. Room: ~90 characters.
living-room-search-key-help = 検索: { $query }。{ $count }。
# Context: Living-room Search when no game matches. Room: ~90 characters.
living-room-search-empty = 入力した文字を含むゲーム名はありません。1 文字消すか、別の言葉をお試しください。

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Living-room quick menu action, Atari 5200 only: shows the on-screen keypad. Room: ~24 characters.
living-room-quick-keypad = テンキー
