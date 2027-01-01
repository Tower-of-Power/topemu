# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/settings.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Footer row, under every page.

# Context: Settings footer and first-run screen, label beside the language picker. Room: ~12 characters.
settings-language-label = 言語
    .tooltip = メニューとメッセージの言語です。「自動」はシステムの言語に従います。
# Context: Language picker entry that follows the system; $language is the name of the language it resolved to, in that language (for example "English"). Room: ~24 characters.
settings-language-auto = 自動（{ $language }）
# Context: Language picker, badge after a language whose translation is a preview (machine-assisted or incomplete). Room: ~10 characters.
settings-language-preview = プレビュー
# Context: Language picker tooltip line, added while a preview translation is chosen: what a preview translation is. Room: ~90 characters.
settings-language-preview-note = プレビュー版の翻訳は機械支援による下書きで、まだネイティブ話者の確認を受けていません。
# Context: Settings footer, primary button that closes the window. Changes are already applied. Room: ~10 characters.
settings-done = 完了

## Window title and scope chip. Migrated in UX-B1.

# Context: Settings window heading and accessible dialog name. Room: ~16 characters.
settings-title = 設定
# Context: Chip beside the Settings heading when the window edits emulator-wide settings. Room: ~10 characters.
settings-scope-global = 全体

## Controls tab: player cards (UX-A10). One card per console port.

# Context: Controls tab, heading of a player's card; $number is the console port, from 1. Room: ~12 characters.
controls-player-title = プレイヤー{ $number }
# Context: Controls tab, player card: a physical controller by the host's number, from 1. Room: ~16 characters.
controls-pad-controller = コントローラー{ $number }
# Context: Controls tab, player card: $controller is "Controller 2", $name the name the device reports. Room: ~48 characters.
controls-pad-named = { $controller } · { $name }
# Context: Controls tab, player card's controller line; $controller names the controller, $status is Connected or Disconnected. Room: ~64 characters.
controls-pad-line = { $controller } · { $status }
# Context: Controls tab, player card: the assigned controller is plugged in. Room: ~14 characters.
controls-pad-connected = 接続中
# Context: Controls tab, player card: the assigned controller is unplugged; also a warning chip. Room: ~14 characters.
controls-pad-disconnected = 未接続
# Context: Controls tab, player card when no binding row names a controller. Room: ~28 characters.
controls-pad-none = コントローラーが割り当てられていません
# Context: Controls tab, player card chip: the pad wears A B X Y letters with A at the bottom. Brand-neutral wording. Room: ~20 characters.
controls-pad-family-xbox = Xbox式の表記
# Context: Controls tab, player card chip: the pad wears cross, circle, square and triangle. Room: ~20 characters.
controls-pad-family-playstation = 記号の表記
# Context: Controls tab, player card chip: the pad wears letters with A on the right and B at the bottom. Room: ~20 characters.
controls-pad-family-switch = Switch式の表記
# Context: Controls tab, player card chip: unknown labels, so buttons are named by position. Room: ~20 characters.
controls-pad-family-generic = 位置による名前
# Context: Controls tab, player card button: the next controller button pressed plays for this player. Room: ~18 characters.
controls-assign = ボタンを押して割り当て
# Context: Controls tab, accessible name of the Assign by press button; $player is "Player 1". Not shown.
controls-assign-for = ボタンを押してコントローラーを{ $player }に割り当てます
# Context: Controls tab, live note while waiting for a controller press; $player is "Player 1". Room: one line.
controls-assign-listening = { $player }に使うコントローラーのボタンをどれか押してください。Escapeで取り消します。
# Context: Controls tab, note after Assign by press; $controller is "Controller 2", $player is "Player 1". Room: one line.
controls-assign-done = { $controller }は{ $player }として操作します。
# Context: Controls tab, note after Escape during Assign by press; $player is "Player 1". Room: one line.
controls-assign-cancelled = 取り消しました。{ $player }のコントローラーはそのままです。
# Context: Controls tab, note when the port has no controller rows to move; $player is "Player 1". Room: one line.
controls-assign-no-rows = { $player }にはまだコントローラーのボタンがありません。先に「すべてのボタンを設定」を使ってください。
# Context: Controls tab, player card button; $other is "Player 2". Room: ~22 characters.
controls-swap = { $other }と入れ替え
# Context: Controls tab, accessible name of the Swap button; $player and $other are "Player 1" and "Player 2". Not shown.
controls-swap-for = { $player }と{ $other }のコントローラーを入れ替えます
# Context: Controls tab, note after a swap; $first and $second are "Player 1" and "Player 2". Room: one line.
controls-swap-done = { $first }と{ $second }のコントローラーを入れ替えました。
# Context: Controls tab, note when one of the two players has no controller rows, so a swap changes nothing. Room: one line.
controls-swap-nothing = 入れ替えられません。両方のプレイヤーにコントローラーが必要です。
# Context: Controls tab, player card button that starts a step-by-step capture of every button. Room: ~22 characters.
controls-guided-start = すべてのボタンを設定
# Context: Controls tab, accessible name of Set up all buttons; $player is "Player 1". Not shown.
controls-guided-start-for = { $player }のすべてのボタンを設定
# Context: Controls tab, guided setup prompt; $step and $total count the steps, $action is the pad button ("Start"). Room: one line.
controls-guided-step = ステップ { $step }/{ $total }：{ $action }に使うキーかコントローラーのボタンを押してください。
# Context: Controls tab, guided setup button: return to the previous button. Room: ~10 characters.
controls-guided-back = 戻る
# Context: Controls tab, guided setup button: leave this button as it is. Room: ~10 characters.
controls-guided-skip = スキップ
# Context: Controls tab, guided setup button: stop the setup, keeping what was set. Room: ~10 characters.
controls-guided-cancel = キャンセル
# Context: Controls tab, note when the guided setup ends; $set and $skipped count buttons. Room: one line.
controls-guided-done = 設定が完了しました：設定 { $set }、スキップ { $skipped }。
# Context: Controls tab, note when the guided setup is cancelled. Room: one line.
controls-guided-cancelled = 設定を取り消しました。それまでに設定したボタンは残ります。
# Context: Controls tab, toggle button that lights the row of each key or button pressed. Room: ~16 characters.
controls-test-mode = テストモード
# Context: Controls tab, the same toggle while test mode is on. Room: ~16 characters.
controls-test-mode-stop = テストを終了
# Context: Controls tab, live note while test mode is on. Room: one line.
controls-test-mode-hint = キーかコントローラーのボタンを押すと、その行が光ります。Escapeで終了します。
# Context: Controls tab, live note when test mode ends. Room: one line.
controls-test-mode-off = テストモードはオフです。
# Context: Controls tab, player card chip while test mode sees a control of this player pressed. Room: ~10 characters.
controls-test-pressed = 押下中
# Context: Controls tab, appended to a binding row's accessible description in test mode. Not shown.
controls-row-pressed = 押されています。
# Context: Controls tab, label before the player card's peripheral picker. Room: ~12 characters.
controls-peripheral = 周辺機器
# Context: Controls tab, peripheral picker entry for the device chosen for the console port above. Room: ~24 characters.
controls-peripheral-port-device = ポート本来の機器
# Context: Controls tab, accessible name of the peripheral picker; $player is "Player 1". Not shown.
controls-peripheral-for = { $player }の周辺機器
# Context: Controls tab, heading of the How to use card; $device is the peripheral's name. Room: ~40 characters.
controls-howto-title = { $device }の使い方
# Context: Controls tab, How to use card: two ways to press an action; $first is a key, $second a controller button. Room: ~40 characters.
controls-howto-or = { $first }または{ $second }
# Context: Controls tab, How to use card: nothing presses this action. Room: ~12 characters.
controls-howto-unbound = 未割り当て
# Context: Controls tab, conflict card button: the other row takes the captured row's previous control. Room: ~10 characters.
controls-conflict-swap = 入れ替える
# Context: Controls tab, conflict card button: the control presses both rows. Room: ~12 characters.
controls-conflict-keep-both = 両方に残す
# Context: Controls tab, conflict card: $control was moved from $other to $row (row names such as "B on port 1"). Room: two lines.
controls-conflict-moved = { $control }は{ $row }を押すようになり、{ $other }は押さなくなりました。2つの行の操作を入れ替えますか、それとも{ $control }を両方に残しますか？
# Context: Controls tab, note after choosing Swap; $row and $other are row names such as "B on port 1". Room: one line.
controls-conflict-swapped = { $row }と{ $other }の操作を入れ替えました。
# Context: Controls tab, note after choosing Keep both; $control is a key or button, $row and $other row names. Room: one line.
controls-conflict-kept = { $control }は{ $row }と{ $other }の両方を押します。

## Global Audio page: output rows (UX-A9). A row with one possible choice is shown as plain text.

# Context: Audio settings page, small heading above the driver, device and latency rows. Room: ~16 characters.
settings-audio-output-heading = 出力
# Context: Audio settings page, caption of the audio driver choice (for example PulseAudio or WASAPI). Room: ~16 characters.
settings-audio-driver = ドライバー
# Context: Audio settings page, driver choice that lets SDL pick; $driver is the driver SDL runs now, such as "pipewire". Room: ~28 characters.
settings-audio-driver-automatic = 自動（{ $driver }）
# Context: Audio settings page, caption of the output device choice (speakers, headphones). Room: ~16 characters.
settings-audio-device = 出力デバイス
# Context: Audio settings page, device choice that follows the operating system's default output. Room: ~24 characters.
settings-audio-device-default = システムの既定
# Context: Audio settings page, the chosen device when it is not connected; $device is the device's name as the system reports it. Room: ~40 characters.
settings-audio-device-missing = { $device }（未接続）
# Context: Audio settings page, caption of the output buffer length choice. Room: ~16 characters.
settings-audio-latency = レイテンシ
# Context: Audio settings page, latency choice that keeps the driver's own buffer size. Room: ~16 characters.
settings-audio-latency-automatic = 自動
# Context: Audio settings page, one latency choice; $ms is a number of milliseconds. Room: ~10 characters.
settings-audio-latency-ms = { $ms } ms
# Context: Audio settings page, help line under the rows; $frames is the open device's buffer in sample frames. Room: one short line.
settings-audio-buffer = デバイスのバッファは{ $frames }サンプルフレームです。
# Context: Audio settings page, help line under the output rows. Room: one line.
settings-audio-output-help = 変更はすぐに反映されます。実行中のゲームは鳴り続けます。レイテンシを下げると反応が速くなりますが、音が途切れることがあります。

## Global Video page (UX-A9).

# Context: Video settings page, caption above the read-only renderer description. Room: ~16 characters.
settings-video-renderer-label = レンダラー
# Context: Video settings page, renderer description while a shader preset draws the picture. Room: ~40 characters.
settings-video-renderer-gl = OpenGL（シェーダープリセットが有効）
# Context: Video settings page, renderer description without a shader preset; $renderer is SDL's renderer name, such as "metal" or "opengl". Room: ~56 characters.
settings-video-renderer-sdl = SDL（{ $renderer }）。シェーダープリセットが有効な間は OpenGL
# Context: Video settings page, renderer description after a shader preset was turned off because OpenGL failed; $renderer is SDL's renderer name; $preset is the preset's name. Room: ~64 characters.
settings-video-renderer-fallback = SDL（{ $renderer }）。OpenGL が使えないため { $preset } はオフです
# Context: Video settings page, help line under the renderer. Room: one line.
settings-video-renderer-help = TopEmu がレンダラーを選びます。シェーダープリセットが有効な間は OpenGL、それ以外は SDL です。
# Context: Video settings page, toggle that locks the picture to the display's refresh. Room: ~16 characters.
settings-video-vsync = VSync
# Context: Video settings page, help line under the VSync toggle. Room: one line.
settings-video-vsync-help = 画面のリフレッシュに映像を合わせてティアリングを防ぎます。すぐに反映されます。
# Context: Video settings page, note under VSync while compare mode paces the picture with a timer instead. Room: one line.
settings-video-vsync-timer = 比較が有効な間は、タイマーが映像のタイミングを取ります。
# Context: Video settings page, note under VSync when the display driver refused it. Room: one line.
settings-video-vsync-unsupported = このディスプレイドライバーは VSync を受け付けなかったため、タイマーが映像のタイミングを取ります。
# Context: Video settings page, heading of the custom shader preset section. Room: ~32 characters.
settings-video-shader-file = カスタムシェーダープリセット
# Context: Video settings page, shown in place of the path when the custom shader preset has no file. Room: ~32 characters.
settings-video-shader-file-none = ファイル未選択
# Context: Video settings page, button that opens the file dialog for the custom shader preset. Room: ~20 characters.
settings-video-shader-file-choose = ファイルを選択…
# Context: Video settings page, button that forgets the custom shader preset's file. Room: ~12 characters.
settings-video-shader-file-clear = クリア
# Context: Video settings page, help line under the custom shader preset. Room: two lines.
settings-video-shader-file-help = .slangp ファイルです。使うには、システムのビデオページのシェーダーで「カスタムプリセット」を選びます。ファイルを選び直すと再読み込みします。
# Context: Notice and status bar text when a game's shader is Custom preset and no file was chosen. Room: two sentences.
settings-video-shader-file-missing = カスタムシェーダープリセットのファイルがありません。設定のビデオページで選んでください。映像はそのまま描画します。

## Library page: the living room's preferences (UX-D5, ADR-0024 §10).

# Context: Heading of the Library page section about the living room, the full-screen interface for a TV and a controller. Room: ~24 characters.
settings-living-room-title = リビング
# Context: Library page toggle: open the living room instead of the desktop when TopEmu starts. Room: ~32 characters.
settings-living-room-start = リビングで起動
# Context: Help under "Start in living room". Room: ~160 characters.
settings-living-room-start-help = TopEmu はリビングの全画面で開きます。ホームメニュー（Startボタン）でデスクトップに切り替わります。
# Context: Library page toggle: play short generated sounds when moving, selecting and going back in the living room. Room: ~32 characters.
settings-living-room-sounds = 操作音
# Context: Help under "Navigation sounds". Room: ~160 characters.
settings-living-room-sounds-help = 移動、選択、戻る、端に着いたときに短い音を、メイン音量で鳴らします。

## Per-system tabs (General, Video, Audio). Added in UX-A5.

# Context: Settings, per-system tab: fold header over purist and developer options (console board, firmware, DAC profile, per-channel mutes). Closed by default in both Player and Developer views. Room: ~28 characters.
settings-show-advanced = 詳細オプションを表示

## Option rows (UX-B3). Labels and choices live in options.ftl.

# Context: Settings, quiet line under an option without help of its own: when a change takes effect. $timing is next-start, video-output or immediately. Room: one line.
settings-option-timing = { $timing ->
        [next-start] 次回の起動で反映されます。
        [video-output] 映像出力を更新します。
       *[immediately] すぐに反映されます。
    }
# Context: Settings, quiet line under an option: $description says what it does (already translated, ends with a full stop), then when a change takes effect. $timing is next-start, video-output or immediately. Room: two lines.
settings-option-help = { $timing ->
        [next-start] { $description }次回の起動で反映されます。
        [video-output] { $description }映像出力を更新します。
       *[immediately] { $description }すぐに反映されます。
    }
# Context: Settings, a game's option line when the game overrides it: $help is the line above, $value the global choice it replaces. Room: two lines.
settings-option-help-global = { $help }全体：{ $value }。
# Context: Settings, note under an option whose saved value this build does not offer; $saved is the saved key as stored, $used the choice used instead. Room: one line.
settings-saved-value-unavailable-used = 保存された値「{ $saved }」は使えないため、{ $used }を使います。
# Context: Settings, note under an option whose saved value this build does not offer and nothing replaces; $saved is the saved key as stored. Room: one line.
settings-saved-value-unavailable = 保存された値「{ $saved }」は使えません。
# Context: Settings, an option's menu or switch when none of its choices is current. Room: ~16 characters.
settings-value-unavailable = 使用不可
# Context: Settings, controller menu: heading over devices that need an adapter or are for homebrew. Room: ~24 characters.
settings-value-adapters = 自作ソフト / アダプター

## A game's Cartridge section and the Audio tab's Enhancements (UX-B3).

# Context: Game settings, Cartridge section: label of the board menu. $kind is neogeo (an arcade board variant), a2600 (a bank-switching scheme) or cartridge. Room: ~20 characters.
settings-cartridge-board-heading = { $kind ->
        [neogeo] 基板
        [a2600] カートリッジ方式
        [a5200] カートリッジの種類
       *[cartridge] カートリッジ基板
    }
# Context: Game settings, Cartridge section: label of the menu that chooses which console a cartridge is for. Room: ~20 characters.
settings-cartridge-system = カートリッジのシステム
# Context: Audio tab, heading over enhancement options such as Enhanced PSG. Room: ~20 characters.
settings-enhancements-heading = 拡張
# Context: Audio tab, a game's Enhanced PSG check box: the global choice overrides it; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-global-override = { $state ->
        [on] 全体設定：オン
       *[off] 全体設定：オフ
    }
# Context: Audio tab, what the running game uses for Enhanced PSG; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-running = { $state ->
        [on] 実行中のゲーム：オン
       *[off] 実行中のゲーム：オフ
    }
# Context: Audio tab, global Enhanced PSG menu: each game keeps its own choice. Room: ~24 characters.
settings-enhanced-psg-choice-game = ゲームの設定を使う
# Context: Audio tab, global Enhanced PSG menu: on for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-on = すべてのゲームでオン
# Context: Audio tab, global Enhanced PSG menu: off for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-off = すべてのゲームでオフ
# Context: Audio tab, help under Enhanced PSG. "Enhanced PSG" is a feature name. Room: two lines.
settings-enhanced-psg-help = 2つの音程チャンネルにシンセの音色と短いエコーを付けます。この音は実機どおりではありません。次にゲームを起動したときに反映されます。

## BIOS rows (UX-B3). Rows not listed here keep their English names.

# Context: BIOS settings, quiet line under the heading. Room: one line.
settings-bios-applies = 変更は次回の起動で反映されます。
# Context: BIOS settings row and launch-failure text: the Mega Drive TMSS boot ROM file. Room: ~32 characters.
settings-bios-slot-tmss = Mega Drive TMSS ブートROM
# Context: BIOS settings row and launch-failure text: the 32X 68000 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-68000 = 32X 68000 BIOS
# Context: BIOS settings row and launch-failure text: the 32X master SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-master = 32X マスター SH-2
# Context: BIOS settings row and launch-failure text: the 32X slave SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-slave = 32X スレーブ SH-2
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for USA consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-usa = Mega CD BIOS · 北米
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for European consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-europe = Mega CD BIOS · 欧州
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for Japanese consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-japan = Mega CD BIOS · 日本
# Context: BIOS settings row and launch-failure text: Virtua Racing's SVP internal ROM file. Room: ~32 characters.
settings-bios-slot-svp = SVP 内蔵ROM

## Window, page list and footer. Migrated in UX-B2.

# Context: Settings window, game scope: button at the heading's right that opens the system's emulator-wide settings. $system is a system name (not translated). Room: ~32 characters.
settings-edit-system-defaults = { $system }の既定値を編集…
# Context: Settings window, shown when there is nothing to configure. Room: one line.
settings-none = 使える設定はありません。
# Context: Settings window, help under "No settings available." The core is the emulation engine. Room: one line.
settings-none-help = コアがオプションを提供すると設定が表示されます。
# Context: Settings page list (left rail, ~196 pt wide, may truncate) and page heading: the library page. Room: ~18 characters.
settings-page-library = ライブラリ
# Context: Settings page list and page heading: where TopEmu keeps its files. Room: ~18 characters.
settings-page-folders = フォルダー
# Context: Settings page list and page heading: keyboard shortcuts. Room: ~18 characters.
settings-page-hotkeys = ショートカット
# Context: Settings page list and page heading: sound for every system. Room: ~18 characters.
settings-page-audio = オーディオ
# Context: Settings page list and page heading: picture for every system. Room: ~18 characters.
settings-page-video = ビデオ
# Context: Settings page list: the RetroAchievements service's page. A service name: keep it unless the service uses another name in this language. Room: ~18 characters.
settings-page-achievements = RetroAchievements
# Context: Settings, per-system page: accessible name of the General, Controls, Video and Audio tab row. $system is a system name (not translated). Read by screen readers only.
settings-system-tabs = { $system }の設定
# Context: Settings, a page or tab with no option to show. Room: one line.
settings-page-empty = このページに設定はありません。
# Context: Settings, game scope: the game has no setting of its own yet. Room: one line.
settings-game-uses-global = このゲームは全体の設定を使います。
# Context: Settings, General tab: heading over the console options (board, region, firmware). Room: ~20 characters.
settings-console-heading = 本体
# Context: Settings, note above options that integrity mode locks (a mode for verified play, such as speedruns). Room: two lines.
settings-integrity-note = 整合性モードがオンのため、マシンのエミュレーション方法を変える設定はロックされています。
# Context: Settings, under a locked option. Room: one line.
settings-locked = 整合性モードによりロックされています。
# Context: Settings, accessible description of a locked option. Read by screen readers only.
settings-locked-why = 整合性モードによりロックされています。このモードではマシンのエミュレーション方法を変更できません。
# Context: Settings, under an option whose menu has no choice. Room: one line.
settings-no-choices = 選べる項目がありません。
# Context: Settings, under an option whose menu has a single choice. Room: one line.
settings-one-choice = 選べる項目は1つだけです。
# Context: Settings, game scope: check box beside an option that follows the global setting. Room: ~12 characters.
settings-use-global = 全体の値を使う
# Context: Settings, accessible name of "Use global"; $option is the option's (translated) name. Read by screen readers only.
settings-use-global-for = { $option }に全体の値を使う
# Context: Settings footer, label before the View picker (Player or Developer). Room: ~10 characters.
settings-view-label = 表示
# Context: Settings footer, View picker: the Player view, for playing games. Room: ~14 characters.
settings-view-player = プレイヤー
# Context: Settings footer, View picker: the Developer view, with debugging tools. Room: ~14 characters.
settings-view-developer = 開発者
# Context: Settings footer, accessible description of the View picker. Read by screen readers only.
settings-view-help = 「開発者」はデバッガー、コマ送り、開発者ツールを追加します。

## Folders page.

# Context: Folders page, the top folder that holds TopEmu's files. Room: ~24 characters.
settings-folder-root = ユーザーフォルダー
# Context: Folders page, the folder of configuration files. Room: ~24 characters.
settings-folder-config = 構成
# Context: Folders page, the folder of battery saves. Room: ~24 characters.
settings-folder-saves = セーブデータ
# Context: Folders page, the folder of save states. Room: ~24 characters.
settings-folder-states = ステート
# Context: Folders page, the folder of screenshots. Room: ~24 characters.
settings-folder-screenshots = スクリーンショット
# Context: Folders page, the folder of diagnostic logs. Room: ~24 characters.
settings-folder-logs = ログ
# Context: Folders page, the folder of performance captures. Room: ~24 characters.
settings-folder-performance = パフォーマンス
# Context: Folders page, the folder of BIOS files. BIOS is a hardware term. Room: ~24 characters.
settings-folder-bios = BIOS
# Context: Folders page, the folder of packs: replacement graphics and changes to a game. Room: ~24 characters.
settings-folder-packs = パック
# Context: Folders page, the folder the file picker opens for games. Room: ~24 characters.
settings-folder-roms = 既定のROMフォルダー
# Context: Folders page, button under a folder's path: pick another folder. Room: ~18 characters.
settings-folder-choose = フォルダーを選択…
# Context: Folders page, accessible name of "Choose folder…". $folder is the folder's name above. Read by screen readers only.
settings-folder-choose-for = { $folder }を選択
# Context: Folders page, button under a folder's path: go back to the default folder. Room: ~18 characters.
settings-folder-reset = 既定に戻す
# Context: Folders page, accessible name of "Reset to default". $folder is the folder's name above. Read by screen readers only.
settings-folder-reset-for = { $folder }を既定に戻す
# Context: Folders page, heading of the diagnostics section. Room: ~20 characters.
settings-diagnostics = 診断
# Context: Folders page, Diagnostics: check box that keeps a log file of each game run. Room: ~28 characters.
settings-diagnostic-logs = 診断ログを保存
# Context: Folders page, help under "Save diagnostic logs". ~ stands for the home folder. Room: two lines.
settings-diagnostic-logs-help = ゲームを起動するたびに「ログ」フォルダーへログを1つ保存します。ホームフォルダー内のパスは ~ で表示されます。問題を報告するときはログを添付してください。
# Context: Folders page, Diagnostics: check box that opens a second window, like a terminal, which lists what the program does. Room: ~28 characters.
settings-console-window = コンソールウィンドウを開く
# Context: Folders page, help under "Open the console window". Room: two lines.
settings-console-window-help = { -product-name } が起動した瞬間から行うすべての処理とその所要時間を、別のウィンドウに表示します。遅い処理や失敗した処理を調べるときに使います。

## Hotkeys page.

# Context: Hotkeys page, heading of the rewind and fast-forward controls. Room: ~28 characters.
settings-playback-heading = 巻き戻しと早送り
# Context: Hotkeys page, switch that keeps a rewind history. Room: ~20 characters.
settings-rewind-enable = 巻き戻しを有効にする
# Context: Hotkeys page, slider of the rewind history length in seconds. Room: ~16 characters.
settings-rewind-length = 巻き戻しの長さ
# Context: Hotkeys page, choice of the most memory that the rewind history may take. Also named inside the messages below. Room: ~16 characters.
settings-rewind-memory = 巻き戻し用メモリ
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of MiB. Room: ~8 characters.
settings-rewind-memory-mib = { $size } MiB
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of GiB. Room: ~8 characters.
settings-rewind-memory-gib = { $size } GiB
# Context: Hotkeys page, help under "Rewind memory". Room: two lines.
settings-rewind-memory-help = 巻き戻しが使えるメモリの上限です。メモリの多いゲームで全体の長さを保つには、より多く必要です。
# Context: Hotkeys page, about the running game. $seconds is the history length, $used and $limit are memory sizes in MiB. Room: one line.
settings-rewind-full = このゲームの直近{ $seconds ->
       *[other] { $seconds }
    }秒を巻き戻し用に保存しています（{ $used } / { $limit } MiB）。
# Context: Hotkeys page, warning about the running game: the memory holds $kept of the $seconds that were asked for. Room: two lines.
settings-rewind-short = このゲームは{ $seconds }秒のうち直近{ $kept }秒だけ巻き戻しできます。長くするには「{ settings-rewind-memory }」を増やしてください。
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-short-largest = このゲームは{ $seconds }秒のうち直近{ $kept }秒だけ巻き戻しできます。メモリの上限に達しています。
# Context: Hotkeys page, about the running game, when its console starts without rewind. Room: two lines.
settings-rewind-off-by-default = この本体では、有効にするまで巻き戻しはオフです。ゲームが遅くなることがあります。
# Context: Hotkeys page, warning about the running game: the memory does not hold one second. Room: two lines.
settings-rewind-stopped-memory = 巻き戻しを停止しました。このゲームには「{ settings-rewind-memory }」の値より多くのメモリが必要です。値を増やすと再試行します。
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-stopped-memory-largest = 巻き戻しを停止しました。このゲームには巻き戻しで使える量より多くのメモリが必要です。
# Context: Hotkeys page, warning about the running game: keeping the history took too much time. Room: two lines.
settings-rewind-stopped-time = 巻き戻しを停止しました。このゲームが遅くなっていました。巻き戻しの設定を変えると再試行します。
# Context: Hotkeys page, under the rewind slider while integrity mode is on. Room: one line.
settings-rewind-locked = 巻き戻しは整合性モードによりロックされています。
# Context: Hotkeys page, menu of the fast-forward speed cap. Room: ~20 characters.
settings-fast-forward-speed = 早送りの速度
# Context: Hotkeys page, fast-forward speed choice with no cap. Room: ~12 characters.
settings-fast-forward-unlimited = 無制限
# Context: Hotkeys page, help above the shortcut rows. Room: two lines.
settings-hotkeys-help = ショートカットは実行中のゲームに働き、すべてのゲームで共通です。行を選んでから新しいショートカットを押してください。
# Context: Hotkeys page, the action name used in the notes below when a row has none. Room: ~16 characters.
settings-hotkey-fallback = このショートカット
# Context: Hotkeys page, note after Escape during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-cancelled = 取り消しました。{ $action }は変わりません。
# Context: Hotkeys page, note when Tab is pressed during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-tab-refused = Tabは操作項目間の移動に使うため、ショートカットにはできません。{ $action }は変わりません。

## Audio page: master volume.

# Context: Audio page, heading of the volume for every system. Room: ~20 characters.
settings-master-volume = マスター音量
# Context: Audio page, accessible name of the master volume slider. Room: ~12 characters.
settings-master-volume-slider = 音量
# Context: Audio page, switch that silences every game. Room: ~10 characters.
settings-master-mute = ミュート
# Context: Audio page, help under the master volume. Room: two lines.
settings-master-volume-help = 100%で各システムの既定レベルになります。大きなピークは歪みを抑えるために和らげられます。
# Context: Controls page, label of the solar sensor slider of a game. Room: ~20 characters.
settings-solar-light-slider = 日光
# Context: Controls page, help under the solar sensor slider. Room: two lines.
settings-solar-light-help = 実行中のゲームの太陽センサーに当たる光。暗闇から快晴まで。

## Controls tab: help, reset and the How to use card's notes.

# Context: Controls tab, game scope: help above the rows. Room: two lines.
settings-controls-help-game = このゲームは、行に別の指定がない限り全体の操作設定を使います。行を選んでから、そのキーかコントローラーのボタンを押してください。
# Context: Controls tab: help above the rows. Room: two lines.
settings-controls-help = 行を選んでから、そのキーかコントローラーのボタンを押してください。変更はすぐに反映されます。
# Context: Controls tab, game scope: button that drops the game's own controls. Room: ~28 characters.
settings-controls-reset-game = このゲームを全体の設定に戻す
# Context: How to use card for the Sega Mouse. Ctrl+Shift+M is a shortcut. Room: two lines.
settings-howto-sega-mouse = Ctrl+Shift+M でマウスを捕捉または解放します。左右のボタンで遊びます。
# Context: How to use card for the Mega Mouse. Ctrl+Shift+M is a shortcut; Start is a pad button. Room: two lines.
settings-howto-mega-mouse = Ctrl+Shift+M でマウスを捕捉または解放します。左・右・中ボタンを使います。そのキーをパッドが使っていなければ Enter で Start を押します。
# Context: How to use card for keyboards. "Keyboard → Type in the game" is a menu path; Ctrl+Alt+Esc a shortcut. Room: two lines.
settings-howto-keyboard = キーボード → ゲーム内で入力 で割り当てキーをゲームへ送ります。Ctrl+Alt+Esc で終了。未使用のショートカットは有効です。
# Context: How to use card for light guns. Room: one line.
settings-howto-gun-aim = マウスで狙います。
# Context: How to use card for the Menacer light gun. A, B, C and Start are gun buttons. Room: two lines.
settings-howto-menacer = 左クリック＝トリガー/A、右クリック＝A、中クリック＝B、Enter＝Start、C＝C。
# Context: How to use card for the Justifier light gun. Start is a gun button. Room: one line.
settings-howto-justifier = 左クリック＝トリガー、Enter または右クリック＝Start。
# Context: How to use card, the reload shortcut when no key is bound to it. Room: ~10 characters.
settings-howto-unbound = 未割り当て
# Context: How to use card for the Justifier. $key is the reload shortcut or "Unbound"; "Justifier reload" is a Hotkeys row. Room: two lines.
settings-howto-justifier-reload = リロード：{ $key }（トリガー＋画面外）。「Justifierのリロード」はショートカットで割り当て直せます。
# Context: How to use card for light guns. Start and C are gun buttons; Menacer is a product name. Room: one line.
settings-howto-gun-fixed = マウスボタンは固定です。キーボードの Start と Menacer の C はショートカットが優先されます。
# Context: How to use card for two Justifiers. Room: two lines.
settings-howto-justifiers = マウスはガン1を操作します。2つ目の入力に対応するまで、ガン2は画面外のままです。
# Context: How to use card for the Light Phaser. Room: one line.
settings-howto-phaser = マウスかタッチで狙います。クリックかタップで引き金を引きます。
# Context: How to use card for the Sports Pad. Room: one line.
settings-howto-sports-pad = ゲーム画面の上でマウスを動かします。左右のボタンで遊びます。
# Context: How to use card for the paddle controller. Room: one line.
settings-howto-paddle = 画面上を横切るように動かしてパドルを回します。クリックかタップで発射します。

## A game's Cartridge section.

# Context: Game settings, heading of the Cartridge section. Room: ~20 characters.
settings-cartridge-heading = カートリッジ
# Context: Cartridge section, Neo Geo games: help above the board menu. MVS MV-1 and AES are hardware names. Room: two lines.
settings-cartridge-help-neogeo = 「自動」は MVS MV-1 のワールド BIOS（AES専用セットでは AES）を使います。使えない基板の種類には、まだ起動できない理由が表示されます。
# Context: Cartridge section, Atari 2600 games: help above the bank-switching scheme menu. Room: two lines.
settings-cartridge-help-a2600 = 「自動」はカートリッジカタログ、次にファイル名、イメージそのものから方式を読み取ります。ゲームが始まらないときや映像が崩れるときは方式を選んでください。
# Context: Cartridge section: the board menu choice that detects the board. Room: ~36 characters.
settings-cartridge-auto = 自動
# Context: Cartridge section, Atari 7800 games: help above the board and sound chip menus. POKEY is a chip name. Room: two lines.
settings-cartridge-help-a7800 = 「自動」はファイルのヘッダーかカートリッジデータベースから基板を読み取ります。どちらにも記載がないときは基板を選んでください。サウンドチップはカートリッジに載る POKEY を指定します。
# Context: Cartridge section, Master System family games: help above the board menu. Room: one line.
settings-cartridge-help-sms = ゲームが使うカートリッジ基板がわかっている場合は選んでください。
# Context: Cartridge section: help above the board menu. Room: two lines.
settings-cartridge-help = 「自動」はカートリッジのヘッダーから基板を読み取ります。ヘッダーに記載がなく、ゲームが拒否されたりセーブが残らなかったりするときは基板を選んでください。
# Context: Cartridge section, MD+ music packs. $device is a flash cartridge's product name (not translated). Room: ~40 characters.
settings-mdplus-title = MD+ 音楽（{ $device }）
# Context: Cartridge section, MD+ music: button that picks a music pack. Room: ~18 characters.
settings-mdplus-choose = パックを選択…
# Context: Cartridge section, MD+ music: button that turns MD+ music off. Room: ~22 characters.
settings-mdplus-off = MD+ 音楽をオフにする
# Context: Cartridge section, MD+ music: ask again at the next start. Room: ~18 characters.
settings-mdplus-ask = 次回に確認
# Context: Cartridge section, MD+ music: label before the MegaSD firmware versions. MegaSD is a product name. Room: ~20 characters.
settings-mdplus-firmware = MegaSD ファームウェア
# Context: Cartridge section, accessible name of one firmware version button. $version is such as 1.04. Read by screen readers only.
settings-mdplus-firmware-version = MegaSD ファームウェア { $version }
# Context: Cartridge section, XBAND: the modem cartridge's name. $modem is data. Room: one line.
settings-xband-modem = モデム：{ $modem }
# Context: Cartridge section, XBAND: the game in the modem's pass-through slot. $game is a game title. Room: one line.
settings-xband-inserted = 挿入したゲーム：{ $game }
# Context: Cartridge section, XBAND: button that picks another game for the modem. Room: ~18 characters.
settings-xband-change-game = ゲームを変更…
# Context: Cartridge section, 32X CD games: button that goes back to the plain cartridge slot. Room: ~32 characters.
settings-cartridge-standard-slot = 標準のカートリッジスロットを使う
# Context: Cartridge section, 32X CD games: button that uses a Mega EverDrive PRO. A product name. Room: ~32 characters.
settings-cartridge-everdrive-pro = Mega EverDrive PRO を使う
# Context: Cartridge section, the paged RAM cartridge's name. 16MB-PCB-CD32X is a board name. Room: ~32 characters.
settings-pcb-title = 16MB-PCB-CD32X（エミュレーター専用）
# Context: Cartridge section, help under the paged RAM cartridge. Room: one line.
settings-pcb-help = 自作ソフトのブート環境向けの、起動できない16 MiB RAMカートリッジです。
# Context: Cartridge section, paged RAM cartridge menu: none inserted. Room: ~16 characters.
settings-pcb-none = カートリッジなし
# Context: Cartridge section, paged RAM cartridge menu: one of nine battery files. $number is 1 to 9. Room: ~12 characters.
settings-pcb-battery = バッテリー{ $number }
# Context: Cartridge section, check box that keeps the battery file read-only. Room: ~16 characters.
settings-pcb-write-protect = 書き込み禁止
# Context: Cartridge section, the chosen battery file exists. Room: ~20 characters.
settings-pcb-ready = バッテリー準備完了
# Context: Cartridge section, the chosen battery file does not exist yet. Room: ~24 characters.
settings-pcb-empty = 空 — 消去状態で開始
# Context: Cartridge section, menu that erases the battery file. Room: ~20 characters.
settings-pcb-clear = バッテリーファイルを消去…
# Context: Cartridge section, warning inside "Clear battery file…". $number is 1 to 9. Room: one line.
settings-pcb-clear-shared = バッテリー{ $number }は、これを使うすべてのゲームで共有されます。
# Context: Cartridge section, confirm button inside "Clear battery file…". $number is 1 to 9. Room: ~28 characters.
settings-pcb-clear-confirm = バッテリー{ $number }のデータをすべて消去
# Context: Cartridge section, button that creates the battery file. Room: ~20 characters.
settings-pcb-create = バッテリーファイルを作成
# Context: Cartridge section, note at its bottom. Room: one line.
settings-pcb-applies = カートリッジと書き込み禁止は次回の起動で反映されます。
# Context: Cartridge section, accessible name of the board menu itself (its visible label is the heading beside it). Read by screen readers only.
settings-cartridge-board = カートリッジ基板

## RetroAchievements page. RetroAchievements, Hardcore, Softcore and Rich Presence are the service's names.

# Context: RetroAchievements page, intro under the heading. Room: one line.
settings-ra-intro = 対応ゲームで実績、リーダーボード、Rich Presence を記録します。
# Context: RetroAchievements page, main switch. Room: ~28 characters.
settings-ra-enable = RetroAchievements を有効にする
# Context: RetroAchievements page, heading of the sign-in card. Room: ~16 characters.
settings-ra-sign-in-heading = ログイン
# Context: RetroAchievements sign-in card, label of the user name field. Room: ~16 characters.
settings-ra-username = ユーザー名
# Context: RetroAchievements sign-in card, placeholder in the empty user name field. Room: ~28 characters.
settings-ra-username-hint = RetroAchievements のユーザー名
# Context: RetroAchievements sign-in card, label of the password field. Room: ~16 characters.
settings-ra-password = パスワード
# Context: RetroAchievements sign-in card, placeholder in the empty password field. Room: ~28 characters.
settings-ra-password-hint = パスワード（保存されません）
# Context: RetroAchievements sign-in card, primary button. Room: ~14 characters.
settings-ra-sign-in = ログイン
# Context: RetroAchievements sign-in card, the button while signing in. Room: ~14 characters.
settings-ra-connecting = 接続中…
# Context: RetroAchievements sign-in card, help under the button. Room: one line.
settings-ra-password-help = パスワードはログイン直後に消去され、保存されることはありません。
# Context: RetroAchievements page, chip beside the user name once signed in. Room: ~12 characters.
settings-ra-signed-in = ログイン中
# Context: RetroAchievements page, the Hardcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-hardcore-points = Hardcore：{ $points } pt
# Context: RetroAchievements page, the Softcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-softcore-points = Softcore：{ $points } pt
# Context: RetroAchievements page, button that signs out. Room: ~14 characters.
settings-ra-sign-out = ログアウト
# Context: RetroAchievements page, heading of the mode switches. Room: ~16 characters.
settings-ra-mode = モード
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-hardcore = Hardcore モード
# Context: RetroAchievements page, help under "Hardcore mode". Room: one line.
settings-ra-hardcore-help = ステートロード、巻き戻し、チート、デバッガー機能を無効にします。
# Context: RetroAchievements page, warning while a game runs and Hardcore is off. Room: two lines.
settings-ra-hardcore-running = ゲームの実行中に Hardcore モードを有効にするには、コールドリブート/リセットが必要です。
# Context: RetroAchievements page, note while a game runs and Hardcore is on. Room: two lines.
settings-ra-hardcore-reenable = ゲームの途中でオフにした Hardcore モードを再び有効にするには、コールドリブート/リセットが必要です。
# Context: RetroAchievements page, switch. Room: ~28 characters.
settings-ra-unofficial = 非公式の実績
# Context: RetroAchievements page, help under "Unofficial achievements". Room: one line.
settings-ra-unofficial-help = テストや開発用の非公式セットも含めます。
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-encore = Encore モード
# Context: RetroAchievements page, help under "Encore mode". Room: one line.
settings-ra-encore-help = 解除済みの実績をローカルで再び達成できるようにします。
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-spectator = 観戦モード
# Context: RetroAchievements page, help under "Spectator mode". Room: one line.
settings-ra-spectator-help = 解除やスコアを送信せずに実績を判定します。
# Context: RetroAchievements page, heading of the on-screen overlay switches. HUD is the heads-up display. Room: ~20 characters.
settings-ra-hud = HUD オーバーレイ
# Context: RetroAchievements page, help under "HUD overlays". Room: one line.
settings-ra-hud-help = キャプチャのためにインターフェースを隠している間、オーバーレイも自動で隠れます。
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-notifications = 解除の通知
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-challenge-indicators = チャレンジ表示
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-progress-indicators = 進行状況の表示
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-leaderboard-trackers = リーダーボードの追跡
# Context: RetroAchievements page, overlay switch: shows what the player is doing on their profile. The service's name. Room: ~28 characters.
settings-ra-rich-presence = Rich Presence

## BIOS folder and rows (UX-B2).

# Context: Folders page and per-system General tab: heading of the BIOS section. BIOS is a hardware term. Room: ~16 characters.
settings-bios-heading = BIOS
# Context: BIOS section, button that picks the BIOS folder. Room: ~14 characters.
settings-bios-browse = 参照…
# Context: BIOS section, accessible name of "Browse…". Read by screen readers only.
settings-bios-browse-name = BIOS フォルダーを選択
# Context: BIOS section, accessible name of "Reset to default". Read by screen readers only.
settings-bios-reset-name = BIOS フォルダーを既定に戻す
# Context: BIOS section, button that looks for BIOS files again. Room: ~12 characters.
settings-bios-rescan = 再検索
# Context: BIOS section, accessible name of "Rescan". Read by screen readers only.
settings-bios-rescan-name = BIOS ファイルを再検索
# Context: BIOS section, shown while the files of the BIOS folder are looked up, before their number is known. Room: one line.
settings-bios-checking = BIOS ファイルを確認中…
# Context: BIOS section, shown while the files of the BIOS folder are read. $done of $total files are read. Room: one line.
settings-bios-checking-count = BIOS ファイルを確認中: { $done } / { $total }
# Context: BIOS section, while the files are read. $count files are in a cloud folder (such as iCloud Drive) and not on this computer, so they must be downloaded. $names lists up to three of them. Room: two lines.
settings-bios-cloud =
    { $count ->
       *[other] { $count } 個のファイルはクラウドにのみあり、最後に読み込みます: { $names }
    }
# Context: BIOS row, in place of the status of a chosen file that is in a cloud folder and not on this computer yet. $file is its name. Room: ~60 characters.
settings-bios-row-cloud = { $file } · クラウドにのみあります。最後に読み込みます。
# Context: BIOS row, in place of the status until the files of the folder are read. Room: ~30 characters.
settings-bios-row-checking = 確認中…
# Context: BIOS row, in place of the status when the check stopped before the file was read. Room: ~30 characters.
settings-bios-row-unchecked = 未確認
# Context: BIOS section, in place of the progress when the check of the BIOS files stopped. "Rescan" is settings-bios-rescan. Room: two lines.
settings-bios-check-failed = BIOS ファイルの確認を完了できませんでした。「{ settings-bios-rescan }」でもう一度お試しください。
# Context: BIOS row button: take the file from the BIOS folder again. Room: ~14 characters; two buttons share 180 pt.
settings-bios-use-folder = フォルダーを使う
# Context: BIOS row, accessible name of "Use folder". $slot is the row's name, such as Mega Drive TMSS boot ROM. Read by screen readers only.
settings-bios-use-folder-for = { $slot }に BIOS フォルダーを使う
# Context: BIOS row button: pick the file by hand. Room: ~14 characters; two buttons share 180 pt.
settings-bios-choose-file = ファイルを選択…
# Context: BIOS row, accessible name of "Choose file…". $slot is the row's name. Read by screen readers only.
settings-bios-choose-file-for = { $slot }のファイルを選択
# Context: BIOS row, menu of files that match the slot's size. Room: ~24 characters.
settings-bios-candidate = 候補を選択…
# Context: BIOS row, accessible name of the candidate menu. $slot is the row's name. Read by screen readers only.
settings-bios-candidate-for = { $slot }の BIOS 候補を選択
# Context: TMSS BIOS row button: boot with the emulator's own open boot ROM. Room: ~16 characters.
settings-bios-builtin = 内蔵を使う
# Context: Accessible name of "Use built-in". Read by screen readers only.
settings-bios-builtin-name = 内蔵のオープンなブートROMを使う
# Context: BIOS row button: start the game without a BIOS. Room: ~18 characters.
settings-bios-direct = 直接起動を使う
# Context: Accessible name of "Use direct boot". $slot is the row's name. Read by screen readers only.
settings-bios-direct-for = { $slot }に直接起動を使う

## Library page: folders, game database and pictures (UX-B2).

# Context: Library page, help under the heading. Room: one line.
settings-library-help = ライブラリには、これらのフォルダーとそのサブフォルダーにあるカートリッジが表示されます。
# Context: Library page, when no library folder is set. Room: one line.
settings-library-no-folders = フォルダーはまだありません。
# Context: Library page, button beside a folder that removes it from the library (files stay). Room: ~10 characters; the button is 80 pt wide.
settings-library-remove = 削除
# Context: Library page, accessible name of "Remove". $path is the folder's path. Read by screen readers only.
settings-library-remove-for = { $path }を削除
# Context: Library page, button that opens the folder picker. Room: ~16 characters.
settings-library-add-folder = フォルダーを追加…
# Context: Library page, button that scans the folders again. Room: ~12 characters.
settings-library-rescan = 再検索
# Context: Library page, the Rescan button while a scan runs. Room: ~12 characters.
settings-library-scanning = 検索中…
# Context: Library page, accessible name of the Rescan button while a scan runs. Read by screen readers only.
settings-library-rescan-scanning = 再検索、検索中
# Context: Library page, check box: look games up in the online games repository. Room: ~28 characters.
settings-library-online-database = オンラインのゲームデータベース
# Context: Library page, check box: show the name from the game database for the console's region instead of the file name. Room: ~28 characters.
settings-library-database-names = データベースの名前を使う
# Context: Library page, tooltip of Use database names.
settings-library-database-names-help = 選んだ本体の地域での名前を表示します。オフにするとファイルの名前を表示します。
# Context: Library page, label of the field where a folder path can be typed. Room: ~28 characters.
settings-library-typed = またはフォルダーのパスを入力
# Context: Library page, placeholder of the path field: an example path. Room: ~20 characters.
settings-library-typed-hint = /path/to/games
# Context: Library page, button that adds the typed path. Room: ~8 characters.
settings-library-typed-add = 追加
# Context: Library page, accessible name of "Add". Read by screen readers only.
settings-library-typed-add-name = 入力したフォルダーを追加
# Context: Library page, check box: download box art and screenshots for the library. Room: ~36 characters.
settings-library-download-pictures = カバーとスクリーンショットをダウンロード
# Context: Library page, label of the picture cache size menu. Room: ~24 characters.
settings-library-cache-limit = 画像キャッシュの上限
# Context: Library page, button that empties the picture cache. Room: ~10 characters.
settings-library-cache-clear = 消去
# Context: Library page, accessible name of "Clear". Read by screen readers only.
settings-library-cache-clear-name = 画像キャッシュを消去
# Context: Library page, picture cache use. $size is such as 12.50 MiB. Room: one line.
settings-library-cache-used = { $size }を使用中
# Context: Library page, picture cache use when the cache is full. $size is such as 512.00 MiB. Room: one line.
settings-library-cache-full = キャッシュがいっぱい · { $size }を使用中

## Controls tab: binding rows, captures and the Hotkeys rows (UX-B2).

# Context: Controls tab, column title painted over the binding rows: the pad button. Room: ~10 characters; the column is 60 to 100 pt wide.
controls-column-button = ボタン
# Context: Controls tab, column title over the keys. Room: ~14 characters.
controls-column-keyboard = キーボード
# Context: Controls tab, column title over the controller buttons. Room: ~14 characters.
controls-column-controller = コントローラー
# Context: Controls tab, game scope: column title over where a row comes from (Global or the game). Room: ~10 characters; the column is 110 pt wide.
controls-column-from = 設定元
# Context: Controls tab, a binding row's accessible name. $action is the pad button (host data), $port the port's name in lower case, such as "port 1". Read by screen readers only.
controls-row-name = { $port }の{ $action }
# Context: Controls tab, accessible name of a cap on a device's clickable key panel. $key is the key legend, $port the port's name in lower case. Read by screen readers only.
controls-key-cap = { $port }のキー { $key }
# Context: Checkbox on the Controls page for a declared keyboard (ADR-0067 H11). Room: ~32 characters.
controls-type-on-start = ゲーム開始時に入力モードにする
# Context: Label for the keyboard layout selector on the Controls page (ADR-0067 H12–H13). Room: ~20 characters.
controls-key-layout = キー配列
# Context: Choice in the keyboard layout selector: physical key position (ADR-0067 H12). Room: ~18 characters.
controls-key-layout-position = 物理位置
# Context: Choice in the keyboard layout selector: character produced by host layout (ADR-0067 H13). Room: ~18 characters.
controls-key-layout-character = 文字入力
# Context: Controls tab, binding row name for holding a button to open the in-play key picker (ADR-0067 §5.3). Room: ~16 characters.
controls-key-picker = キーピッカー
# Context: Controls tab and Hotkeys page: no key or button is bound. Room: ~10 characters.
controls-binding-none = なし
# Context: Controls tab, a binding row's accessible description. $keyboard and $controller are bindings or "None". Read by screen readers only.
controls-row-description = キーボード：{ $keyboard }。コントローラー：{ $controller }。
# Context: Controls tab, added to the description of a button only the 6-button pad has. Read by screen readers only.
controls-row-six-button = 6ボタンパッドのみ。
# Context: Controls tab, game scope: added to the description of a row the game overrides. $global is the global binding. Read by screen readers only.
controls-row-game-own = このゲーム独自の設定。全体：{ $global }。
# Context: Controls tab, game scope: added to the description of a row that follows the global settings. Read by screen readers only.
controls-row-from-global = 全体の設定から。
# Context: Controls tab, painted across a row while it waits for its control. Room: ~40 characters, truncated.
controls-row-waiting = キーかコントローラーのボタンを押してください…
# Context: Controls tab, game scope: source column of a row that follows the global settings. Room: ~10 characters.
controls-source-global = 全体
# Context: Controls tab, game scope: accessible description of "Use global". $value is the global binding. Read by screen readers only.
controls-global-value = 全体：{ $value }。
# Context: Controls tab, note while a row waits for its control. Room: one line.
controls-capture-prompt = キーかコントローラーのボタンを押してください。Escapeで取り消し、Deleteで消去します。
# Context: Controls tab, note while the SC-3000 keyboard's Reset row waits. SC Reset is a key's name. Room: one line.
controls-capture-prompt-sc3000 = キーかコントローラーのボタンを押してください。Deleteで SC Reset を割り当て、Backspaceで消去、Escapeで取り消します。
# Context: Controls tab, after the capture prompt: which row waits. $action is the pad button, $port the port's name in lower case. Room: one line.
controls-capture-binding = { $port }の{ $action }を割り当て中。
# Context: Controls tab, note while a row that also takes a stick or a trigger waits. Room: one line.
controls-capture-prompt-analog = キーかコントローラーのボタンを押すか、スティックかトリガーを動かしてください。Escapeで取り消し、Deleteで消去します。
# Context: Controls tab, painted across a row that also takes a stick or a trigger while it waits. Room: ~48 characters, truncated.
controls-row-waiting-analog = キーかボタンを押すか、スティックを動かしてください…
# Context: Controls tab, name of a row for one direction of a stick, a knob or a pedal. $control is its name, $way the direction. Room: ~24 characters.
controls-way-row = { $control }：{ $way }
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-left = 左
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-right = 右
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-up = 上
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-down = 下
# Context: Controls tab, a lever or slider moved towards its low end, after its name. Room: ~10 characters.
controls-way-lower = 低く
# Context: Controls tab, a lever or slider moved towards its high end, after its name. Room: ~10 characters.
controls-way-higher = 高く
# Context: Controls tab, a knob or wheel turned to the right, after its name. Room: ~16 characters.
controls-way-clockwise = 時計回り
# Context: Controls tab, a knob or wheel turned to the left, after its name. Room: ~18 characters.
controls-way-counterclockwise = 反時計回り
# Context: Controls tab, a controller's left stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-left-stick = コントローラー{ $number } 左スティック：{ $way }
# Context: Controls tab, a controller's right stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-right-stick = コントローラー{ $number } 右スティック：{ $way }
# Context: Controls tab, a controller's left analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-left-trigger = コントローラー{ $number } 左トリガー
# Context: Controls tab, a controller's right analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-right-trigger = コントローラー{ $number } 右トリガー
# Context: Controls tab, the mouse moved in one direction. $way is the direction. Room: ~20 characters.
controls-source-mouse = マウス：{ $way }
# Context: Controls tab, what drives a control: how bright the game's picture is where the mouse pointer aims. Room: ~28 characters.
controls-source-pointer-light = ポインター位置の明るさ
# Context: Controls tab, what drives a control: a click with the main mouse button on the game. Room: ~28 characters.
controls-source-pointer-press = マウスの主ボタン
# Context: Controls tab, warning under a row: its key is a hotkey too. $control is the key, $hotkey the action. Room: one line.
controls-also-hotkey = { $control }は{ $hotkey }のホットキーでもあります。
# Context: Controls tab, warning under a row: its key or button is on another row too. $control is the key or button, $row the other row. Room: one line.
controls-also-row = { $control }は{ $row }にも割り当てられています。
# Context: Controls tab, note when the waiting row is no longer on the page. Room: one line.
controls-row-gone = 変更はありません。
# Context: Controls tab, note after Escape while a row waited. $row is the row's name. Room: one line.
controls-row-cancelled = 取り消しました。{ $row }は変わりません。
# Context: Controls tab, note after Tab while a row waited. $row is the row's name. Room: one line.
controls-row-tab = Tabは項目の移動に使うため、割り当てられません。{ $row }は変わりません。
# Context: Controls tab, note after Delete cleared a row. $row is the row's name. Room: one line.
controls-row-unbound = { $row }の割り当てを消去しました。
# Context: Controls tab, note after a row got its control. $control is the key, button or stick, $row the row's name. Room: one line.
controls-row-bound = { $control }を{ $row }に割り当てました。
# Context: Controls tab, button on the row of a stick, trigger or knob: opens its sensitivity, dead zone and direction. Room: ~10 characters.
controls-adjust = 調整
# Context: Controls tab, accessible name of "Adjust". $row is the row's name. Read by screen readers only.
controls-adjust-for = { $row }を調整
# Context: Controls tab, slider in percent: how strongly a controller vibrates for the device in the port. Room: ~20 characters.
controls-vibration = 振動
# Context: Controls tab, slider in percent: how strongly a controller vibrates for a unit plugged into the device. $unit is the unit's name. Room: ~32 characters.
controls-vibration-unit = 振動（{ $unit }）
# Context: Controls tab, button beside the vibration slider: the player's controller vibrates for a moment. Room: ~12 characters.
controls-vibration-test = テスト
# Context: Controls tab, accessible name of "Test". $row is the name of the slider and its port. Read by screen readers only.
controls-vibration-test-for = { $row }をテスト
# Context: Controls tab, button that restores a port's default bindings. Room: ~20 characters.
controls-reset = 既定に戻す
# Context: Controls tab, accessible name of "Reset to defaults". $port is the port's name. Read by screen readers only.
controls-reset-for = { $port }を既定に戻す
# Context: Controls tab, note after "Reset to defaults". $port is the port's name. Room: one line.
controls-reset-done = { $port }は既定の割り当てを使います。
# Context: Hotkeys page, the rewind button's row: name and accessible name. Room: ~24 characters.
controls-rewind-controller = 巻き戻し（コントローラー）
# Context: Hotkeys page, the rewind button's row while it waits. Room: ~28 characters.
controls-rewind-waiting = コントローラーのボタンを押してください…
# Context: Hotkeys page, accessible description of the rewind button's row. $binding is the button or "None". Read by screen readers only.
controls-binding-is = 割り当ては{ $binding }です。
# Context: Hotkeys page, note while the rewind button's row waits. Room: one line.
controls-rewind-prompt = コントローラーのボタンを押してください。Escapeで取り消し、Deleteで消去します。
# Context: Hotkeys page, a shortcut row while it waits. Room: ~24 characters.
controls-hotkey-waiting = 新しいショートカットを押してください…
# Context: Hotkeys page, a shortcut row's accessible description. $key is the shortcut. Read by screen readers only.
controls-hotkey-description = ショートカット：{ $key }。
# Context: Hotkeys page, a shortcut row's accessible description when it has no shortcut. Read by screen readers only.
controls-hotkey-description-none = ショートカット：なし。
# Context: Hotkeys page, note while a shortcut row waits. $action is the hotkey's name. Room: one line.
controls-hotkey-prompt = { $action }の新しいショートカットを押してください。Escapeで取り消し、Deleteで消去します。

## Game Boy / Game Boy Color boot ROM roles.

# Context: BIOS settings button on a Game Boy boot ROM row to switch back to the open boot ROM. Room: ~24 characters.
settings-bios-open-gb = オープンブート ROM を使う
# Context: Accessible name of "Use open boot ROM"; $slot is the BIOS row's name. Read by screen readers only.
settings-bios-open-gb-for = { $slot }にオープンブート ROM を使う
# Context: BIOS settings row and launch-failure text: early DMG-CPU 0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg0 = Game Boy (DMG-0) ブート ROM
# Context: BIOS settings row and launch-failure text: mainline DMG boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg = Game Boy (DMG) ブート ROM
# Context: BIOS settings row and launch-failure text: Game Boy Pocket boot ROM. Room: ~32 characters.
settings-bios-slot-gb-mgb = Game Boy Pocket (MGB) ブート ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb = Super Game Boy (SGB) ブート ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb2 = Super Game Boy 2 (SGB2) ブート ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb-bios = Super Game Boy (SGB) SNES プログラム BIOS
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb2-bios = Super Game Boy 2 (SGB2) SNES プログラム BIOS
# Context: BIOS settings row and launch-failure text: early CGB-0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb0 = Game Boy Color (CGB-0) ブート ROM
# Context: BIOS settings row and launch-failure text: mainline Game Boy Color boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb = Game Boy Color (CGB) ブート ROM
# Context: BIOS settings row and launch-failure text: Game Boy Advance compatibility boot ROM. Room: ~32 characters.
settings-bios-slot-gb-agb = Game Boy Advance (AGB) ブート ROM

## Audio buffer target (M-NGCD / #1018).

# Context: Audio settings page, caption of the ring buffer target selector. Room: ~20 characters.
settings-audio-buffer-target = バッファ目標
# Context: Audio settings page, default ring buffer target choice; $ms is a number of milliseconds. Room: ~22 characters.
settings-audio-buffer-target-default = { $ms } ms（既定）
# Context: Audio settings page, status line showing the active target; $ms is a number of milliseconds. Room: ~28 characters.
settings-audio-buffer-target-active = 有効な目標：{ $ms } ms
# Context: Audio settings page, warning when the audio device buffer forces a larger target. Room: one line.
settings-audio-buffer-target-fallback-device = オーディオ機器はより大きなバッファが必要です。
# Context: Audio settings page, warning after repeated underruns raise the active target. Room: one line.
settings-audio-buffer-target-fallback-underruns = 音切れが続いたため目標を引き上げました。
# Context: Audio settings page, help text under the buffer target selector. Room: two lines.
settings-audio-buffer-target-help = 低い目標値は遅延を減らします。OSや機器のバッファは別に加算されます。フレーム不足や音切れが続くと自動で引き上げます。

## Neo Geo CD Universe BIOS card preparation (#272).

# Context: Neo Geo CD settings page, button label for the opt-in card setup action. Room: ~44 characters.
settings-ngcd-prepare-card = CDZ 用 Universe BIOS カードを準備
# Context: Neo Geo CD settings page, help text while card preparation is running. Room: one line.
settings-ngcd-prepare-card-busy = メモリーカードを準備中…
# Context: Neo Geo CD settings page, help text when disabled because a Neo Geo CD game is running. Room: one line.
settings-ngcd-prepare-card-blocked = 準備する前に実行中の Neo Geo CD ゲームを閉じてください。
# Context: Neo Geo CD settings page, help text under the opt-in card setup button. Room: two lines.
settings-ngcd-prepare-card-help = 裏で Universe BIOS を起動し、CDZ を選んで空カードを保存します。既存データは上書きしません。

## Atari Lynx boot ROM (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 512-byte stock Atari Lynx boot ROM. Room: ~28 characters.
settings-bios-slot-lynx-boot = Atari Lynx ブート ROM
# Context: BIOS page: name of the Atari 7800 NTSC BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-ntsc-bios = Atari 7800 NTSC BIOS
# Context: BIOS page: name of the Atari 7800 PAL BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-pal-bios = Atari 7800 PAL BIOS
# Context: BIOS page: name of the ROM slot of the Atari 7800 High Score Cartridge, a product name. Room: ~40 characters.
settings-bios-slot-a7800-hsc-rom = Atari 7800 High Score Cartridge ROM

## Famicom Disk System BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 8,192-byte Famicom Disk System BIOS ROM. Room: ~28 characters.
settings-bios-slot-fds-bios = Famicom Disk System BIOS

## Libretro cores page and hosted core options (E3.8-2).

# Context: Settings page list and page heading: external libretro cores. Room: ~18 characters.
settings-page-libretro = Libretro コア
# Context: Libretro cores page, intro under the heading. Room: one line.
settings-libretro-intro = 外部 libretro コア、コアフォルダ、拡張子の関連付けを管理します。
# Context: Libretro cores page, heading of the core folders section. Room: ~20 characters.
settings-libretro-folders-heading = コアフォルダ
# Context: Libretro cores page, quiet note showing the built-in default core folder; $path is a filesystem path. Room: one line.
settings-libretro-default-dir = 標準フォルダ: { $path }
# Context: Libretro cores page, shown when no extra core folders have been added. Room: one line.
settings-libretro-no-folders = 追加のコアフォルダはありません。
# Context: Libretro cores page, button beside a core folder that removes it from the search list. Room: ~10 characters.
settings-libretro-remove-folder = 削除
# Context: Libretro cores page, accessible name of Remove beside a core folder; $path is the folder path. Read by screen readers only.
settings-libretro-remove-folder-for = { $path } を削除
# Context: Libretro cores page, button that opens the folder picker to add a cores folder. Room: ~16 characters.
settings-libretro-add-folder = フォルダを追加…
# Context: Libretro cores page, button that rescans core folders for libretro cores. Room: ~12 characters.
settings-libretro-rescan = 再スキャン
# Context: Libretro cores page, Rescan button label and live status note while a scan runs. Room: ~12 characters.
settings-libretro-scanning = スキャン中…
# Context: Libretro cores page, accessible name of Rescan while scanning. Read by screen readers only.
settings-libretro-rescan-scanning = 再スキャン、スキャン中
# Context: Libretro cores page, heading of the discovered cores list. Room: ~20 characters.
settings-libretro-cores-heading = インストール済みコア
# Context: Libretro cores page, empty state when no cores were found. Room: two lines.
settings-libretro-no-cores = libretro コアが見つかりません。フォルダを追加するか標準フォルダに配置して、再スキャンを選んでください。
# Context: Libretro cores page, small chip on a core card when a matching .info file was loaded. Room: ~8 characters.
settings-libretro-info-badge = Info
# Context: Libretro cores page, small warning chip on a core card when no .info file was found. Room: ~12 characters.
settings-libretro-no-info-badge = .info なし
# Context: Libretro cores page, line listing supported ROM file extensions; $extensions is a comma-separated list like ".nes, .unf". Room: one line.
settings-libretro-extensions = 拡張子: { $extensions }
# Context: Libretro cores page, line summarizing required firmware for a core; $summary is host-provided text. Room: one line.
settings-libretro-firmware = ファームウェア: { $summary }
# Context: Libretro cores page, button that starts a core without a ROM (when the core supports contentless launch). Room: ~10 characters.
settings-libretro-launch = 起動
# Context: Libretro cores page, accessible name of Launch; $core is the core's display name. Read by screen readers only.
settings-libretro-launch-for = ゲームなしで { $core } を起動
# Context: Libretro cores page, button that picks a ROM file to open with this core. Room: ~14 characters.
settings-libretro-open-rom = ROM を開く…
# Context: Libretro cores page, accessible name of Open ROM…; $core is the core's display name. Read by screen readers only.
settings-libretro-open-rom-for = { $core } で ROM を開く
# Context: Libretro cores page, heading of the file extension associations table. Room: ~28 characters.
settings-libretro-assoc-heading = 拡張子の関連付け
# Context: Libretro cores page, help line under Extension associations. Room: one line.
settings-libretro-assoc-help = 各拡張子で使う標準の libretro コアを選ぶか、自動 / 毎回確認のままにします。
# Context: Libretro cores page, empty state when no extension associations exist. Room: one line.
settings-libretro-no-assoc = 拡張子の関連付けはありません。
# Context: Libretro cores page, dropdown choice meaning no fixed core is pinned for an extension. Room: ~14 characters.
settings-libretro-assoc-auto = 自動 / 毎回確認
# Context: Libretro cores page, accessible name of an extension's core dropdown; $extension is such as ".nes". Read by screen readers only.
settings-libretro-assoc-for = { $extension } ファイルの標準 libretro コア
# Context: Game settings window for a hosted libretro core: page heading. Room: ~20 characters.
settings-libretro-options-heading = コアオプション
# Context: Game settings window for a hosted libretro core: heading for uncategorized options. Room: ~16 characters.
settings-libretro-options-general = 一般
# Context: Game settings window for a hosted libretro core: quiet line showing an option's default choice; $value is the choice label. Room: one line.
settings-libretro-option-default = 標準: { $value }
# Context: Game settings window for a hosted libretro core: button that clears a per-game override back to the default. Room: ~10 characters.
settings-libretro-option-reset = リセット
# Context: Game settings window for a hosted libretro core: accessible name of Reset; $option is the option's label. Read by screen readers only.
settings-libretro-option-reset-for = { $option } を標準に戻す

# 3DO desktop settings and profile saves.
# Context: 3DO system settings section heading.
tdo-console = 3DO 本体
# Context: 3DO system settings help text under the console heading.
tdo-console-help = 機種によって地域と映像方式が決まります。ドライブは実機と同じ速度（最大 2 倍速）で動作します。
# Context: 3DO system settings label for the console model selector.
tdo-model = 本体の機種
# Context: 3DO system settings help text for the console model selector.
tdo-model-help = 機種を選ぶか、システム ROM1 から自動判別します。既定は米国向け Panasonic FZ-1 です。
# Context: 3DO system settings choice that detects the console model automatically.
tdo-auto = 自動
# Context: 3DO system settings label for the ARM CPU clock multiplier selector.
tdo-clock = ARM クロック倍率
# Context: 3DO system settings warning under the ARM clock multiplier selector.
tdo-clock-help = 1 倍を超える設定はエミュレーションのタイミングを変え、ハードコア、ランキング、検証を無効にします。
# Context: 3DO system settings label for choosing where BIOS firmware is loaded from.
tdo-firmware-source = ファームウェアの場所
# Context: 3DO system settings help text for the firmware source selector.
tdo-firmware-source-help = BIOS 設定で指定したファイルを使うか、BIOS フォルダーから機種に合う純正ファイルを探します。ファイルは内容で識別します。
# Context: 3DO firmware source option that uses the files chosen in BIOS settings.
tdo-firmware-configured = BIOS 設定
# Context: 3DO firmware source option that scans the BIOS folder and identifies files by content.
tdo-firmware-folder = BIOS フォルダー
# Context: 3DO BIOS settings validation error when an unsupported file is chosen; $role is the firmware slot name.
tdo-firmware-invalid = { $role } に対応する純正ファイルを選んでください。
# Context: 3DO BIOS settings status label when a required firmware file has not been provided.
tdo-firmware-missing = ファイルが必要です
# Context: 3DO BIOS settings note for firmware only needed by Japanese models.
tdo-firmware-optional = 日本向け機種で使用します
# Context: 3DO refusal message pointing the user to Settings → BIOS.
tdo-firmware-setup = 設定 → BIOS で 3DO のファームウェアを確認してください。
# Context: 3DO refusal detail for missing firmware; $role is the firmware slot and $model is the console model.
tdo-firmware-required = 設定 → BIOS で { $model } 用の { $role } を選ぶか、BIOS フォルダーに置いてください。ファイル名は自由です。
# Context: 3DO refusal detail when no compatible stock firmware is known; $model is the selected console model.
tdo-firmware-unqualified = 別の機種を選んでください。{ $model } に対応する純正ファームウェアは登録されていません。
# Context: 3DO controls page heading for a physical daisy-chained control port; $number is the port number.
tdo-port = コントロールポート { $number }
# Context: 3DO controls page help text explaining mouse, light gun, Flightstick, and Arcade Pod mappings.
tdo-port-help = 割り当ては操作設定で変更できます。マウスと光線銃はポインターで操作します。フライトスティックでは X で発射し、Select + X で軸からハットとスロットルに切り替えます。アーケードポッドでは X でコインを入れ、Select でコインとスタートをプレイヤー 2 に切り替えます。
# Context: 3DO control port device choice for an empty port.
tdo-device-none = 未接続
# Context: 3DO control port device choice for the standard controller.
tdo-device-pad = 標準パッド
# Context: 3DO control port device choice for the 3DO mouse.
tdo-device-mouse = マウス
# Context: 3DO control port device choice for the light gun.
tdo-device-gun = 光線銃
# Context: 3DO control port device choice for the Flightstick.
tdo-device-flightstick = フライトスティック
# Context: 3DO control port device choice for the Arcade Stick.
tdo-device-arcade-stick = アーケードスティック
# Context: 3DO control port device choice for the Extended Arcade Pod.
tdo-device-arcade-pod = 拡張アーケードポッド
# Context: Game menu item that boots a 3DO console without a disc inserted.
tdo-start-console = 3DO（ディスクなし）
# Context: Dialog and button title for managing saved files inside a 3DO NVRAM volume.
tdo-nvram = 3DO のセーブデータを管理
# Context: Button in the 3DO save manager that reloads the NVRAM directory.
tdo-nvram-reload = セーブデータを更新
# Context: Notice in the 3DO save manager when the console profile is running and cannot delete saves.
tdo-nvram-in-use = セーブデータを削除する前に、この本体プロファイルを使用しているゲームを終了してください。
# Context: Empty-state text in the 3DO save manager when no NVRAM volume exists yet.
tdo-nvram-empty = この本体プロファイルには保存済みのボリュームがありません。
# Context: Error text in the 3DO save manager when the NVRAM volume cannot be parsed.
tdo-nvram-invalid = 保存済みボリュームは未フォーマットか破損しています。
# Context: Free-space readout in the 3DO save manager; $bytes is the free byte count.
tdo-nvram-free = 空き容量 { $bytes } バイト
# Context: Row label for one file inside 3DO NVRAM; $name is the save name and $bytes is its size in bytes.
tdo-nvram-file = { $name } · { $bytes } バイト
# Context: Button in the 3DO save manager to export one save file.
tdo-nvram-export = セーブデータを書き出す
# Context: Button in the 3DO save manager to delete one save file.
tdo-nvram-delete = セーブデータを削除
# Context: Confirmation button in the 3DO save manager before permanently deleting a save.
tdo-nvram-confirm = 削除を確定
# Context: Button that exports the running session's working 3DO NVRAM image.
tdo-nvram-working-export = 現在の 3DO NVRAM を書き出す
# Context: Confirmation message after exporting 3DO NVRAM.
tdo-nvram-exported = 3DO NVRAM を書き出しました。
# Context: Validation error when the chosen NVRAM export path overwrites the console profile file.
tdo-nvram-export-profile = 作業コピーには別の保存先を選んでください。このパスは本体プロファイルに使われています。
# Context: Control binding label for the 3DO Fire action (light gun / Flightstick).
tdo-control-fire = 発射
# Context: Control binding label for the 3DO Arcade Pod coin action.
tdo-control-coin = コイン

## PC Engine CD.

# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard1 = CD-ROM² System Card 1.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2 = CD-ROM² System Card 2.x
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2-us = TurboGrafx CD System Card 2.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3 = Super CD-ROM² System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3-us = Super System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-blue = Games Express 青カード
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-green = Games Express 緑カード
# Context: BIOS list status of a PC Engine CD boot card with no file. Room: ~16 characters.
pce-bios-missing = 見つかりません
# Context: BIOS list status: the file has the wrong size; $expected is in KiB, $actual in bytes. Room: one line.
pce-bios-size = サイズが違います: { $expected } KiB のはずが { $actual } バイトです
# Context: BIOS list status: the file is no known boot card. Room: one line.
pce-bios-unknown = 不明なダンプです
# Context: BIOS list status: the file is another card; $found is that card's name. Room: one line.
pce-bios-mismatch = これは { $found } です

# Context: BIOS settings row: firmware of the NEC module for the Pioneer LaserActive. Product name. Room: ~44 characters.
settings-bios-slot-pce-nec-pac = LaserActive NEC PAC
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-missing = NEC PAC のファームウェアが見つかりません。
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-invalid = 検証済みの 512 KiB の NEC PAC ファームウェアイメージを選択してください。
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-region = 選択したファームウェア（{ $found }）は別の地域用です。
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-required = LD-ROM² にはこの地域用の NEC PAC ファームウェアが必要です。
# Context: Launch failure: the LaserDisc image cannot be used. Room: one line.
pce-ld-media-invalid = LD-ROM² イメージを開けませんでした。

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Cartridge section, Atari 5200 games: help above the cartridge type menu. Auto is the menu choice. Room: two lines.
settings-cartridge-help-a5200 = 「自動」はファイルについて分かっている情報を使います。ゲームが起動しない、または表示がおかしい場合は種類を選んでください。
# Context: BIOS settings row and launch-failure text: the Atari 5200 BIOS file. Room: ~32 characters.
settings-bios-slot-a5200-stock-bios = Atari 5200 純正 BIOS
# Context: BIOS settings, detail text of the Atari 5200 stock BIOS row. "Stock BIOS" is the choice of the Boot BIOS option. Room: one or two lines.
settings-bios-detail-a5200-stock-bios = 純正 BIOS モードと整合性が必要なモードで使用します。

## Game Boy Advance BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: the Game Boy Advance BIOS. Room: ~32 characters.
settings-bios-slot-gba-bios = Game Boy Advance BIOS

## Atari Jaguar and Jaguar CD (issue #718).

# Context: BIOS settings row and launch-failure text: the Jaguar console boot ROM. Room: ~32 characters.
settings-bios-slot-jag-boot = Jaguar ブートROM
# Context: BIOS settings row and launch-failure text: the Jaguar DSP wave table ROM. Room: ~32 characters.
settings-bios-slot-jag-wave = Jaguar DSP 波形ROM
# Context: BIOS settings row and launch-failure text: the retail Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios = Jaguar CD BIOS · 市販版
# Context: BIOS settings row and launch-failure text: the developer Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios-developer = Jaguar CD BIOS · 開発用
# Context: BIOS settings row and launch-failure text: the Memory Track save cartridge image. Room: ~32 characters.
settings-bios-slot-jag-memory-track = Memory Track カートリッジ
# Context: Title of the Jaguar save manager window. Room: ~28 characters.
jag-saves-title = Jaguar のセーブデータ
# Context: Settings button that opens the Jaguar save manager. Room: ~32 characters.
jag-saves-open = Jaguar のセーブデータを管理
# Context: Button in the Jaguar save manager that reads the files again. Room: ~24 characters.
jag-saves-reload = セーブデータを再読み込み
# Context: Help line under the Jaguar save images. Room: two lines.
jag-saves-backup-note = 読み込みや削除をしても、以前のファイルは名前に .bak を付けて同じ場所に残ります。
# Context: Jaguar save manager: this save has no file yet. Room: ~40 characters.
jag-saves-empty = まだ保存されていません。
# Context: Jaguar save manager: file size; $bytes is a byte count. Room: ~24 characters.
jag-saves-size = { $bytes } バイト
# Context: Jaguar save manager: a running game holds this save. Room: two lines.
jag-saves-in-use = このセーブデータを読み込んだり削除したりする前に、実行中のゲームを終了してください。
# Context: Button: copy one Jaguar save to a chosen file. Room: ~20 characters.
jag-saves-export = 書き出す
# Context: Button: replace one Jaguar save with a chosen file. Room: ~20 characters.
jag-saves-import = 読み込む
# Context: Button: delete one Jaguar save. Room: ~20 characters.
jag-saves-delete = 削除
# Context: Second press that confirms deleting a Jaguar save. Room: ~24 characters.
jag-saves-confirm-delete = 削除を確定
# Context: Name of the save memory inside the Jaguar CD unit. Room: one line.
jag-saves-cd-eeprom = CD ユニットの EEPROM(全ディスク共通)
# Context: Name of the Memory Track save cartridge memory. Room: one line.
jag-saves-memory-track = Memory Track(全ディスク共通)
# Context: Name of the save memory on a Jaguar cartridge. Room: one line.
jag-saves-cartridge = カートリッジの EEPROM
# Context: Jaguar save manager: the cartridge has no save memory. Room: one line.
jag-saves-none = このカートリッジにはセーブ用のメモリがありません。
# Context: Jaguar save manager for a disc game without the Memory Track save cartridge. Room: two lines.
jag-saves-no-memory-track = Memory Track は装着されていません。設定 → BIOS でカートリッジイメージを選び、「Memory Track」の設定を確認してください。
# Context: Jaguar save manager opened without a game. Room: two lines.
jag-saves-choose-game = カートリッジのセーブデータを管理するには、ゲームの設定を開いてください。
# Context: Import error: the chosen file has the wrong size; $expected and $found are byte counts. Room: two lines.
jag-saves-wrong-size = ファイルは { $found } バイトですが、このセーブデータには { $expected } バイト必要です。
# Context: Confirmation after exporting a Jaguar save. Room: one line.
jag-saves-exported = セーブデータを書き出しました。
# Context: Confirmation after importing a Jaguar save. Room: one line.
jag-saves-imported = セーブデータを読み込みました。
# Context: Confirmation after deleting a Jaguar save. Room: one line.
jag-saves-deleted = セーブデータを削除しました。

# Context: Global General settings toggle for loading game media into host memory.
settings-preload-game = ゲームを RAM に先読みする

# Context: Help below the game preload toggle. The budget is shared across discs.
settings-preload-game-help = 次回の起動からゲーム全体を RAM に読み込み、低速なネットワークやハードディスクによる一時停止を防ぎます。起動に時間がかかることがあります。2 GiB を超える分はプレイ中に読み込みます。

# Context: Game data notice when the preload budget runs out.
settings-preload-limit = このゲームは先読みの上限（2 GiB）を超えています。一部のデータはプレイ中に読み込みます。

# Context: Game data notice after a preload read or allocation failure.
settings-preload-unavailable = TopEmu がゲーム全体を読み込めなかったか、十分なメモリを確保できませんでした。一部のデータはプレイ中に読み込みます。
