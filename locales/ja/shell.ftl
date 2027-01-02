# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/shell.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# The product name. A term: never translated, referenced as { -product-name }.
-product-name = TopEmu

## Game menu (UX-A2): opening, the session, states and Quit.

# Context: Menu bar title of the Game menu. Room: ~10 characters.
shell-menu-game = ゲーム
# Context: Game menu item that opens the game file picker. The toolbar button says the same without the ellipsis. Room: ~24 characters.
shell-menu-open-game = ゲームを開く…
# Context: Game menu submenu that lists the consoles that start on their BIOS alone, without a game. Also heads the library systems list's context menu. Room: ~32 characters.
shell-menu-start-console = ゲームなしで本体を起動
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to the USA, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-usa = Mega LD（北米）
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to Japan, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-japan = Mega LD（日本）
# Context: Item of Start console without a game: a Neo Geo CD with no disc. Room: ~24 characters.
shell-menu-console-neo-geo-cd = Neo Geo CD
# Context: Game menu submenu, shown only with a disc drive: the tray and the discs. Room: ~16 characters.
shell-menu-disc = ディスク
# Context: Game menu item that steps the game back, as the toolbar's Rewind button does. Same text as that button. Room: ~16 characters.
shell-menu-rewind = 巻き戻し
# Context: Game menu item that turns fast-forward on or off. Same text as the toolbar button. Room: ~16 characters.
shell-menu-fast-forward = 早送り
# Context: Game menu item that saves the state to the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-save-state = ステートセーブ
# Context: Game menu item that loads the state of the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-load-state = ステートロード
# Context: Accessible description of Save state and Load state: the slot they act on. Read by screen readers only.
shell-menu-state-slot = スロット { $slot }
# Context: Game menu item that opens the state slots dialog. Room: ~24 characters.
shell-menu-state-slots = ステートスロット…
# Context: Title of the dialog that lists the state slots, with their pictures. Room: ~24 characters.
shell-slots-title = ステートスロット
# Context: Game menu item that saves a screenshot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-screenshot = スクリーンショット
# Context: Game menu item that quits the application. Room: ~24 characters.
shell-menu-quit = 終了

## Settings menu. Migrated in UX-B1.

# Context: Settings menu item that opens the global Settings window. Room: ~24 characters.
shell-menu-open-settings = 設定を開く…
# Context: Settings menu item that opens Settings on the Controls page. Same name as the page. Room: ~24 characters.
shell-menu-controls = 操作

## View menu (UX-A2).

# Context: View menu item that hides every part of the interface but the game, for screen capture (OBS and the like). Escape brings it back. Room: ~32 characters.
shell-menu-hide-interface = UI を隠す（キャプチャ用）
# Context: View menu item and command palette entry that switches to the living room, the full-screen interface for a TV and a controller (UX-D5). Room: ~24 characters.
shell-menu-living-room = リビング

## Tools menu (UX-A2).

# Context: Tools menu item that looks up fan-made ROM hacks of the running game. Never the emulator's Accuracy workarounds. Room: ~24 characters.
shell-menu-rom-hacks = ROM ハック…
# Context: Tools menu item and item of a library game's context menu. Asks for an IPS, BPS, UPS or xdelta file and starts the game with it applied. Room: ~28 characters.
shell-menu-apply-patch-file = パッチファイルを適用…
# Context: Tools menu item, shown while a patched game runs. Asks where to write a copy of the patched ROM. Room: ~28 characters.
shell-menu-export-patched-rom = パッチ適用済み ROM をエクスポート…
# Context: Tools menu item. Starts recording the player's input, with the present state of the game, to a movie file. Room: ~28 characters.
shell-menu-record-movie = ここからムービーを記録
# Context: Tooltip of the menu item shell-menu-record-movie. "Saved state" is the same thing as a save state slot. Room: two lines.
shell-menu-record-movie-help = ムービーファイルにはゲームのステートセーブが含まれます。電源投入からの記録には含まれません。
# Context: Tools menu item. Starts the running game again and records the player's input from that power-on to a movie file. Room: ~28 characters.
shell-menu-record-movie-start = 電源投入からムービーを記録
# Context: Tooltip of the menu item shell-menu-record-movie-start. "From here" is the other command, shell-menu-record-movie. Room: two lines.
shell-menu-record-movie-start-help = ムービーファイルにゲームのステートセーブは含まれません。ここからの記録には含まれます。
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: this machine has no recording. Room: two lines.
shell-movie-no-system = このゲームのムービーはまだ記録できません。
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. $part is the name of an accessory or a chip, such as "XBAND" or "Super Game Boy", and is not translated. Room: two lines.
shell-movie-no-part = { $part } を使うゲームのムービーはまだ記録できません。
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. "Accurate" is the execution profile (execution-exact). Room: two lines.
shell-movie-no-lighter = ムービーには「高精度」が必要です。ゲーム設定で「高精度」を選び、ゲームを開き直してください。
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the game uses a modem. Room: two lines.
shell-movie-no-line = モデム回線から届くデータはムービーに記録できません。
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: several consoles run together over a link cable. Room: two lines.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: cheats are on. Room: two lines.
shell-movie-no-cheats = チートがこのゲームを変更しました。代わりに電源投入から記録してください。
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the user changed the game's memory in the debugger, or used a cheat that is off now. Room: two lines.
shell-movie-no-modified = デバッガーまたはチートがこのゲームを変更しました。代わりに電源投入から記録してください。
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list, for "Record movie from power-on": the game runs from a patch or another source that is not a file alone. Room: two lines.
shell-movie-no-restart = このゲームはファイルから起動し直せません。代わりにここから記録してください。
# Context: Tools menu item while a movie records. Ends the recording and writes the file. Room: ~28 characters.
shell-menu-stop-movie = ムービーを停止して保存
# Context: Tools menu item while a movie plays. Ends the playback; the game goes on live. Room: ~28 characters.
shell-menu-stop-playback = ムービーの再生を停止
# Context: Tools menu item. Asks for a movie file and plays it on the running game. Room: ~28 characters.
shell-menu-play-movie = ムービーを再生…

## Input roll

# Context: Tools menu and title of the movie input editor.
shell-roll-title = 入力一覧
# Context: Short label in the movie input editor.
shell-roll-current = 現在のターン { $turn }
# Context: The edit invalidated the displayed machine state.
shell-roll-stale = ターンに移動してプレビューを更新
# Context: Movie end turn and number of timeline edits.
shell-roll-counts = 終了 { $end } · 再記録 { $count } 回
# Context: Writes the entire edited movie and ends the paused preview.
shell-roll-finish = ムービーを保存して閉じる
# Context: Short label in the movie input editor.
shell-roll-turn = ターン
# Context: Short label in the movie input editor.
shell-roll-show = 行を表示
# Context: Short label in the movie input editor.
shell-roll-seek = 移動
# Context: Short label in the movie input editor.
shell-roll-markers = マーカー
# Context: Short label in the movie input editor.
shell-roll-hold = 押したまま挿入
# Context: Short label in the movie input editor.
shell-roll-insert = 行を挿入
# Context: Short label in the movie input editor.
shell-roll-delete = 行を削除
# Context: Short label in the movie input editor.
shell-roll-marker = マーカー
# Context: Short label in the movie input editor.
shell-roll-set = マーカーを設定
# Context: Short label in the movie input editor.
shell-roll-remove = マーカーを削除
# Context: The input roll is waiting for a movie command to finish.
shell-roll-busy = ムービーを更新中…
# Context: Help above the editable grid. Keep the two symbols.
shell-roll-hint = ターンを選び、ボタンをクリックまたはドラッグして変更します。→ 現在のターン   ◆ キーフレーム
# Context: Column counting records other than gamepad samples.
shell-roll-others = その他のイベント
# Context: Heading above one group of gamepad buttons. Both numbers start at one.
shell-roll-pad = 本体 { $seat } · ポート { $port }
# Context: Short label in the movie input editor.
shell-roll-end = 終了
# Context: Short label in the movie input editor.
shell-roll-apply = 入力を適用
# Context: Short label in the movie input editor.
shell-roll-mouse = マウス
# Context: Short label in the movie input editor.
shell-roll-gun = 光線銃
# Context: Short label in the movie input editor.
shell-roll-paddle = パドル
# Context: Short label in the movie input editor.
shell-roll-device = コントローラー
# Context: Short label in the movie input editor.
shell-roll-keyboard = キーボード
# Context: Short label in the movie input editor.
shell-roll-buttons = ボタン
# Context: Short label in the movie input editor.
shell-roll-offscreen = 画面外
# Context: Short label in the movie input editor.
shell-roll-fire = 発射
# Context: Short label in the movie input editor.
shell-roll-held = 押下
# Context: Short label in the movie input editor.
shell-roll-reset = リセット
# Context: Short label in the movie input editor.
shell-roll-seat = 本体 { $seat }
# Context: Short label in the movie input editor.
shell-roll-field = フィールド
# Context: Help in the read-only field view of linked machines.
shell-roll-live = 最新のフィールドから順に入力を表示します。実行またはコマ送りで入力を確認できます。

## Status line chips (UX-A2).

# Context: Status line chip shown when one emulator approximation (HACK-00xx) was used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workaround = 近似処理
# Context: Compact status line label for one emulator approximation when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workaround-short = 近似
# Context: Status line chip shown when several emulator approximations (HACK-00xx) were used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workarounds = 近似処理（複数）
# Context: Compact status line label for several emulator approximations when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workarounds-short = 近似（複数）

## Quiet play (UX-A3).

# Context: Status line chip of the Player view with no game running, in place of "Ready": how many games the library lists. Room: ~16 characters.
shell-chip-game-count = { $count ->
        [0] ゲームなし
       *[other] ゲーム { $count } 本
    }
# Context: Notice over the paused game after the player asked to save the state while no completed picture exists (just after loading a state). The save is written by itself as soon as the game runs again. Room: ~60 characters.
shell-notice-save-queued = ゲーム再開時にスロット { $slot } へ保存します。
# Context: Short-lived notice after the player locked time in the compare view. Room: one or two lines.
shell-notice-lock-on = 時間を固定しました。両方のゲームは、実行、一時停止、巻き戻し、セーブを一緒に行います。
# Context: Short-lived notice after time was unlocked in the compare view. Room: one line.
shell-notice-lock-off = 時間の固定を解除しました。それぞれのゲームが独立して動きます。
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-saved = 両方の画面: スロット { $slot } にセーブしました
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-loaded = 両方の画面: スロット { $slot } をロードしました
# Context: Notice when Apply patch file failed; $error is one sentence saying why, sometimes technical and in English. Room: one or two lines.
shell-notice-patch-failed = パッチを適用できませんでした。{ $error }
# Context: The reason in shell-notice-patch-failed when the game is a disc, a PC-FX program or a Neo Geo set. Room: one or two lines.
shell-notice-patch-not-one-rom = 対象は 1 つの ROM ファイルのゲームです。ディスクや Neo Geo のセットには使えません。
# Context: The reason in shell-notice-patch-failed when the patched ROM equals the original. "It" is the patch. Room: one line.
shell-notice-patch-no-change = このゲームは変更されません。
# Context: Notice after a game started with a patch that holds no checksum, such as IPS. Room: two lines.
shell-notice-patch-unchecked = このパッチは正しい ROM かどうかを確認できません。ゲームが正しく動かない場合は、別のバージョンを試してください。
# Context: Short-lived notice after Export patched ROM wrote the file; $file is its name. Room: one line.
shell-notice-patched-rom-exported = { $file } をエクスポートしました
# Context: Notice when the file chosen for Export patched ROM is the unpatched game itself, which is never overwritten. Room: one or two lines.
shell-notice-patched-rom-original = 別のファイルを選んでください。これは元のゲームです。
# Context: Notice when Export patched ROM ended without a result. Room: one or two lines.
shell-notice-patched-rom-stopped = パッチ適用済み ROM は保存されませんでした。エクスポートが中断されました。
# Context: Notice after a movie recording ended; $file is the file name. Room: one or two lines.
shell-notice-movie-saved = ムービーを保存しました: { $file }
# Context: Error when a movie recording could not be written; $error is the reason. Room: one or two lines.
shell-notice-movie-not-saved = ムービーは保存されませんでした: { $error }
# Context: Error when the game refuses to record or play a movie, or refuses a command during one; $reason is an English phrase. Room: one or two lines.
shell-notice-movie-refused = ムービー: { $reason }
# Context: Title of the dialog when a movie stops before its end. Room: ~40 characters.
shell-notice-movie-stopped = ムービーが停止しました
# Context: Notice at the end of a movie that matched everywhere. Room: one line.
shell-notice-movie-reproduced = ムービーが終了しました。ゲームは一致しました。
# Context: Notice at the end of a movie; $turn is the field of the first difference. Room: one line.
shell-notice-movie-ended-diverged = ムービーが終了しました。最初の相違はフィールド { $turn } です。
# Context: Notice at the end of a movie that could not be confirmed. Room: one line.
shell-notice-movie-ended-unchecked = ムービーが終了しました。結果は確認されていません。
# Context: Follows the notice at the end of a movie. The game runs without the save file. Room: two lines.
shell-notice-movie-go-on = 再開するとそのまま遊べます。セーブファイルは、ゲームをもう一度起動するまで使われません。
# Context: Dialog line when the game went another way than the movie, seen at field $turn. Room: one line.
shell-notice-movie-diverged = フィールド { $turn } で、ゲームがムービーと一致しません。
# Context: Dialog line; $turn is the last field where game and movie agreed. Room: one line.
shell-notice-movie-last-match = 最後に一致したのはフィールド { $turn } です。
# Context: Dialog line when game and movie never agreed. Room: one line.
shell-notice-movie-never-matched = 一度も一致しませんでした。
# Context: Dialog line after the one that says when game and movie last matched. $profile is the name of an execution profile, such as execution-exact. Room: one line.
shell-notice-movie-profile = ムービーは「{ $profile }」プロファイルで記録されました。
# Context: Last dialog line: what resuming does. Room: one line.
shell-notice-movie-diverged-go-on = 再開すると、残りを比較せずに再生します。
# Context: Dialog line when the game refused an input of the movie at field $turn; $error is technical. Room: two lines.
shell-notice-movie-event-refused = フィールド { $turn } で、ゲームがムービーの入力を拒否しました: { $error }
# Context: Reason why a movie cannot play on the running game. Room: one line.
shell-notice-movie-not-here = このゲームではムービーを再生できません
# Context: Reason why a movie does not play on the running Magnavox Odyssey game: another game card was in the console. Room: one line.
shell-notice-movie-other-card = このムービーは別のカードで記録されています
# Context: Reason why a file does not open as a movie; $error is technical. Room: one line.
shell-notice-movie-unreadable = ファイルはムービーとして読み込めません ({ $error })
# Context: Notice after something failed while time was locked; $error is the technical reason in English. Room: one or two lines.
shell-notice-both-failed = 両方の画面: 実行できませんでした。{ $error }
# Context: Title of a dialog: locking or unlocking time was not possible. Room: one line.
shell-notice-lock-refused-title = 時間の固定を切り替えられませんでした
# Context: Dialog text: why time cannot be locked. Hardcore is the achievements mode without save states. Room: one or two lines.
shell-notice-lock-hardcore = 先に Hardcore をオフにしてください。同じ時間軸の 2 つのゲームは実績の対象になりません。
# Context: Dialog text: why time cannot be locked; $title is a game's name. Room: one or two lines.
shell-notice-lock-media = 「{ $title }」は、このモードでは再起動できないメディアまたはコアを使用しています。
# Context: Dialog text: why time cannot be locked or unlocked now; $title is a game's name. Room: one or two lines.
shell-notice-lock-no-state = 「{ $title }」の現在の位置を保持できませんでした。少し動かしてから、もう一度お試しください。
# Context: Short-lived notice when an Atari 5200 game starts on the built-in open BIOS because the original one is not available. Room: one or two lines.
shell-notice-a5200-open-bios = 純正 BIOS が利用できないため、内蔵の Atari 5200 オープン BIOS を使用します。
# Context: Short-lived notice when the player opens an archive that holds several games and the first one starts; $title is that game's name. Room: two lines.
shell-notice-archive-first = 「{ $title }」を起動しました。このアーカイブに含まれる複数のゲームの最初の 1 本です。ほかのゲームを選ぶには、フォルダーをライブラリに追加してください。

## Quick menu and background session (UX-A4).

# Context: Game menu item that keeps the running game alive and paused and shows the library in front of it. Also the quick menu's last item. Room: ~24 characters.
shell-menu-back-to-library = ライブラリに戻る
# Context: Game menu item, in place of Back to library while a game waits behind the library: brings it back in front. Room: ~24 characters.
shell-menu-return-to-game = ゲームに戻る
# Context: Title of the quick menu that Escape or the controller's Guide button opens over the paused game. Room: ~24 characters.
shell-quick-menu-title = クイックメニュー
# Context: Quick menu item that closes the menu and lets the game run again. Room: ~24 characters.
shell-quick-menu-resume = 再開
# Context: Quick menu item that restarts the game, as the console's reset button does. Room: ~24 characters.
shell-quick-menu-reset = リセット
# Context: Quick menu item that opens the Settings window over the game. Room: ~24 characters.
shell-quick-menu-settings = 設定
# Context: Line in the quick menu while the game finishes its picture and pauses, before the items appear (a fraction of a second). Room: ~32 characters.
shell-quick-menu-pausing = ゲームを一時停止中…
# Context: Line in the quick menu after Save state was chosen when no completed picture existed: the save is written as soon as the game runs again. Room: ~40 characters.
shell-quick-menu-save-queued = 再開時に保存します
# Context: Controller hint at the foot of the quick menu, after the D-pad's name or glyph: moving between items. Room: ~10 characters.
shell-quick-menu-hint-move = 移動
# Context: Controller hint at the foot of the quick menu, after the South button's glyph: choosing the selected item. Room: ~10 characters.
shell-quick-menu-hint-select = 決定
# Context: Controller hint at the foot of the quick menu, after the East button's glyph: closing the menu and playing on. Room: ~10 characters.
shell-quick-menu-hint-resume = 再開
# Context: What a screen reader says for one controller hint of the quick menu; $control is the control named by its position ("South button"), $action one of the hint words above. Read by screen readers only.
shell-quick-menu-hint = { $control }: { $action }
# Context: Label at the start of the strip on top of the library while a game waits behind it, before the game's title. Room: ~16 characters.
shell-now-playing = プレイ中
# Context: Button of the Now playing strip that brings the waiting game back in front. Room: ~12 characters.
shell-now-playing-resume = 再開
# Context: Button of the Now playing strip that ends the waiting game, as Game > Stop does. Room: ~12 characters.
shell-now-playing-stop = 停止
# Context: What a screen reader says for the Now playing strip; $title is the waiting game's title. Read by screen readers only.
shell-now-playing-region = プレイ中: { $title }

## Help menu. Migrated in UX-B1.

# Context: Help menu item that opens the About dialog. Room: ~24 characters.
shell-menu-about = { -product-name } について

## Audio output notices (UX-A9).

# Context: Notice when the chosen audio output device cannot be opened; $device is its name; $error is the system's reason. Room: one line.
shell-audio-device-fallback = { $device } は使用できません（{ $error }）。システムの既定のデバイスで再生します。
# Context: Notice when the chosen audio output device is unplugged while playing; $device is its name. Room: one line.
shell-audio-device-unplugged = { $device } が切断されました。システムの既定のデバイスに切り替えました。
# Context: Notice when the chosen audio driver does not start; $driver is its name; $error is SDL's reason. Room: one line.
shell-audio-driver-failed = オーディオドライバー { $driver } を開始できませんでした（{ $error }）。自動選択のドライバーを使用します。
# Context: Notice when an audio output change is made while the Music editor owns the output. Room: one line.
shell-audio-change-after-music = オーディオ出力は「ミュージック」を閉じると切り替わります。
# Context: Notice when the audio output cannot be reopened after a change; $error is the system's reason. Room: one line.
shell-audio-reopen-failed = オーディオ出力を開き直せませんでした: { $error }

## Command palette (UX-A6).

# Context: Title of the command palette, the searchable list of commands that Ctrl+K (⌘K on macOS) opens over the window. Room: ~24 characters.
shell-palette-title = コマンドパレット
# Context: Accessible name of the command palette's search box. Read by screen readers only.
shell-palette-search = コマンドを検索
# Context: Placeholder text in the empty search box of the command palette. Room: ~40 characters.
shell-palette-search-hint = 入力してコマンドを絞り込む
# Context: Line in the command palette when no command matches the search text. Room: ~32 characters.
shell-palette-empty = 一致するコマンドはありません
# Context: Keyboard hint at the foot of the command palette. Room: one line.
shell-palette-hint = 上下で移動、Enter で実行、Esc で閉じる
# Context: Section name at the right of a command palette row, and searched with it: the Game menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-game = ゲーム
# Context: Section name at the right of a command palette row: the Settings menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-settings = 設定
# Context: Section name at the right of a command palette row: the View menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-view = 表示
# Context: Section name at the right of a command palette row: the Tools menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-tools = ツール
# Context: Section name at the right of a command palette row: the Debug menu's commands (Developer view only). Same as the menu title. Room: ~10 characters.
shell-palette-section-debug = デバッグ
# Context: Section name at the right of a command palette row: the Help menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-help = ヘルプ
# Context: Command palette row that chooses a cassette recording for the Atari 2600 Supercharger. Same as the Game menu item. Room: ~32 characters.
shell-palette-open-tape = テープを開く…
# Context: Command palette row that opens the Neo Geo memory card and cabinet manager. Same as the Game menu item. Room: ~32 characters.
shell-palette-neo-geo-manager = メモリーカードと筐体…
# Context: Command palette row that opens the RetroAchievements drawer. Same as the Game menu item. Room: ~32 characters.
shell-palette-achievements = 実績
# Context: Command palette row that ends the running game, as Game > Stop does. Room: ~32 characters.
shell-palette-stop = 停止
# Context: Command palette row that opens Settings on the BIOS page. Same as the Settings menu item. Room: ~32 characters.
shell-palette-bios = BIOS…
# Context: Command palette row that opens the settings of the running or selected game. Same as the Settings menu item. Room: ~32 characters.
shell-palette-game-settings = ゲームの設定…
# Context: Command palette row that scans the library folders again. Same as the View menu item. Room: ~32 characters.
shell-palette-refresh-library = ライブラリを更新
# Context: Command palette row that shows or hides the toolbar, as the View menu's Toolbar check box does. Room: ~32 characters.
shell-palette-toolbar = ツールバーの表示切り替え
# Context: Command palette row that shows or hides the cheats panel, as the View menu's Cheats check box does. Room: ~32 characters.
shell-palette-cheats = チートの表示切り替え
# Context: Command palette row, Developer view only, that shows or hides the performance panel, as the View menu's Performance check box does. Room: ~40 characters.
shell-palette-performance-panel = パフォーマンスパネルの表示切り替え
# Context: Command palette row that enters or leaves fullscreen. Same as the View menu item. Room: ~32 characters.
shell-palette-fullscreen = フルスクリーン
# Context: Command palette row that turns integer scaling of the picture on or off. Same as the View menu item. Room: ~32 characters.
shell-palette-integer-scaling = 整数倍拡大
# Context: View menu item and command palette row: opens the window for the player's own image over the picture of the game, like the plastic sheets once put on a television. Room: ~32 characters.
shell-menu-screen-overlay = 画面オーバーレイ…
# Context: Command palette row, shown only while the shader is off after a failure, that tries the chosen shader again. Room: ~32 characters.
shell-palette-retry-shader = シェーダーを再び有効にする
# Context: Command palette row, Developer view only, that opens the Music editor. Same as the Tools menu item. Room: ~32 characters.
shell-palette-music = ミュージック
# Context: Command palette row, Developer view only, that chooses a second game to run beside the current one. Same as the Tools menu item. Room: ~40 characters.
shell-palette-compare = 別のゲームと比較…
# Context: Command palette row, shown while two games are compared, that ends the comparison. Same as the Tools menu item. Room: ~32 characters.
shell-palette-leave-compare = 比較を終了
# Context: Command palette row, Developer view only, that records 120 seconds of performance data. Same as the Debug menu item. Room: ~40 characters.
shell-palette-record-performance = パフォーマンスを記録（120 秒）
# Context: Command palette row, Developer view only, shown while a performance recording runs: it stops the recording. Room: ~40 characters.
shell-palette-stop-recording = パフォーマンスの記録を停止
# Context: Command palette row, Developer view only, that opens the debugger workspace beside the game. Same as the Debug menu item. Room: ~32 characters.
shell-palette-open-debugger = デバッガーを開く
# Context: Command palette row, Developer view only, shown while the debugger workspace is open: it closes it. Room: ~32 characters.
shell-palette-close-debugger = デバッガーを閉じる
# Context: Command palette row, Developer view only, that opens the debugger with one layout preset; $preset is the preset's name (Debug, Graphics or Audio, below). Room: ~40 characters.
shell-palette-debugger-preset = デバッガーのレイアウト: { $preset }
# Context: Command palette row, Developer view only, that opens a memory window. Same as the Debug menu item. Room: ~32 characters.
shell-palette-memory = メモリ
# Context: Command palette row, Developer view only, that opens the event viewer. Same as the Debug menu item. Room: ~32 characters.
shell-palette-event-viewer = イベントビューアー
# Context: Command palette row, Developer view only, shown while the event viewer is open: it closes it. Room: ~32 characters.
shell-palette-close-event-viewer = イベントビューアーを閉じる
# Context: Command palette row, Developer view only, that turns integrity mode on (no debugger, no state edits). Same as the Debug menu item. Room: ~32 characters.
shell-palette-integrity-on = 整合性モードを有効にする
# Context: Command palette row, Developer view only, shown while integrity mode is on: it turns it off. Room: ~32 characters.
shell-palette-integrity-off = 整合性モードを無効にする
# Context: Command palette row in the Player view that switches to the Developer view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-on = 開発者ツールを表示
# Context: Command palette row in the Developer view that switches back to the Player view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-off = 開発者ツールを隠す

## Debugger layout presets (UX-A6).

# Context: Label before the three layout preset buttons at the top of the debugger workspace, and the accessible name of the group. Room: ~12 characters.
shell-debugger-layout = レイアウト
# Context: Debugger button that steps a Jaguar GPU branch and its delay slot.
shell-debugger-step-delay-slot = 分岐と遅延スロットを実行
# Context: Debugger layout preset button: the CPU workspace (registers, memory, listing, breakpoints). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-debug = デバッグ
# Context: Debugger layout preset button: the graphics viewers (raster, sprite chip, video hardware). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-graphics = 画像
# Context: Debugger layout preset button: the sound chip viewers. Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-audio = 音声
# Context: Tooltip of the Debug layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-debug-description = レジスタ、メモリ、逆アセンブル表示、ブレークポイント（プログラムカウンタに追従）
# Context: Tooltip of the Graphics layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-graphics-description = このシステムのビデオチップのビューアー（ラスター、スプライト、タイル）
# Context: Tooltip of the Audio layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-audio-description = このシステムのサウンドチップのビューアー

## Menu bar titles and the remaining menu items (UX-B1).

# Context: Menu bar title of the Settings menu. Room: ~10 characters.
shell-menu-settings = 設定
# Context: Menu bar title of the View menu. Room: ~10 characters.
shell-menu-view = 表示
# Context: Menu bar title of the Tools menu. Room: ~10 characters.
shell-menu-tools = ツール
# Context: Menu bar title of the Debug menu, Developer view only. Room: ~10 characters.
shell-menu-debug = デバッグ
# Context: Menu bar title of the Help menu. Room: ~10 characters.
shell-menu-help = ヘルプ
# Context: Menu bar title of the Console menu, shown while an Atari 2600 or 7800 runs: its console switches. Room: ~10 characters.
shell-menu-console = 本体
# Context: Game menu item and toolbar button that pauses the running game. Same text in both. Room: ~12 characters.
shell-menu-pause = 一時停止
# Context: Game menu item and toolbar button that lets the paused game run again. Same text in both. Room: ~12 characters.
shell-menu-resume = 再開
# Context: Game menu item and toolbar button, in place of Reset while an Atari 2600 or 7800 runs: turns the console off and on. Also the first button of the console switches bar. Room: ~12 characters.
shell-menu-power = 電源
# Context: Game menu submenu, shown for a 32X cartridge or a game paired with a Mega CD disc: the disc that plays with it. Room: ~24 characters.
shell-menu-mega-cd-pairing = Mega CD の組み合わせ
# Context: Game menu submenu for a cartridge that can play with a companion disc. Room: ~24 characters.
shell-menu-companion-disc = 組み合わせるディスク
# Context: Game menu item, Mega CD and PC Engine: reads the console's backup RAM from a file. Room: ~24 characters.
shell-menu-import-backup-ram = バックアップ RAM を読み込む…
# Context: Game menu item, Mega CD and PC Engine: writes the console's backup RAM to a file. Room: ~24 characters.
shell-menu-export-backup-ram = バックアップ RAM を書き出す…
# Context: Game menu item, PC Engine: reads the Tennokoe Bank save card from a file. Room: ~32 characters.
shell-menu-import-tennokoe-bank = 天の声バンクを読み込む…
# Context: Game menu item, PC Engine: writes the Tennokoe Bank save card to a file. Room: ~32 characters.
shell-menu-export-tennokoe-bank = 天の声バンクを書き出す…
# Context: Game menu item, PC Engine: reads the Memory Base 128 from a file. Room: ~32 characters.
shell-menu-import-memory-base = メモリーベース128を読み込む…
# Context: Game menu item, PC Engine: writes the Memory Base 128 to a file. Room: ~32 characters.
shell-menu-export-memory-base = メモリーベース128を書き出す…
# Context: Game menu item, GBA e-Reader only: reads a card file and swipes it; e-Reader is the product name. Room: ~24 characters.
shell-menu-scan-ereader-card = カードeのカードを読み込む…
# Context: Game menu and command palette item: shows which memory card is in each slot of the console. Room: ~24 characters.
shell-menu-memory-cards = メモリーカード…
# Context: Heading of the memory cards of a game, in the Saves tab and as a window title. Room: ~24 characters.
memory-cards-title = メモリーカード
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the card that all games of the console share in this slot. Room: ~28 characters.
memory-cards-shared = 共有カード
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the shared card of another slot; $slot is its name, such as "Memory card slot 2". Room: ~40 characters.
memory-cards-shared-of = 共有カード · { $slot }
# Context: Memory cards of a game (Saves tab and the window over the game): choice, nothing in the slot. Room: ~28 characters.
memory-cards-none = カードなし
# Context: Memory cards of a game (Saves tab and the window over the game): choice, makes an empty card and puts it in. Room: ~28 characters.
memory-cards-new = このゲーム用の新しいカード
# Context: Memory cards of a game (Saves tab and the window over the game): shown in place of a title when the chosen card is not known. Room: ~28 characters.
memory-cards-missing = 不明なカード
# Context: Memory cards of a game (Saves tab and the window over the game): a card without a title; $number is an 8-digit hexadecimal identifier. Room: ~28 characters.
memory-cards-numbered = カード { $number }
# Context: Memory cards of a game (Saves tab and the window over the game): button, reads a card from a file and puts it in. Room: ~14 characters.
memory-cards-import = 読み込む…
# Context: Memory cards of a game (Saves tab and the window over the game): button, writes a copy of the card to a file. Room: ~14 characters.
memory-cards-export = 書き出す…
# Context: Memory cards of a game (Saves tab and the window over the game): below a new card, which the game or the console formats. Room: one line.
memory-cards-unformatted = 新しいカードです。まだ何も保存されていません。
# Context: Memory cards of a game (Saves tab and the window over the game): how full the card is; $used and $free are counts of blocks, the unit of the console. Room: one line.
memory-cards-blocks = ブロック: 使用 { $used }、空き { $free }
# Context: Memory cards of a game (Saves tab and the window over the game): one save on the card; $title is the name that its game gave it, $blocks its size in blocks. Room: one line, cut at the end.
memory-cards-file = { $title } · { $blocks }
# Context: Memory cards of a game (Saves tab): button, deletes the chosen save from the card after a question. Room: ~14 characters.
memory-cards-delete = 削除…
# Context: Memory cards of a game (Saves tab): button, copies the chosen save to the card named above it. Room: ~14 characters.
memory-cards-copy = コピー
# Context: Memory cards of a game (Saves tab): button, moves the chosen save to the card named above it after a question. Room: ~14 characters.
memory-cards-move = 移動…
# Context: Memory cards of a game (Saves tab): label of the list of cards that the chosen save can be copied or moved to. Room: ~28 characters.
memory-cards-other-card = コピー・移動先
# Context: Memory cards of a game (Saves tab): asked before a save is deleted; $title is the name of the save. Room: a paragraph.
memory-cards-delete-question = このカードから「{ $title }」を削除しますか？先にカード全体のコピーがバックアップに保存されます。
# Context: Memory cards of a game (Saves tab): button that deletes the save, below memory-cards-delete-question. Room: ~14 characters.
memory-cards-delete-confirm = 削除
# Context: Memory cards of a game (Saves tab): asked before a save is moved; $title is the name of the save, $card the title of the other card. Room: a paragraph.
memory-cards-move-question = 「{ $title }」を「{ $card }」に移動しますか？このカードからはなくなります。先に両方のカードのコピーがバックアップに保存されます。
# Context: Memory cards of a game (Saves tab): button that moves the save, below memory-cards-move-question. Room: ~14 characters.
memory-cards-move-confirm = 移動
# Context: Memory cards of a game (Saves tab): message after a save was deleted. Room: one line.
memory-cards-file-deleted = セーブを削除しました
# Context: Memory cards of a game (Saves tab): message after a save was copied. Room: one line.
memory-cards-file-copied = セーブをコピーしました
# Context: Memory cards of a game (Saves tab): message after a save was moved. Room: one line.
memory-cards-file-moved = セーブを移動しました
# Context: Memory cards of a game (Saves tab): message, the card is in the console of a game that runs, so it does not change. Room: a paragraph.
memory-cards-busy = 実行中のゲームがこのカードを使っています。ゲームを閉じてからもう一度試してください。
# Context: Memory cards of a game (Saves tab): message, the card changed since its saves were listed. Room: a paragraph.
memory-cards-file-gone = このセーブはもうカードにありません。一覧をもう一度確認してください。
# Context: Memory cards of a game (Saves tab): message, the other card has a save with the same name. Room: a paragraph.
memory-cards-file-there = もう一方のカードには同じセーブがあります。先にそちらを削除してください。
# Context: Memory cards of a game (Saves tab): message, a card is new, and a game or the console formats it at the first save. Room: a paragraph.
memory-cards-file-new-card = もう一方のカードは新品です。先にゲームからセーブしてフォーマットしてください。
# Context: Memory cards of a game (Saves tab): message, the save does not fit; $needed and $free are counts of blocks, the unit of the console. Room: a paragraph.
memory-cards-file-full = もう一方のカードの空きが足りません。このセーブには { $needed } ブロック必要ですが、空きは { $free } ブロックです。
# Context: Memory cards of a game (Saves tab): message, the card or the save on it is damaged, so nothing was changed. Room: a paragraph.
memory-cards-file-damaged = カードまたはこのセーブが壊れているため、何も変更しませんでした。
# Context: Memory cards of a game (Saves tab and the window over the game): the card's own file does not have the size of a card. Room: a paragraph.
memory-cards-damaged = このカードは使えません。ファイルのサイズが正しくありません。
# Context: Memory cards of a game (Saves tab and the window over the game): the stored choice for the slot cannot be read. Room: a paragraph.
memory-cards-setting = このスロットに選んだカードが不明です。別のカードを選んでください。
# Context: Memory cards of a game (Saves tab and the window over the game): message, the chosen card is already in another slot; $slot is that slot's name. Room: a paragraph.
memory-cards-in-use = このカードはすでに「{ $slot }」に入っています。1枚のカードは1つのスロットにしか入りません。
# Context: Memory cards of a game (Saves tab and the window over the game): message, the running console did not take the card; $slot is the slot's name. Room: a paragraph.
memory-cards-refused = 「{ $slot }」のカードを交換できませんでした。
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has another size than a card; $found and $expected are counts of bytes. Room: a paragraph.
memory-cards-import-size = このファイルは、この本体用のメモリーカードではありません。{ $found } バイトですが、カードは { $expected } バイトです。
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has the size of a card and other contents. Room: a paragraph.
memory-cards-import-other = このファイルは、この本体用のメモリーカードではありません。サイズは正しいですが、内容がカードではありません。
# Context: Memory cards of a game (Saves tab and the window over the game): message after a copy of the card was written. Room: one line.
memory-cards-exported = メモリーカードを書き出しました
# Context: Memory cards of a game (Saves tab and the window over the game): message, the copy cannot go into the folder of the program's own saves. Room: a paragraph.
memory-cards-export-live = セーブ用以外のフォルダーを選んでください。そこには TopEmu が使用中のカードがあります。
# Context: Memory cards of a game (Saves tab and the window over the game): message, a copy was asked for a slot without a card, or with a card that has no file yet. Room: a paragraph.
memory-cards-export-empty = このスロットには書き出すカードがないか、まだ何も保存されていません。
# Context: Message: a state was saved with other memory cards in the console; $number is the state's slot. Room: a paragraph.
memory-cards-state = スロット { $number } は、本体に別のメモリーカードが入った状態で保存されました。
# Context: Message: a state was saved while a memory card slot was empty; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-empty = スロット { $number } は「{ $slot }」にカードがない状態で保存されました。カードを抜いてから、もう一度読み込んでください。
# Context: Message: a state was saved with another memory card; $number is the state's slot, $card the title of the card, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-other = スロット { $number } は「{ $slot }」に「{ $card }」が入った状態で保存されました。そのカードを入れてから、もう一度読み込んでください。
# Context: Message: a state was saved with a memory card that is no longer there; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-missing = スロット { $number } は、「{ $slot }」に今はないカードが入った状態で保存されました。
# Context: Button below memory-cards-state-other: puts that memory card in and loads the state. Room: ~24 characters.
memory-cards-state-put-in = 挿入してロード
# Context: Button below memory-cards-state-empty: takes the memory card out and loads the state. Room: ~24 characters.
memory-cards-state-take-out = 取り出してロード
# Context: Game menu and command palette item: shows the clock that the console or the cartridge keeps. Room: ~24 characters.
shell-menu-clock = 時計…
# Context: Title of the Clock window over a game: the clock that the console or the cartridge keeps. Room: ~24 characters.
clock-title = 時計
# Context: Clock window over a game: in place of the date, when the clock holds no real date. Room: ~32 characters.
clock-no-date = 有効な日付なし
# Context: Clock window over a game: a length of time, or a clock that counts days instead of a date. $days is a count, $time hours, minutes and seconds such as 04:05:06. Room: ~32 characters.
clock-span = { $days }日 { $time }
# Context: Clock window over a game: where the date came from when the game started. $source is host (the time of this computer), fixed (the fixed date of the settings) or entered (a date typed by the player). Room: one line.
clock-source =
    { $source ->
        [host] 開始時：このコンピューターの時刻
        [fixed] 開始時：固定の日付
       *[entered] 開始時：入力した日付
    }
# Context: Clock window over a game: how long the game was closed, which its saved clock caught up at the start; $span is clock-span. Room: one line.
clock-away = 開始時に進めた時間：{ $span }
# Context: Clock window over a game: button, sets the clock to the time of this computer. Room: ~32 characters.
clock-set-now = 現在時刻に合わせる
# Context: Clock window over a game: label of the field where the player types a date and a time. Room: ~32 characters.
clock-set-label = 日付と時刻
# Context: Clock window over a game: button beside that field, sets the clock to the typed date. Room: ~14 characters.
clock-set = 合わせる
# Context: Clock window over a game: below the field when it does not hold a date; $example is a date in the form that the field takes. Room: one line.
clock-set-form = { $example } の形で日付を入力してください
# Context: Clock window over a game: label of the number and the unit of time to advance the clock by. Room: ~32 characters.
clock-advance-label = 進める時間
# Context: Clock window over a game: button, moves the clock ahead by that time. Room: ~14 characters.
clock-advance = 進める
# Context: Clock window over a game: choice of the unit beside the number to advance by. $unit is minutes, hours or days. Room: ~12 characters.
clock-unit =
    { $unit ->
        [minutes] 分
        [hours] 時間
       *[days] 日
    }
# Context: Clock window over a game: message, the running game did not take the change: a movie plays, or the session allows no changes. Room: a paragraph.
clock-refused = 時計を変更できませんでした。ムービーの再生中か、このセッションの規則で許可されていません。
# Context: Message after a start: the clock of this computer is earlier than at the last save, so the clock of the game did not move. Room: a paragraph.
clock-notice-went-back = このコンピューターの時計は、前回のセーブ時より前を指しています。ゲームの時計は元の時刻から続きます。
# Context: Message after a start: the save has a clock but does not say when it was written. "Clock" is the title of the window. Room: a paragraph.
clock-notice-no-stamp = このセーブデータには保存した時刻がないため、ゲームの時計は自身の日付から続きます。「ゲーム」→「時計」で現在時刻に合わせられます。
# Context: Game menu and command palette item, only while the saves of the game no longer reach their file: writes the present ones to it. save-detached-loaded and save-detached-replaced quote it. Room: ~28 characters.
shell-menu-keep-saves = このセーブを残す
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: nothing is in it yet. Room: one line.
console-memory-new = 新品の状態です。まだ何も保存されていません。
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: what it is. Room: two lines.
console-memory-shared = 本体が保持するメモリーです。すべてのゲームで共有されます。
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, asks before it erases. Room: ~20 characters.
console-memory-reset = 初期化…
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: the question before the reset, above console-memory-confirm and console-memory-cancel. Room: a paragraph.
console-memory-question = この本体がすべてのゲームのために保持している内容を消去しますか？コピーはバックアップに残ります。カートリッジ、カード、ステートのセーブは消えません。
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, erases it. Room: ~14 characters.
console-memory-confirm = 消去
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, leaves it as it is. Room: ~14 characters.
console-memory-cancel = キャンセル
# Context: Message after the memory of a console was erased. Room: one line.
console-memory-done = 本体のメモリーを初期化しました
# Context: Message: the memory of a console cannot be erased while a game runs on it. Room: a paragraph.
console-memory-in-use = 実行中のゲームがこのメモリーを使っています。ゲームを閉じてから、もう一度試してください。
# Context: Help menu check item that switches between the Player and the Developer view. Room: ~24 characters.
shell-menu-developer-tools = 開発者ツール
# Context: What a screen reader says about the Developer tools check item. Read by screen readers only.
shell-menu-developer-tools-description = デバッガー、コマ送り、ビューアー、開発者ツールを表示します。
# Context: Shortcut column of the View menu's Hide interface item: Escape brings the interface back. Room: ~12 characters.
shell-menu-hide-interface-shortcut = Esc で解除
# Context: What a screen reader says about the Hide interface item. Read by screen readers only.
shell-menu-hide-interface-description = キャプチャ用に UI を隠します。Esc キーで元に戻ります。
# Context: View menu check item that shows or hides the toolbar. Room: ~16 characters.
shell-menu-toolbar = ツールバー
# Context: View menu, why the Toolbar check item is ticked and cannot be changed in fullscreen: tooltip and accessible description. Room: one line.
shell-menu-toolbar-fullscreen = フルスクリーンでは、ツールバーは常にメニューバーと一緒に表示されます。
# Context: View menu check item that shows or hides the cheats panel. Room: ~16 characters.
shell-menu-cheats = チート
# Context: View menu check item, Developer view only, that shows or hides the performance panel. Room: ~16 characters.
shell-menu-performance = パフォーマンス
# Context: Game menu submenu for local link cable sessions.
shell-menu-link-consoles = 本体を通信接続
# Context: Command palette action. $console is the console name. Room: ~30 characters.
shell-palette-link-console = { $console }を通信接続
# Context: Game menu item that links two Game Gears by their link cable, each with a cartridge. Room: ~24 characters.
shell-menu-link-game-gears = Game Gear を 2 台接続
# Context: Game menu submenu while two Game Gears are linked: which one's sound plays. Room: ~16 characters.
shell-menu-audio-focus = 音声の出力先
# Context: Radio item of Audio focus: the sound of the left Game Gear. Room: ~24 characters.
shell-menu-game-gear-a-left = Game Gear A（左）
# Context: Radio item of Audio focus: the sound of the right Game Gear. Room: ~24 characters.
shell-menu-game-gear-b-right = Game Gear B（右）
# Context: View menu submenu while two Game Gears are linked: which screens are shown. Room: ~24 characters.
shell-menu-game-gear-screens = Game Gear の画面
# Context: Radio item of Game Gear screens: both screens next to each other. Room: ~24 characters.
shell-menu-side-by-side = 横に並べる
# Context: Radio item of Game Gear screens: the left Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-a-only = Game Gear A のみ
# Context: Radio item of Game Gear screens: the right Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-b-only = Game Gear B のみ
# Context: View menu submenu, enabled while a 32X game runs: which pictures the window shows. Room: ~24 characters.
shell-menu-mars-view = 32X の映像表示
# Context: Radio item of 32X video view: the mixed picture, as a TV shows it. Room: ~24 characters.
shell-mars-view-composite = 合成
# Context: Radio item of 32X video view: the Mega Drive's own layer alone. Room: ~24 characters.
shell-mars-view-mega-drive = Mega Drive のみ
# Context: Radio item of 32X video view: the 32X's own layer alone. Room: ~24 characters.
shell-mars-view-mars = 32X のみ
# Context: Radio item of 32X video view: the Mega Drive and 32X layers next to each other. Room: ~24 characters.
shell-mars-view-side-by-side = 横に並べる
# Context: Check item of 32X video view, shown with the side-by-side view: adds the mixed picture as a third pane. Room: ~32 characters.
shell-mars-view-composite-pane = 横に並べる＋合成
# Context: Caption painted over the third pane of the 32X side-by-side view: the mixed picture. The other panes say Mega Drive and 32X, never translated. Room: ~12 characters.
shell-mars-pane-composite = 合成
# Context: Line in the middle of the game area until the game draws its first picture. Room: one line.
shell-waiting-first-frame = 最初のフレームを待っています…
# Context: Line under Record performance in the Debug menu and in the performance panel while recording; $seconds is the time recorded so far, of 120. Room: ~16 characters.
shell-recording-progress = ● { $seconds } 秒 / 120 秒

## Mouse and keyboard capture (UX-B1).

# Context: Menu bar title while the emulated mouse holds the pointer. Room: ~16 characters.
shell-menu-mouse-captured = マウス取り込み中
# Context: Menu bar title of the mouse menu while a game with a mouse runs and the pointer is free. Room: ~16 characters.
shell-menu-mouse-input = マウス入力
# Context: Help line in the mouse menu while the pointer is captured. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-release-help = Ctrl+Shift+M でマウスを解放します。
# Context: Help line in the mouse menu while the pointer is free. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-capture-help = Ctrl+Shift+M でこのウィンドウにマウスを取り込みます。
# Context: Help line in the mouse menu: how the emulated mouse's buttons map. Mega Mouse is a product name. Room: a short paragraph.
shell-mouse-buttons-help = 左クリックと右クリックがマウスのボタンです。Mega Mouse では中クリックも使います。どのパッドも Enter キーを使っていなければ、Enter で Start を押します。
# Context: Mouse menu item that gives the pointer back to the desktop. Room: ~24 characters.
shell-menu-release-mouse = マウスを解放
# Context: Mouse menu item that gives the pointer to the emulated mouse. Room: ~24 characters.
shell-menu-capture-mouse = マウスを取り込む
# Context: Menu bar title while the emulated Mega Drive keyboard holds the keyboard. Room: ~20 characters.
shell-menu-keyboard-captured = キーボード取り込み中
# Context: Menu bar title of the keyboard menu while a game with an emulated keyboard runs and the keyboard is free. Room: ~20 characters.
shell-menu-keyboard-input = キーボード入力
# Context: Menu bar title of the SC-3000 keyboard menu. SC-3000 is a computer's name, never translated. Room: ~20 characters.
shell-menu-sc3000-input = SC-3000 入力
# Context: Keyboard menu item that gives the keyboard back to the interface, Mega Drive keyboard; the key names stay as they are. Room: ~32 characters.
shell-menu-release-keyboard-md = キーボードを解放（Ctrl+Alt+Esc）
# Context: Keyboard menu item that gives the keyboard back to the interface, SC-3000; the key name stays as it is. Room: ~32 characters.
shell-menu-release-keyboard = キーボードを解放（Esc）
# Context: Keyboard menu item that gives the keyboard to the emulated computer. Room: ~24 characters.
shell-menu-capture-keyboard = キーボードを取り込む
# Context: Chip over the bottom of the picture while the emulated mouse holds the pointer. Room: ~16 characters.
shell-capture-mouse-captured = マウス取り込み中
# Context: Chip over the bottom of the picture for a few seconds after a game with a mouse starts. Room: ~16 characters.
shell-capture-mouse-available = マウス使用可能
# Context: Hint above the Mouse captured chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-release-hint = Ctrl+Shift+M でマウスを解放
# Context: Hint above the Mouse available chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-capture-hint = Ctrl+Shift+M でマウスを取り込む
# Context: Chip over the bottom of the picture while the emulated keyboard holds the keyboard. Room: ~20 characters.
shell-capture-keyboard-captured = キーボード取り込み中
# Context: Hint above the Keyboard captured chip. Ctrl+Alt+Esc is a key name and stays as it is. Room: one line.
shell-capture-keyboard-release-hint = Ctrl+Alt+Esc でキーボードを解放
# Context: Hotkey name on the Hotkeys page and command palette for toggling typing mode. Room: ~24 characters.
shell-hotkey-type-in-game = ゲーム内で入力
# Context: Menu bar, quick menu, palette and panel button to start typing on a guest keyboard. Room: ~24 characters.
shell-menu-type-in-game = ゲーム内で入力
# Context: Menu, quick menu and palette item to start typing on one of two guest keyboards. Room: ~40 characters.
shell-menu-type-in-game-device = ゲーム内で入力 — { $device }
# Context: Menu bar item to leave typing mode; $keys is the release shortcut. Room: ~40 characters.
shell-menu-stop-typing = 入力を終了 ({ $keys })
# Context: Palette, quick menu and panel button to leave typing mode. Room: ~28 characters.
shell-menu-stop-typing-plain = ゲーム内入力を終了
# Context: Palette and quick menu item to stop typing on one of two keyboards. Room: ~40 characters.
shell-menu-stop-typing-device = 入力を終了 — { $device }
# Context: Menu bar item to stop typing on one of two keyboards; $keys is the release shortcut. Room: ~48 characters.
shell-menu-stop-typing-device-keys = 入力を終了 — { $device } ({ $keys })
# Context: Status chip over the game while typing mode is active; $device names the guest keyboard. Room: ~32 characters.
shell-typing-active = 入力中: { $device }
# Context: Help line under the typing-mode chip; $keys names the release chord or Esc. Room: ~56 characters.
shell-typing-release-hint = { $keys } またはキーボードメニューで入力終了
# Context: Combined release keys when plain Esc also leaves typing mode; $chord is Ctrl+Alt+Esc or Control+Option+Esc. Room: ~32 characters.
shell-typing-keys-escape = Esc または { $chord }

## Disc menu and Achievements item (UX-B1).

# Context: Disc submenu item that opens the console's disc tray. Room: ~16 characters.
shell-menu-open-tray = トレイを開く
# Context: Disc submenu item that closes the console's disc tray. Room: ~16 characters.
shell-menu-close-tray = トレイを閉じる
# Context: Game menu submenu for Famicom Disk System disk-side controls. Room: ~12 characters.
shell-menu-disk = ディスク
# Context: FDS Disk submenu item that ejects the disk. Room: ~16 characters.
shell-menu-eject-disk = ディスクを取り出す
# Context: FDS Disk submenu item that inserts the selected disk side. Room: ~16 characters.
shell-menu-insert-disk = ディスクを挿入
# Context: FDS Disk submenu item fallback for a disk side without a custom label; $number counts from 1. Room: ~16 characters.
shell-menu-disk-side = 面 { $number }
# Context: Tooltip of a disabled FDS disk side while a disk is still inserted. Room: one line.
shell-menu-fds-side-closed = 面を変えるにはディスクを取り出してください。
# Context: Disc submenu, Mega LD only: the LaserDisc sides to turn to. Room: ~16 characters.
shell-menu-flip-side = 面を裏返す
# Context: Tooltip of the disabled Flip side submenu while the tray is closed. Room: one line.
shell-menu-flip-side-closed = 面を変えるにはトレイを開いてください。
# Context: Disc submenu item for the disc or side now in the tray; $title is its name from the disc set. Room: ~32 characters.
shell-menu-disc-selected = { $title } ✓
# Context: Disc submenu item, and status line chip, for an empty tray. Room: ~16 characters.
shell-menu-no-disc = ディスクなし
# Context: Disabled Disc submenu item while no disc set is open. Room: ~16 characters.
shell-menu-disc-placeholder = ディスク…
# Context: Tooltip of the disabled Disc… item on a Mega LD. MMI is a file type, never translated. Room: one line.
shell-menu-disc-mega-ld-hint = LaserDisc を再生するには MMI ファイルを開いてください。
# Context: Tooltip of the disabled Disc… item on a Mega CD. M3U is a file type, never translated. Room: one line.
shell-menu-disc-mega-cd-hint = ディスクイメージまたは M3U プレイリストを開くと、そのディスクセットで新しい Mega CD セッションを始めます。
# Context: Disc submenu item and status line chip for a disc of a set without its own name; $number counts from 1. Room: ~16 characters.
shell-menu-disc-number = ディスク { $number }
# Context: Disabled Game menu item when RetroAchievements cannot run in this session. Room: ~32 characters.
shell-menu-achievements-unavailable = 実績（利用不可）
# Context: Tooltip and screen reader description of Achievements (Unavailable). Room: one line.
shell-menu-achievements-unavailable-reason = このセッションでは RetroAchievements を利用できません。
# Context: Game menu item while signed out of RetroAchievements. Room: ~32 characters.
shell-menu-achievements-signed-out = 実績（未ログイン）
# Context: Tooltip and screen reader description of Achievements (Signed out). Room: one line.
shell-menu-achievements-signed-out-reason = 「設定 → RetroAchievements」でログインしてください。

## Debug menu (UX-B1).

# Context: Quiet line in the Debug menu while a Mega CD game runs: what that session cannot do. Room: one line.
shell-debugger-notice-mega-cd = 巻き戻し、ランアヘッド、デバッガーは利用できません。
# Context: Quiet line in the Debug menu while a 32X CD game runs with the Accurate profile. Room: one line.
shell-debugger-notice-32x-cd = 巻き戻しとランアヘッドは利用できません。
# Context: Quiet line in the Debug menu while a 32X CD game runs without the Accurate profile. Accurate is the name of an accuracy setting. Room: one line.
shell-debugger-notice-32x-cd-exact = 32X CD のデバッガーには「高精度」が必要です。
# Context: Quiet line in the Debug menu while a Mega LD game runs. Room: one line.
shell-debugger-notice-mega-ld = Mega LD のデバッガーは利用できません。
# Context: Debug menu item and command palette row that opens the video chip's colour palette viewer. VDP is a chip name, never translated. Room: ~32 characters.
shell-viewer-palette = VDP パレット
# Context: Debug menu item and command palette row: the Mega Drive VDP's tile viewer. VDP and VRAM are chip names. Room: ~32 characters.
shell-viewer-tiles = VDP VRAM タイル
# Context: Debug menu item and command palette row: the Mega Drive VDP's background plane viewer. Room: ~32 characters.
shell-viewer-planes = VDP プレーン
# Context: Debug menu item and command palette row: the VDP's sprite viewer. Room: ~32 characters.
shell-viewer-sprites = VDP スプライト
# Context: Debug menu item and command palette row: the Mega Drive VDP's register viewer. VSRAM is a memory's name. Room: ~32 characters.
shell-viewer-registers = VDP レジスタと VSRAM
# Context: Debug menu item and command palette row: the Master System VDP's pattern viewer. Room: ~32 characters.
shell-viewer-sms-tiles = VDP VRAM パターン
# Context: Debug menu item and command palette row: the Master System VDP's name table viewer. Room: ~32 characters.
shell-viewer-sms-planes = VDP ネームテーブル
# Context: Debug menu item and command palette row: the Master System VDP's register viewer. Room: ~32 characters.
shell-viewer-sms-registers = VDP レジスタ

## Hotkey actions: menu items, the command palette and the Hotkeys page (UX-B1).

# Context: Hotkey action and menu item that restarts the game, as the console's reset button does. Room: ~32 characters.
shell-hotkey-reset = リセット
# Context: Hotkey action that pauses or resumes the game. Room: ~32 characters.
shell-hotkey-toggle-pause = 一時停止 / 再開
# Context: Hotkey action and Debug menu item that runs the paused game for one frame. Room: ~32 characters.
shell-hotkey-advance-frame = 1 フレーム進める
# Context: Hotkey action and Debug menu item that steps the game back by one field (half a frame). Room: ~32 characters.
shell-hotkey-rewind-field = 1 フィールド巻き戻す
# Context: Hotkey action that loads the selected state slot. Room: ~32 characters.
shell-hotkey-load-slot = 選択スロットをロード
# Context: Hotkey action that saves to the selected state slot. Room: ~32 characters.
shell-hotkey-save-slot = 選択スロットにセーブ
# Context: Hotkey action that selects the previous state slot. Room: ~32 characters.
shell-hotkey-previous-slot = 前のスロット
# Context: Hotkey action that selects the next state slot. Room: ~32 characters.
shell-hotkey-next-slot = 次のスロット
# Context: Hotkey action and Debug menu item that lets the game run on from a debugger stop. Room: ~32 characters.
shell-hotkey-continue = 続行
# Context: Hotkey action and Debug menu item that runs one CPU instruction. Room: ~32 characters.
shell-hotkey-step-instruction = 1 命令実行
# Context: Hotkey action that saves a screenshot. Room: ~32 characters.
shell-hotkey-screenshot = スクリーンショットを撮る
# Context: Hotkey action: rewinds while the key is held. Room: ~32 characters.
shell-hotkey-rewind-hold = 巻き戻し（長押し）
# Context: Hotkey action: fast-forwards while the key is held. Room: ~32 characters.
shell-hotkey-fast-forward-hold = 早送り（長押し）
# Context: Hotkey action: turns fast-forward on or off. Room: ~32 characters.
shell-hotkey-fast-forward-toggle = 早送り（切り替え）
# Context: Hotkey action: reloads the Justifier light gun. Justifier is a product name. Room: ~32 characters.
shell-hotkey-justifier-reload = Justifier リロード
# Context: Hotkey action that raises the volume. Room: ~32 characters.
shell-hotkey-volume-up = 音量を上げる
# Context: Hotkey action that lowers the volume. Room: ~32 characters.
shell-hotkey-volume-down = 音量を下げる
# Context: Hotkey action that steps through the 32X video views. Room: ~32 characters.
shell-hotkey-cycle-32x-view = 32X の映像表示を切り替え
# Context: Hotkey action and Console menu item: the Atari 2600's Game Reset switch, the 7800's Reset switch. Room: ~40 characters.
shell-hotkey-console-game-reset = Atari Game Reset
# Context: Hotkey action and Console menu item: the Select switch of the Atari 2600 and 7800. Room: ~40 characters.
shell-hotkey-console-select = Atari Select
# Context: Hotkey action: flips the Atari 2600's TV type switch between Color and black and white. Room: ~40 characters.
shell-hotkey-console-tv-type = Atari 2600 TV タイプ（カラー / 白黒）
# Context: Hotkey action: flips the left difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-left-difficulty = Atari 左の難易度（A / B）
# Context: Hotkey action: flips the right difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-right-difficulty = Atari 右の難易度（A / B）
# Context: Hotkey action and Console menu item: the Atari 7800's Pause button, which the game reads. It does not pause the emulator. Room: ~40 characters.
shell-hotkey-console-pause = Atari 7800 Pause
# Context: Hotkey action and Game menu item: the Neo Geo Pocket's Power switch, which ends the game. Room: ~32 characters.
shell-hotkey-pocket-power = Neo Geo Pocket 電源
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's first coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin1 = Neo Geo コイン 1
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's second coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin2 = Neo Geo コイン 2
# Context: Hotkey action and Game menu item: the Neo Geo arcade board's Test switch. Room: ~32 characters.
shell-hotkey-neogeo-test = Neo Geo テストスイッチ
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's Service button. Room: ~32 characters.
shell-hotkey-neogeo-service = Neo Geo サービスボタン
# Context: Hotkey action: makes screen 1 of the compare view wait while the other plays, or lets it play again. Room: ~32 characters.
shell-hotkey-compare-hold-one = 比較: 画面 1 を待たせる
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-hold-two = 比較: 画面 2 を待たせる
# Context: Hotkey action: runs one frame of screen 1 of the compare view while paused. Room: ~32 characters.
shell-hotkey-compare-advance-one = 比較: 画面 1 を進める
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-advance-two = 比較: 画面 2 を進める
# Context: Hotkey action: enters or leaves fullscreen. Room: ~32 characters.
shell-hotkey-fullscreen = フルスクリーン

## Toolbar (UX-B1).

# Context: What a screen reader says for the toolbar. Read by screen readers only.
shell-toolbar-region = エミュレーターのコマンド
# Context: Toolbar button that opens the game file picker. The Game menu item says the same with an ellipsis. Room: ~12 characters under the icon.
shell-toolbar-open-game = ゲームを開く
# Context: Toolbar button that opens the settings of the running or selected game. Room: ~14 characters under the icon.
shell-toolbar-game-settings = ゲーム設定
# Context: Toolbar button that opens the global Settings window. Room: ~12 characters under the icon.
shell-toolbar-settings = 設定
# Context: What a screen reader says for the toolbar's Settings button. Read by screen readers only.
shell-toolbar-open-settings-name = 設定を開く
# Context: What a screen reader says for the toolbar's Game settings button. Read by screen readers only.
shell-toolbar-open-game-settings-name = ゲームの設定を開く
# Context: Tooltip of the disabled Game settings button with no game running and none selected. Room: one line.
shell-toolbar-game-settings-needs-game = 設定を変更するには、ゲームを起動するかライブラリで選択してください。
# Context: Tooltip of the disabled Game settings button while a disc player runs with no disc. Room: one line.
shell-toolbar-game-settings-no-disc = ディスクのないプレーヤーにはゲーム設定がありません。
# Context: Tooltip of the disabled Rewind button while a companion disc plays. Room: one line.
shell-toolbar-rewind-unavailable = 組み合わせるディスクの使用中は巻き戻しできません。
# Context: Tooltip of a toolbar button held down to act; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-hold = { $title }（{ $key } 長押し）
# Context: Tooltip of a toolbar button; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-key = { $title }（{ $key }）
# Context: What a screen reader says about the Rewind buttons of the toolbar and the compare view. Read by screen readers only.
shell-rewind-hold-description = 長押しで巻き戻します。Enter で実行すると 1 フィールド戻ります。
# Context: Tooltip and screen reader description of the disabled Save state command while the game is stopped inside a frame in the debugger. Advance frame names the Debug menu item. Room: one line.
shell-save-needs-picture = セーブには完成した画面が必要です。先に「1 フレーム進める」を選んでください。
# Context: The same reason inside the State slots dialog, under its buttons. Room: two lines.
shell-save-needs-picture-in-picker = セーブには完成した画面が必要です。このダイアログを閉じて「1 フレーム進める」を選んでください。

## Status line chips (UX-B1). A chip is a few words; its description is the tooltip and what a screen reader says.

# Context: Status line chip while a game loads; $title is the game's title. Room: ~40 characters with the title.
shell-chip-loading = { $title } を読み込み中…
# Context: Status line chip while a game takes more than a second to load; $title is the game's title, $seconds whole seconds. Room: ~40 characters with the title.
shell-chip-loading-seconds = { $title } を読み込み中… { $seconds } 秒
# Context: Description of the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-loading-description = { -product-name } は { $title } を準備しています。準備ができしだい始まります。始められない場合は理由をダイアログで知らせます。
# Context: Status line chip while a game waits for a file that a cloud service (iCloud, OneDrive) downloads; $title is the game's title, $seconds whole seconds, $file the file's name, never translated. Room: ~60 characters with the names.
shell-chip-loading-cloud = { $title } を読み込み中… { $seconds } 秒、{ $file } をクラウドからダウンロード中
# Context: Description of the same chip; $file is the file's name, $title the game's title. Room: a sentence or two.
shell-chip-loading-cloud-description = { $file } はクラウドにのみあり、このコンピューターにはありません。ダウンロードが終わると { $title } が始まります。
# Context: Description of the Cancel launch button beside the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-cancel-launch-description = { $title } を待つのをやめます。実行中のゲームはそのまま続きます。
# Context: Status line chip after writes of the game's save memory failed; $count is how many. Room: ~32 characters.
shell-chip-save-failures = { $count ->
       *[other] セーブ RAM: 書き込み失敗 { $count } 回
    }
# Context: Description of the Save RAM chip; $count is how many writes failed. Room: a sentence or two.
shell-chip-save-failures-description = { $count ->
       *[other] セーブ RAM への直近 { $count } 回の書き込みに失敗しました。再試行します。
    }
# Context: Status line chip when the chosen shader was turned off after a failure. Room: ~16 characters.
shell-chip-shader-off = シェーダーオフ
# Context: Description of the Shader off chip; $reason is a sentence saying why, View and Turn the shader back on name the menu and its item. Room: a sentence or two.
shell-chip-shader-off-description = { $reason }「表示 → シェーダーを再び有効にする」でもう一度試せます。
# Context: Status line chip while a different sound mix or a muted sound source is chosen. Room: ~16 characters.
shell-chip-audio-mix = 音声ミックス
# Context: Description of the Audio mix chip. Room: one sentence.
shell-chip-audio-mix-description = 別のミックスプロファイルか、音源のミュートが有効です。
# Context: Status line chip while integrity mode is on (no debugger, no state edits). Room: ~16 characters.
shell-chip-integrity = 整合性モード
# Context: Description of the Integrity mode chip. Room: one sentence.
shell-chip-integrity-description = ロード、巻き戻し、ハックの変更は拒否されます。
# Context: Status line chip, Developer view: the selected state slot; $slot is its number. Also the notice when the slot changes. Room: ~10 characters.
shell-chip-slot = スロット { $slot }
# Context: Description of the Slot chip. Room: one sentence.
shell-chip-slot-description = 選択中のセーブスロット。
# Context: Status line chip when the preferred video backend failed and another draws; $backend is its name (Vulkan, Metal…), never translated. Room: ~24 characters.
shell-chip-video-fallback = 映像 { $backend }（代替）
# Context: Description of the video fallback chip; $backend is the backend's name. Room: a sentence or two.
shell-chip-video-fallback-description = 優先する映像バックエンドが失敗しました。{ $backend } で描画しています。
# Context: Status line chip, Developer view: the video backend; $backend is its name, never translated. Room: ~20 characters.
shell-chip-video = 映像 { $backend }
# Context: Description of the video chip; $backend is the backend's name. Room: one sentence.
shell-chip-video-description = { $backend } で描画しています。
# Context: Status line chip for a cartridge's bank-switching scheme (Atari 2600); $short is the scheme's name, never translated, $source where it came from (below). Room: ~32 characters.
shell-chip-scheme = 方式 { $short } · { $source }
# Context: Status line chip for a cartridge's board; $short names its chips (SRAM, EEPROM), never translated, $source where the reading came from (below). Room: ~32 characters.
shell-chip-board = 基板 { $short } · { $source }
# Context: Description of the board chip; $board names the whole board, $source says how it was identified (below, lowercase). Room: a sentence.
shell-chip-board-description = カートリッジ基板: { $board }、{ $source }。
# Context: Status line chip after external debug edits changed the running session. Room: ~16 characters.
shell-chip-debug-modified = デバッグ改変
# Context: Description of the Debug-modified chip. Room: one sentence.
shell-chip-debug-modified-description = 外部からのデバッグ編集でこのセッションが変更されています。
# Context: Status line chip, a short abbreviation for "debugger", while the debugger can stop the game. Room: ~4 characters.
shell-chip-debugger-armed = DBG
# Context: Description of the DBG chip. Room: one sentence.
shell-chip-debugger-armed-description = デバッガーが待機中です。ブレークポイントやステップでゲームが停止します。
# Context: Status line chip while a movie records; $turn counts the recorded fields. Room: ~12 characters.
shell-chip-movie = REC { $turn }
# Context: Description of the movie chip; $turn is the number of recorded fields and $rerecords how often the player went back and recorded again. Room: two lines.
shell-chip-movie-description = ムービーを記録中: { $turn } フィールド、追記 { $rerecords } 回。選択すると停止して保存します。
# Context: Added to the description of the movie chip after a debugger write. Room: one sentence.
shell-chip-movie-tainted = この記録中にデバッガーがゲームを変更しました。
# Context: Status line chip while a movie plays; $turn counts the fields played. Room: ~12 characters.
shell-chip-movie-playing = PLAY { $turn }
# Context: Description of the chip while a movie plays; $turn of $end fields, $rerecords how often it was recorded again. Room: two lines.
shell-chip-movie-playing-description = ムービーを再生中: { $end } フィールド中 { $turn }、追記 { $rerecords } 回。選択すると停止します。
# Context: Status line chip while the game is paused at the end of a movie. Room: ~12 characters.
shell-chip-movie-ended = 終了
# Context: Description of that chip; $end is the number of fields. Room: one sentence.
shell-chip-movie-ended-description = ムービーは { $end } フィールドで終了しました。再開するとそのまま遊べます。
# Context: Added to the description of the movie chip after the game went another way than the movie. Room: one sentence.
shell-chip-movie-diverged = ゲームがムービーと異なる動きをしました。
# Context: Added to the description of the movie chip when the game is not compared with the movie. Room: one sentence.
shell-chip-movie-unchecked = ゲームはムービーと比較されていません。
# Context: Status line chip: how much rewind history is kept; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewind = 巻き戻し { $seconds } 秒
# Context: Status line chip while rewinding: the history left; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewinding = 巻き戻し中 { $seconds } 秒
# Context: Status line chip when the rewind memory budget shortened the history; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewind-limited = 巻き戻し { $seconds } 秒 · RAM 上限
# Context: Status line chip while rewinding a history the memory budget shortened; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewinding-limited = 巻き戻し中 { $seconds } 秒 · RAM 上限
# Context: Description of the rewind chip. Room: one sentence.
shell-chip-rewind-description = 巻き戻せる残り時間。
# Context: Description of the rewind chip when the memory budget shortened the history. Room: one sentence.
shell-chip-rewind-limited-description = 巻き戻し用 RAM の上限により、使える履歴が短くなっています。
# Context: Status line chip while fast-forward runs with no speed cap and no measurement yet. FF abbreviates fast-forward. Room: ~16 characters.
shell-chip-fast-forward-unlimited = 早送り 無制限
# Context: Status line chip while fast-forward runs; $speed is the speed multiple (2.5). FF abbreviates fast-forward. Room: ~10 characters.
shell-chip-fast-forward = 早送り ×{ $speed }
# Context: Description of the fast-forward chip. Room: one sentence.
shell-chip-fast-forward-description = 早送りが有効です。
# Context: Description of the Accuracy workaround chips; $names lists the workarounds by id and title, never translated. Room: a paragraph.
shell-chip-accuracy-workarounds-description = 実機での測定がまだ必要な動作に、エミュレーターが近似処理を使いました。{ $names }。
# Context: Description of the idle chips (Ready, the game count). Room: one sentence.
shell-chip-idle-description = 実行中のゲームはありません。
# Context: Status line chip, Developer view, with no game running. Room: ~10 characters.
shell-chip-ready = 準備完了
# Context: Status line chip on a console whose games start with buttons on its own case. It must be true at any moment, so it does not say that the console waits. $buttons lists them with the key that presses each, as in "Time (1): A · Start (4): Enter". Choosing the chip opens the Console controls window. Room: ~50 characters besides the list.
shell-chip-start-buttons = 本体のボタン: { $buttons }
# Context: The same chip in a narrow window. Room: ~24 characters.
shell-chip-start-buttons-short = 本体のボタン
# Context: Description of that chip. "Console controls" is the window of console-panel-title. Room: two sentences.
shell-chip-start-buttons-description = この本体は、本体のボタンでゲームを開始します。選択すると「本体のスイッチ」が開き、割り当てを確認したり、マウスで押したりできます。
# Context: Status chip for a keyboard or keypad. $keys names the bound host keys, $panel the panel that opens on click. Room: ~50 characters.
shell-chip-start-keys = 開始キー · { $keys } · { $panel }
# Context: Same chip in a narrow window or with no host binding. $panel is the clickable panel's name. Room: ~30 characters.
shell-chip-start-keys-short = 開始キー · { $panel }
# Context: Tooltip and screen reader description of the start keys chip. Room: two sentences.
shell-chip-start-keys-description = 選択するとマウスでキーを押せます。すべての割り当ては「設定」→「操作」で確認できます。
# Context: Status line chip while the game is paused. Room: ~10 characters.
shell-chip-paused = 一時停止中
# Context: Description of the Paused chip. Room: one sentence.
shell-chip-paused-description = ゲームは一時停止中です。
# Context: Description of the status line chip Waiting (shell-compare-waiting) under one of two machines that run side by side. Room: one sentence.
shell-chip-waiting-description = もう一方の画面が動いている間、この画面は待機します。
# Context: Last status line chip of a narrow bar; $count is how many more chips had no room. Its tooltip lists them. Room: ~4 characters.
shell-chip-more = +{ $count }
# Context: Status line chip: the emulation speed; $percent is a whole percentage with its sign ("98 %"). Room: ~12 characters.
shell-chip-speed = 速度 { $percent }
# Context: Description of the speed chip at full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-full-description = { $percent } で動作中（フルスピード）。
# Context: Description of the speed chip below full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-slow-description = { $percent } で動作中（フルスピード未満）。
# Context: Status line chip, Developer view, while the speed is not measured yet. Room: ~10 characters.
shell-chip-speed-measuring = 速度 …
# Context: Description of the Speed … chip. Room: one sentence.
shell-chip-speed-measuring-description = 速度を測定しています。
# Context: Status line chip while no sound plays. Room: ~16 characters.
shell-chip-audio-muted = 音声ミュート
# Context: Description of Audio muted when sound playback is off. Room: one sentence.
shell-chip-audio-off-description = 音声の再生はオフです。
# Context: Description of Audio muted under one of two machines that run side by side, while only the other one is heard. Room: one sentence.
shell-chip-audio-other-screen-description = 無音: 音声はもう一方の画面から出ています。
# Context: Description of Audio muted while rewinding. Room: one sentence.
shell-chip-audio-rewind-description = 巻き戻し中は音声が出ません。
# Context: Description of Audio muted while paused or starting. Room: one sentence.
shell-chip-audio-paused-description = 一時停止中と起動中は音声が出ません。
# Context: Status line chip while the sound is slowed to follow a slow game. Room: ~16 characters.
shell-chip-audio-slowed = 音声低速
# Context: Description of Audio slowed. Room: one sentence.
shell-chip-audio-slowed-description = 速度に合わせて音声を遅くしているため、低く聞こえます。
# Context: Status line chip while the sound settles after the game is back to speed. Room: ~16 characters.
shell-chip-audio-recovering = 音声回復中
# Context: Description of Audio recovering. Room: one sentence.
shell-chip-audio-recovering-description = ゲーム速度が範囲内に戻りました。音声を安定させています。
# Context: Status line chip while the sound runs faster with a fast game. Room: ~16 characters.
shell-chip-audio-sped-up = 音声高速
# Context: Description of Audio sped up. Room: one sentence.
shell-chip-audio-sped-up-description = ゲームに合わせて音声を速くしているため、高く聞こえます。
# Context: Status line chip, Developer view, while sound plays normally. Room: ~16 characters.
shell-chip-audio-on = 音声オン
# Context: Description of Audio on. Room: one sentence.
shell-chip-audio-on-description = 音声を再生しています。
# Context: Status line chip while the disc tray is open. Room: ~12 characters.
shell-chip-tray-open = トレイ開
# Context: Status line chip while the Famicom Disk System disk is ejected. Room: ~16 characters.
shell-chip-disk-ejected = ディスク未挿入
# Context: Status line chip when the LaserDisc picture cannot be decoded. Room: ~32 characters.
shell-chip-laserdisc-video = LaserDisc 映像は利用不可
# Context: Description of the LaserDisc video chip. Room: one sentence.
shell-chip-laserdisc-video-description = 要求された LaserDisc の映像をデコードできませんでした。

## Where a cartridge board reading came from: the board chip's $source (UX-B1).

# Context: $source of the board chip: read from the cartridge's configuration files. Room: ~20 characters.
shell-board-source-cartridge-files = カートリッジファイル
# Context: $source of the board chip: a board with no mapper. Room: ~20 characters.
shell-board-source-linear = 単純リニア
# Context: $source of the board chip: guessed from the cartridge's header. Room: ~20 characters.
shell-board-source-header = ヘッダーから推定
# Context: $source of the board chip: an unverified board. Room: ~20 characters.
shell-board-source-unverified = 未検証
# Context: $source of the board chip: the save hardware is unknown, so saves are off. Room: ~20 characters.
shell-board-source-save-disabled = セーブ無効
# Context: $source of the board chip: a known exception in the catalogue. Room: ~20 characters.
shell-board-source-exception = 既知の例外
# Context: $source of the board chip: a verified board revision. Room: ~20 characters.
shell-board-source-revision = 検証済みリビジョン
# Context: $source of the board chip: chosen by the player in the game's settings. Room: ~20 characters.
shell-board-source-explicit = 指定
# Context: $source of the scheme chip: named by the cartridge catalogue. Room: ~20 characters.
shell-board-source-catalogue = カタログ
# Context: $source of the scheme chip: named by the file's name. Room: ~20 characters.
shell-board-source-file-name = ファイル名
# Context: $source of the scheme chip: read from the cartridge image. Room: ~20 characters.
shell-board-source-detected = 検出
# Context: $source of the board chip's description, lowercase, after "Cartridge board: <board>,". Room: one clause.
shell-board-source-cartridge-files-description = カートリッジの構成ファイルから識別
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-linear-description = 単純なリニア基板
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-header-description = カートリッジのヘッダーから推定
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-unverified-description = 未検証の基板（通常のヘッダー規則を使用）
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-save-disabled-description = セーブ用ハードウェアが不明 — セーブ無効
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-exception-description = 既知の基板例外に一致
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-revision-description = 検証済みの基板リビジョンに一致
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-explicit-description = このゲームの設定で選択
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-catalogue-description = カートリッジカタログによる指定
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-file-name-description = ファイル名による指定
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-detected-description = ゲームイメージから読み取り

## RetroAchievements status line pill (UX-B1). RA abbreviates RetroAchievements, a service's name.

# Context: Status line pill while signed out of RetroAchievements. Room: ~20 characters.
shell-ra-pill-signed-out = RA: 未ログイン
# Context: Status line pill while connecting to RetroAchievements. Room: ~20 characters.
shell-ra-pill-connecting = RA: 接続中
# Context: Status line pill in Softcore mode (achievements with save states allowed). Room: ~20 characters.
shell-ra-pill-softcore = RA: Softcore
# Context: Status line pill in Hardcore mode (no save states or rewind). Room: ~20 characters.
shell-ra-pill-hardcore = RA: Hardcore
# Context: Status line pill when this session cannot earn Hardcore achievements. Room: ~20 characters.
shell-ra-pill-ineligible = RA: 対象外
# Context: Status line pill while RetroAchievements cannot be reached. Room: ~20 characters.
shell-ra-pill-offline = RA: オフライン
# Context: Status line pill with the game's Rich Presence line; $pill is one of the pills above, $presence the game's own text, never translated. Room: ~60 characters.
shell-ra-pill-presence = { $pill } · { $presence }
# Context: Tooltip of the RA: Signed out pill. Room: one line.
shell-ra-signed-out-description = RetroAchievements からログアウトしています。クリックすると実績を開きます。
# Context: Tooltip of the RA: Connecting pill. Room: one line.
shell-ra-connecting-description = RetroAchievements に接続中です。クリックすると実績を開きます。
# Context: Tooltip of the RA: Softcore pill. Room: one line.
shell-ra-softcore-description = RetroAchievements の Softcore モードが有効です。クリックすると実績を開きます。
# Context: Tooltip of the RA: Hardcore pill. Room: one line.
shell-ra-hardcore-description = RetroAchievements の Hardcore モードが有効です。クリックすると実績を開きます。
# Context: Tooltip of the RA: Ineligible pill. Room: one line.
shell-ra-ineligible-description = このセッションは RetroAchievements の Hardcore モードの対象外です。クリックすると実績を開きます。
# Context: Tooltip of the RA: Offline pill. Room: one line.
shell-ra-offline-description = RetroAchievements はオフラインです。クリックすると実績を開きます。
# Context: Line of the RetroAchievements pill's tooltip; $presence is the game's own Rich Presence text, never translated. Room: one line.
shell-ra-rich-presence = Rich Presence: { $presence }

## Notices over the picture and the guest diagnostic toast (UX-B1).

# Context: Button of the notice after a screenshot: opens its folder. Room: ~16 characters.
shell-notice-show-in-folder = フォルダーに表示
# Context: Button of the notice after a movie was saved: puts the path of the file on the clipboard. Room: ~16 characters.
shell-notice-copy-path = パスをコピー
# Context: Line of the Developer view's guest diagnostic toast, before Copy prompt. The prompt itself stays in English on purpose. Room: one line.
shell-guest-prompt-offer = { -product-name } は、AI アシスタントに修正を依頼するプロンプトを作成できます。
# Context: Button of the guest diagnostic toast: copies an English prompt for an AI assistant. Room: ~16 characters.
shell-guest-copy-prompt = プロンプトをコピー
# Context: Button of the guest diagnostic toast that hides it; the note stays in the game's Details. Room: ~10 characters.
shell-guest-close = 閉じる
# Context: Chip of the guest diagnostic toast for two seconds after Copy prompt. Room: ~10 characters.
shell-guest-copied = コピー済み

## State slots dialog (UX-B1).

# Context: State slots dialog line when no slot holds a save. Room: one line.
shell-slots-empty = セーブされたステートはまだありません。
# Context: State slots dialog, quiet line under "No saved states yet.". Room: one line.
shell-slots-empty-help = スロットを選んで、現在のステートをセーブしてください。
# Context: Row of the state slot list for a slot with a save; $slot is its number. Room: ~18 characters.
shell-slots-row-saved = スロット { $slot } · 保存済み
# Context: Row of the state slot list for an empty slot; $slot is its number. Room: ~18 characters.
shell-slots-row-empty = スロット { $slot } · 空き
# Context: State slots dialog button that loads the selected slot. Room: ~10 characters.
shell-slots-load = ロード
# Context: State slots dialog button that saves to the selected slot. Room: ~10 characters.
shell-slots-save = セーブ
# Context: State slots dialog button that closes it. Room: ~10 characters.
shell-slots-close = 閉じる
# Context: State slots dialog question before replacing a save; $slot is the slot's number. Room: one line.
shell-slots-replace-question = スロット { $slot } にはすでにセーブがあります。上書きしますか？
# Context: State slots dialog button that replaces the save after the question. Room: ~10 characters.
shell-slots-replace = 上書き
# Context: What a screen reader says for the picture of a saved state. Read by screen readers only.
shell-slots-thumbnail = セーブしたゲームのサムネイル
# Context: Placeholder in the picture frame of the State slots dialog for a slot without a picture. Room: ~16 characters.
shell-slots-no-preview = プレビューなし
# Context: State slots dialog: when the selected slot was saved; $saved is a date or "2 hours ago", already formatted. Room: one line.
shell-slots-saved-at = 保存日時 { $saved }
# Context: State slots dialog, quiet line: the frame the save was made at; $field is a count of fields (half frames). Room: one line.
shell-slots-field = フィールド { $field }

## Compare view (UX-B1). Screen 1 is the running game, screen 2 the second game beside it.

# Context: What a screen reader says for the status bar under one of the two pictures; $screen is 1 or 2. Read by screen readers only.
shell-compare-status = 画面 { $screen } のステータス
# Context: What a screen reader says for the compare view's middle column. Read by screen readers only.
shell-compare-region = 比較のコマンド
# Context: Name and tooltip of the screen button of the screen that has the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate-active = 画面 { $screen }: コントローラーと音声を使用中
# Context: Name and tooltip of the screen button that gives that screen the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate = 画面 { $screen }: コントローラーと音声を割り当てる
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-load = 画面 { $screen }: スロット { $slot } からステートロード
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-save = 画面 { $screen }: スロット { $slot } にステートセーブ
# Context: Name and tooltip of a compare button held to rewind; $screen is 1 or 2. Room: one line.
shell-compare-rewind = 画面 { $screen }: 巻き戻し（長押し）
# Context: Name and tooltip of a compare button that runs one frame; $screen is 1 or 2. Room: one line.
shell-compare-step = 画面 { $screen }: 1 フレーム進める
# Context: Name and tooltip of a compare button that lets a paused screen run; $screen is 1 or 2. Room: one line.
shell-compare-resume = 画面 { $screen }: 再開
# Context: Name and tooltip of a compare button that pauses a screen; $screen is 1 or 2. Room: one line.
shell-compare-pause = 画面 { $screen }: 一時停止
# Context: Name and tooltip of the Sync controllers button while it is on. Room: one line.
shell-compare-sync-on = コントローラーを同期: 両方の画面がコントローラーを受け取ります
# Context: Name and tooltip of the Sync controllers button while it is off. Room: one line.
shell-compare-sync-off = コントローラーを同期: 選択した画面だけがコントローラーを受け取ります
# Context: Name and tooltip of the compare button that chooses another second game. Room: one line.
shell-compare-change-game = 画面 2 の別のゲームを選ぶ…
# Context: Name and tooltip of the compare button that ends the comparison. Room: one line.
shell-compare-leave = 比較を終了: 画面 2 を閉じる
# Context: Tooltip of a disabled compare Rewind button. Room: one line.
shell-compare-no-rewind = このセッションにはまだ巻き戻しの履歴がありません。
# Context: Name and tooltip of the Lock time button while it is on. While locked, both games run on one shared timeline and pause, rewind and save together. Room: one line.
shell-compare-lock-on = 時間を固定: 両方のゲームが同じ時間軸で動きます
# Context: Name and tooltip of the Lock time button while it is off. Room: one line.
shell-compare-lock-off = 時間を固定: それぞれのゲームが独立して動きます
# Context: Name and tooltip of the screen button of the screen that has the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-takes-pads = 画面 { $screen }: コントローラーを使用中
# Context: Name and tooltip of the screen button that gives that screen the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-give-pads = 画面 { $screen }: コントローラーを割り当てる
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is on. Room: one line.
shell-compare-each-on = コントローラーを 1 台ずつ: プレイヤー 1 は画面 1、プレイヤー 2 は画面 2
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is off. Room: one line.
shell-compare-each-off = コントローラーを 1 台ずつ: 画面 2 をプレイヤー 2 に割り当てる
# Context: Name and tooltip of the button that makes one screen wait while the other plays, to line both games up; $screen is 1 or 2. Room: one line.
shell-compare-hold = 画面 { $screen }: もう一方が動く間は待つ
# Context: Name and tooltip of the same button while that screen waits; $screen is 1 or 2. Room: one line.
shell-compare-release = 画面 { $screen }: 待機中、再び動かす
# Context: Name and tooltip of the button that runs one frame of one screen while the other stands still; $screen is 1 or 2. Room: one line.
shell-compare-advance = 画面 { $screen }: この画面だけ 1 フレーム進める
# Context: Tooltip of a disabled button that only works while both games are paused. Room: one line.
shell-compare-needs-pause = 先に一時停止してください。
# Context: Tooltip of a disabled button, and a short notice, in the moment after time is locked while both games return to where they were. Room: one line.
shell-compare-rejoining = 両方のゲームを元の場面に戻しています。
# Context: Name and tooltip of the Same clock button while it is on. Both games have a clock of their own, as in a cartridge. Room: one line.
shell-compare-clock-on = 同じ時計: 一方のゲームの時計を変えると両方が変わります
# Context: Name and tooltip of the Same clock button while it is off. Turning it on sets both clocks. Room: one line.
shell-compare-clock-off = 同じ時計: 両方のゲームの時計をこのコンピューターの時刻に合わせる
# Context: Tooltip of the disabled Same clock button, and a short notice when a clock could not be changed, while one screen waits. Room: one line.
shell-compare-clock-waits = 待機中の画面があります。両方の時計を変更できるように、先に再び動かしてください。
# Context: Message while two games run beside each other with the Same clock button on: one game took a change of the clock and the other did not, so the button went off; $screen is 1 or 2. Room: a paragraph.
shell-compare-clock-apart = 画面 { $screen } の時計を変更できなかったため、2 つのゲームの時計は同じではなくなりました。
# Context: Name and tooltip of the pause button for both games while time is locked. Room: one line.
shell-compare-both-pause = 両方の画面: 一時停止
# Context: Name and tooltip of the pause button for both games while they are paused. Room: one line.
shell-compare-both-resume = 両方の画面: 再開
# Context: Name and tooltip of a button held to rewind both games together. Room: one line.
shell-compare-both-rewind = 両方の画面: 巻き戻し（長押し）
# Context: Name and tooltip of the button that loads both games from one slot; $slot is its number. Room: one line.
shell-compare-both-load = 両方の画面: スロット { $slot } からステートロード
# Context: Name and tooltip of the button that saves both games to one slot; $slot is its number. Room: one line.
shell-compare-both-save = 両方の画面: スロット { $slot } にステートセーブ
# Context: Tooltip of the disabled load button: the two games have no save together in that slot. Room: one line.
shell-compare-slot-empty = このスロットには、この 2 つのゲームを合わせたセーブがありません。
# Context: Label over the picture of a screen that waits while the other one plays. Room: ~12 characters.
shell-compare-waiting = 待機中
# Context: Label and accessible name of the slider that fades between the sound of the two screens. Room: ~20 characters.
shell-compare-balance = 音のバランス
# Context: Label at the slider end where only screen 1 is heard. Room: ~12 characters.
shell-compare-balance-one = 画面 1
# Context: Label at the slider end where only screen 2 is heard. Room: ~12 characters.
shell-compare-balance-two = 画面 2
# Context: Button that puts the sound slider back in the middle: screen 1 in the left speaker, screen 2 in the right one. Room: ~12 characters.
shell-compare-balance-split = 左右に分ける

## Performance panel, Developer view (UX-B1). Numbers arrive formatted.

# Context: Heading of the performance panel. Room: ~20 characters.
shell-performance-title = パフォーマンス
# Context: Performance panel: the emulation speed; $percent is a whole number. Room: ~16 characters.
shell-performance-speed = 速度 { $percent }%
# Context: Performance panel: the time one field may take; $ms has two decimals. Room: ~20 characters.
shell-performance-budget = 予算 { $ms } ms
# Context: Performance panel: audio buffer use; $queued and $capacity are sample counts, $underruns a count. Room: one line.
shell-performance-audio = 音声   { $queued } / { $capacity } サンプル · アンダーラン { $underruns } 回
# Context: Performance panel, quiet line: CPU instructions per field from the Linux performance counters; $thousands is in thousands. Linux PMU is a technical name. Room: one line.
shell-performance-host-instructions = Linux PMU · { $thousands }k 命令 / 通常フィールド
# Context: Performance panel, quiet line: timings are measured by the host's clock. Room: one line.
shell-performance-wall-time = ホストの実時間
# Context: Performance panel, Mega LD: core time per field. Room: ~16 characters.
shell-performance-mld-core = コア / フィールド
# Context: Performance panel, Mega LD: the 95th percentile of the compositor's time. Room: ~16 characters.
shell-performance-mld-compositor = コンポジター p95
# Context: Performance panel, Mega LD: video frames not decoded in time; $count is a count. Room: one line.
shell-performance-mld-decode-misses = デコード遅れ   { $count }
# Context: Performance panel, Mega LD: video frames ready ahead of time; $count is a count. Room: one line.
shell-performance-mld-prefetch-hits = 先読みヒット   { $count }
# Context: Performance panel section heading: time per emulated chip. Room: one line.
shell-performance-components = コンポーネント別のフレーム予算
# Context: Performance panel line before the first measured field. Room: one line.
shell-performance-waiting = フィールドを待っています…
# Context: Performance panel, quiet line; $fields is how many fields were sampled. Room: one line.
shell-performance-mean = サンプル { $fields } フィールドの平均 · コアスレッド
# Context: Performance panel, quiet line: what the percentages are of. Room: one line.
shell-performance-percent-note = 測定したフィールド＋コア待ちに対する割合
# Context: Performance panel, one chip's time; $ms has two decimals, $percent is padded to three places. Room: ~16 characters, monospaced.
shell-performance-row = { $ms } ms  { $percent }%
# Context: Performance panel, collapsible section: work counts per field. Room: one line.
shell-performance-work = サンプルフィールドあたりの処理量
# Context: Performance panel section heading: the presenter thread's timings. Room: one line.
shell-performance-presenter = 表示スレッド（コア待ちと重なる）
# Context: Performance panel button that records 120 seconds of performance data. Room: ~16 characters.
shell-performance-record = 記録
# Context: Performance panel button that stops the recording. Room: ~16 characters.
shell-performance-stop-recording = 記録を停止
# Context: Performance panel, quiet line: the latest frame interval; $ms has one decimal. Room: one line.
shell-performance-frame-interval = フレーム間隔   { $ms } ms
# Context: Performance panel reading; $name is a measurement's name, $ms has two decimals. Room: one line.
shell-performance-reading = { $name }   { $ms } ms
# Context: Performance panel reading without a measurement; $name is the measurement's name. n/a means not available. Room: one line.
shell-performance-reading-na = { $name }   なし

## Cheats panel (UX-B1).

# Context: Heading of the cheats panel. Room: ~20 characters.
shell-cheats-title = チート
# Context: Cheats panel line for a system without a cheat engine. Room: two lines.
shell-cheats-unsupported = このシステムではまだチートを使えません。
# Context: Cheats panel line for a session without a cartridge. ROM and RAM codes are the two kinds of codes. Room: two lines.
shell-cheats-no-rom = このセッションでは ROM コードを使えません（カートリッジなし）。RAM コードは有効です。
# Context: Cheats panel heading of the form that adds a code. Room: ~20 characters.
shell-cheats-add-title = コードを追加
# Context: Placeholder of the cheat name field. "Infinite rings" is an example cheat name. Room: ~36 characters.
shell-cheats-name-hint = 名前（例: リング無限）
# Context: Placeholder of the cheat code field. $code is an example code. Room: ~36 characters.
shell-cheats-code-hint = コード（例: { $code }）
# Context: Cheat code format: Game Genie, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-game-genie = Game Genie
# Context: Cheat code format: Pro Action Replay, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-par = Pro Action Replay
# Context: Cheat code format: a code that writes the console's RAM. Room: ~20 characters.
shell-cheats-kind-ram = RAM コード
# Context: Cheats panel code format for Game Boy Advance: the device is detected from the code. Room: ~32 characters.
shell-cheats-kind-gba-auto = GameShark / CodeBreaker (自動)
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-code-breaker = CodeBreaker
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1 = Action Replay v1/v2
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3 = Action Replay v3
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1-raw = Action Replay v1/v2 (生コード)
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3-raw = Action Replay v3 (生コード)
# Context: Cheats panel code format: a raw cartridge patch. Room: ~24 characters.
shell-cheats-kind-rom = ROM パッチ
# Context: Placeholder of the multi-line code box for Game Boy Advance. Room: ~32 characters.
shell-cheats-list-hint = 1 行に 1 コード
# Context: Cheats panel button that adds the code typed above. Room: ~16 characters.
shell-cheats-add = コードを追加
# Context: Cheats panel, quiet line at the bottom. SHA-1 is a checksum's name. Room: two lines.
shell-cheats-footer = 有効にしたチートは次のフィールドから適用されます。コードはこのゲームの ROM の SHA-1 ごとに保存されます。
# Context: Cheats panel line when no cheat is listed. Room: one line.
shell-cheats-empty = このゲームで知られているチートはまだありません。
# Context: Cheats panel, quiet line under "No cheats are known for this game yet.". Room: two lines.
shell-cheats-empty-help = ゲームデータベースのコードがここに表示されます。下で自分のコードを追加することもできます。
# Context: Button beside a code the player added: deletes it. Room: ~10 characters.
shell-cheats-remove = 削除
# Context: Tooltip of Remove. Room: one line.
shell-cheats-remove-hint = このゲームからこのコードを削除
# Context: Error under the add form when the name is empty. Room: one line.
shell-cheats-error-no-name = コードに名前を付けてください。
# Context: Error under the add form for a ROM code in a session without a cartridge. Room: one line.
shell-cheats-error-no-rom = このセッションでは ROM コードを使えません。
# Context: Error under the add form for a RAM code in a session that cannot apply one. Room: one line.
shell-cheats-error-no-ram = このセッションでは RAM コードを使えません。

## Supercharger cassette deck (Atari 2600) (UX-B1).

# Context: What a screen reader says for the tape deck bar under the picture. Read by screen readers only.
shell-tape-region = テープデッキ
# Context: Label at the start of the tape deck bar. Room: ~8 characters.
shell-tape-label = テープ
# Context: Tape deck button and Tape menu item: starts reading the tape. Room: ~10 characters.
shell-tape-play = 再生
# Context: Tape deck button and Tape menu item: stops the tape. Room: ~10 characters.
shell-tape-stop = 停止
# Context: Tape deck button and Tape menu item: goes back to the tape's start. Room: ~10 characters.
shell-tape-rewind = 巻き戻し
# Context: What a screen reader says for the tape deck's Play button, told apart from the toolbar's. Read by screen readers only.
shell-tape-play-name = テープを再生
# Context: What a screen reader says for the tape deck's Stop button. Read by screen readers only.
shell-tape-stop-name = テープを停止
# Context: What a screen reader says for the tape deck's Rewind button. Read by screen readers only.
shell-tape-rewind-name = テープを巻き戻す
# Context: Tooltip of the tape deck's Play button. Room: one line.
shell-tape-play-hint = テープの読み込みを始めます。
# Context: Tooltip of the tape deck's Stop button. Room: one line.
shell-tape-stop-hint = テープをその位置で止めます。
# Context: Tooltip of the tape deck's Rewind button. Room: one line.
shell-tape-rewind-hint = 停止してテープの先頭に戻ります。
# Context: Label before the numbered load buttons of a tape that holds several loads. Room: ~8 characters.
shell-tape-load-label = ロード
# Context: What a screen reader says for a numbered load button; $load is its number, $loads how many there are. Read by screen readers only.
shell-tape-load-name = ロード { $load } / { $loads }
# Context: Tooltip of a numbered load button; $load is its number, $loads how many there are. Room: one line.
shell-tape-load-hint = ロード { $load } / { $loads }。このロードの先頭に移動します。
# Context: Tape deck: the head's position; $position and $length are minutes:seconds. Room: ~16 characters.
shell-tape-progress = { $position } / { $length }
# Context: Tape deck line while the game waits for any load. Room: one line.
shell-tape-waiting = ゲームがロードを待っています。ロードを選んで「再生」を押してください。
# Context: Tape deck line while the game waits for one load; $id is the load's number on the tape. Room: one line.
shell-tape-waiting-id = ゲームが ID { $id } のロードを要求しました。それを選んで「再生」を押してください。
# Context: Console menu submenu with the tape deck's controls. Room: ~10 characters.
shell-menu-tape = テープ
# Context: Radio item of the Tape submenu; $load is the load's number. Room: ~10 characters.
shell-menu-tape-load = ロード { $load }

## Atari 2600 and 7800 console switches (UX-B1). Game Reset, Reset, Select and Pause are printed on the console; keep them as the console's own words where a translation exists.

# Context: What a screen reader says for the console switches bar under the picture. Read by screen readers only.
shell-console-region = 本体のスイッチ
# Context: Label at the start of the console switches bar. Room: ~10 characters.
shell-console-label = 本体
# Context: Tooltip of the console bar's Power button. Room: one line.
shell-console-power-hint = 本体の電源を入れ直します。
# Context: Tooltip of the momentary Game Reset and Select buttons. Room: one line.
shell-console-press-hint = 押して離します。
# Context: Tooltip of a switch the SECAM console does not wire. Room: one line.
shell-console-secam = SECAM 版の本体はこのスイッチを無視します。
# Context: Console switch name: the momentary Game Reset switch. Room: ~12 characters.
shell-console-game-reset = Game Reset
# Context: Console switch name: the Atari 7800's momentary Reset button. Room: ~12 characters.
shell-console-reset = Reset
# Context: Console switch name: the Atari 7800's momentary Pause button, read by the game. Room: ~12 characters.
shell-console-pause = Pause
# Context: Tooltip of the Atari 7800's Pause button. Room: one line.
shell-console-pause-hint = 押して離します。このボタンの働きはゲームが決めます。
# Context: Console switch name: the momentary Select switch. Room: ~12 characters.
shell-console-select = Select
# Context: Console switch name: TV type, Color or black and white. Room: ~16 characters.
shell-console-tv-type = TV タイプ
# Context: Console switch name: the left player's difficulty. Room: ~16 characters.
shell-console-left-difficulty = 左の難易度
# Context: Console switch name: the right player's difficulty. Room: ~16 characters.
shell-console-right-difficulty = 右の難易度
# Context: Position of the TV type switch: colour picture. Room: ~6 characters on a button.
shell-console-color = カラー
# Context: Position of the TV type switch: black and white picture. Room: ~6 characters on a button.
shell-console-bw = 白黒
# Context: Position A of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-a = A
# Context: Position B of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-b = B
# Context: Position A of a difficulty switch in a tooltip or menu: the harder setting. Room: ~16 characters.
shell-console-a-pro = A（プロ）
# Context: Position B of a difficulty switch in a tooltip or menu: the easier setting. Room: ~16 characters.
shell-console-b-amateur = B（アマチュア）
# Context: What a screen reader says for one position button; $switch is the switch's name, $position the position. Read by screen readers only.
shell-console-switch-position = { $switch } { $position }
# Context: Tooltip of a position button; $switch is the switch's name, $position the position's name. Room: one line.
shell-console-flip-hint = { $switch } { $position }。スイッチを切り替えます。
# Context: A console tooltip followed by its key; $what is the tooltip's sentence, $key the key, never translated. Room: one line.
shell-console-shortcut-hint = { $what } ショートカット: { $key }。

## Who the interface is for (UX-B1).

# Context: Name of the Player view in the view selectors. Room: ~12 characters.
shell-audience-player = プレイヤー
# Context: Name of the Developer view in the view selectors. Room: ~12 characters.
shell-audience-developer = 開発者
# Context: First-run answer to "How will you use TopEmu?": the Player view. Room: ~24 characters.
shell-audience-play-games = ゲームを遊ぶ
# Context: First-run answer to "How will you use TopEmu?": the Developer view. Room: ~24 characters.
shell-audience-make-games = ゲームを作る・デバッグする

## Hosted libretro cores: menu, command palette and status bar (E3.8-2).

# Context: Game menu item and command palette row: pick a ROM and open it with a hosted libretro core. Room: ~32 characters.
shell-menu-open-with-libretro = libretro コアで開く…
# Context: Settings menu item and command palette row: open Settings on the Libretro cores page. Room: ~24 characters.
shell-menu-libretro-cores = Libretro コア…
# Context: Status line chip while a hosted libretro core is running without a version string; $name is the core's name. Room: ~28 characters.
shell-chip-hosted-core = コア: { $name }
# Context: Status line chip while a hosted libretro core is running; $name is the core's name, $version its version. Room: ~36 characters.
shell-chip-hosted-core-version = コア: { $name } { $version }
# Context: Tooltip and screen reader description of the hosted core chip without a version; $name is the core's name. Room: one sentence.
shell-chip-hosted-core-description = ホストされた libretro コア { $name } で実行中。
# Context: Tooltip and screen reader description of the hosted core chip; $name is the core's name, $version its version. Room: one sentence.
shell-chip-hosted-core-version-description = ホストされた libretro コア { $name } { $version } で実行中。
# Context: Hosted core chip tooltip appending a serialization note; $base is the description sentence above, $note is the host note. Room: two sentences.
shell-chip-hosted-core-serialization = { $base } { $note }

## PC-FX audio and CD debugger
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX sound chip. A hardware name. Room: ~16 characters.
shell-pcfx-audio = SoundBox
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX disc drive and its KING controller. Room: ~16 characters.
shell-pcfx-cd = KING CD
# Context: KING CD debugger panel, value of the phase row: the SCSI data-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-data-out = データ出力
# Context: KING CD debugger panel, value of the phase row: the SCSI message-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-message-out = メッセージ出力
# Context: KING CD debugger panel, value of the CD-DA row: audio playback is in fast scan. Also used by the PC Engine CD panel. Room: ~16 characters.
shell-pcfx-scanning = スキャン中
# Context: SoundBox debugger panel, row label for two numbers: clocks to the next ADPCM nibble and the next tick of the base rate, both in half clocks. Room: ~48 characters.
shell-pcfx-adpcm-timing = ニブルまでの残り刻み / 次の基準刻み（半クロック）
# Context: SoundBox debugger panel, row label for a running count of the ADPCM words read from memory. Room: ~28 characters.
shell-pcfx-adpcm-words = 読み出したADPCMワード数
# Context: SoundBox debugger panel, row label of one ADPCM channel: the word being decoded and which 4-bit part of it comes next. Room: ~32 characters.
shell-pcfx-adpcm-word-nibble = バッファ内のワード / 次のニブル
# Context: SoundBox debugger panel, row label of one ADPCM channel: the change still to be applied to the output and the base ticks left to apply it. Room: ~36 characters.
shell-pcfx-adpcm-step = 保留中の増分 / 残り基準刻み数
# Context: KING CD debugger panel, row label: the next audio sector to play, as a block number and as minutes, seconds and frames. Keep LBA and MSF. Room: ~36 characters.
shell-pcfx-next-audio = 次の音声セクター（LBA / MSF）
# Context: KING CD debugger panel, row label: the next data sector to read, as a block number, as a disc time, and the clocks until it arrives. Keep LBA and MSF. Room: ~48 characters.
shell-pcfx-next-read = 次のデータセクター（LBA / MSF / 残りクロック）
# Context: KING CD debugger panel, row label: the position of the current sample inside its audio sector. Room: ~28 characters.
shell-pcfx-cd-sample = CD-DAサンプル番号
# Context: KING CD debugger panel, heading above the bytes and name of the last SCSI command. Room: ~32 characters.
shell-pcfx-cdb = SCSIコマンドバイト
# Context: KING CD debugger panel, title of a collapsible section listing the SCSI registers of the KING chip. Room: ~32 characters.
shell-pcfx-king-registers = KINGのSCSIレジスター
# Context: SoundBox debugger panel, row label for two running counts: stereo CD audio samples received, and those that were not silence. Also in the KING CD panel. Room: ~36 characters.
shell-pcfx-cdda-pairs = CD-DAペア数 / 非ゼロのペア数
# Context: KING CD debugger panel, row label for the drive's status byte and its sense (error) bytes. Room: ~28 characters.
shell-pcfx-scsi-status = SCSIステータス / センス情報

# Context: Debugger tab: PC Engine sound generator and ADPCM state. Chip names stay as they are. Room: ~20 characters.
shell-pce-audio = PSG / ADPCM
# Context: Debugger tab: PC Engine CD drive state. Product name. Room: ~20 characters.
shell-pce-cd = CD-ROM²
# Context: Note beside the channel mute boxes: muting changes what is heard, not the emulation. Room: one line.
shell-pce-listening = ミュートは再生音にのみ適用されます。
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-channel = チャンネル { $n }
# Context: Checkbox: silence one sound channel. Room: ~12 characters.
shell-pce-mute = ミュート
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-off = オフ
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-dda = DAC 直接出力
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-noise = ノイズ
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave = 波形
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-psg-counter = カウンター { $counter } · 周期 { $period }
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave-position = 波形 RAM [{ $position }] · { $wave }
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-playing = 再生中
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-stopped = 停止
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-paused = 一時停止
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-inactive = 非アクティブ
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-pointers = アドレス / 読み出し / 書き込み
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-length = 長さ
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-decoder = 予測値 / ステップインデックス
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-nibble = ニブル
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-low = 下位
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-high = 上位
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-buffers = 読み出し / 書き込みバッファー
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-timing = 読み出し / 書き込み / DMA / 位相ティック
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-phase = デコーダー位相
# Context: Checkbox that starts recording CD bus phases and data sectors. Room: ~44 characters.
shell-pce-cd-trace = CD のフェーズとデータセクターを記録
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-toc = ディスクの目次
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-commands = 最近のコマンド
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-unknown-command = 不明なコマンド
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-phases = フェーズ履歴
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sectors = データセクター履歴
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-columns = 基準ティック · LBA · MSF · 結果
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-read = 読み出し済み
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-unreadable = 読み出し不可
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-port = ポート
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-base = ベース
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-offset = オフセット
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-increment = 増分
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-address = アドレス
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-tick = 基準ティック
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-phase = バスフェーズ
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-position = 位置（LBA / MSF）
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-cd-sample = CD-DA サンプル / サブコードシンボル
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-disc = ディスク
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-tray-open = トレイ開
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-no-disc = ディスクなし
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-bram = BRAM
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-locked = ロック中
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-unlocked = ロック解除
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-next-sector = 次のデータセクター（LBA / MSF / ティック）
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-queue = 残りセクター / FIFO バイト数
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-fader = フェーダーレジスター / 残りティック
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-track = トラック
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-kind = 種類
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-data = データ
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-audio-track = オーディオ
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-lead-out = リードアウト
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-bus-free = バスフリー
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-command = コマンド
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-busy = ビジー
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-data-in = データ入力
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-status = ステータス
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-message-in = メッセージ入力
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade = アーケードカード
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ram = アーケードカード RAM
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ports = アーケードカードのポート

## Atari chip debugger pages (GTIA and POKEY).

# Context: GTIA page when the registers cannot be read. Room: one line.
shell-gtia-unavailable = この時点では GTIA ビューアーを使用できません。
# Context: GTIA page heading over the colour register swatches. Room: ~24 characters.
shell-gtia-colours = カラーレジスタ
# Context: GTIA page heading over the player and missile table. Room: ~30 characters.
shell-gtia-objects = プレイヤーとミサイル
# Context: Column heading: the player or missile. Room: ~10 characters.
shell-gtia-object = オブジェクト
# Context: Column heading: horizontal position. Room: ~10 characters.
shell-gtia-position = 位置
# Context: Column heading: size multiplier. Room: ~10 characters.
shell-gtia-width = 幅
# Context: Column heading: graphics bits. Room: ~10 characters.
shell-gtia-graphics = グラフィック
# Context: Shown when the four missiles act as a fifth player. Room: one line.
shell-gtia-fifth = ミサイルは 5 番目のプレイヤーになります。
# Context: Shown when overlapping players mix their colours. Room: one line.
shell-gtia-multicolour = 重なったプレイヤーは色が混ざります。
# Context: GTIA page heading over the collision matrix. Room: ~24 characters.
shell-gtia-collisions = 衝突
# Context: GTIA page heading of the debug render. Room: ~24 characters.
shell-gtia-render = デバッグ描画
# Context: Checkbox that turns the debug render on. Room: ~40 characters.
shell-gtia-render-show = デバッグ描画を表示
# Context: Note under the debug render checkbox. Room: a paragraph.
shell-gtia-render-note = オブジェクトごとに固定色を使う別画像です。ゲーム画面やエミュレーションは一切変わりません。
# Context: Debug render view choice: visible area only. Room: ~20 characters.
shell-gtia-render-window = 表示領域
# Context: Debug render view choice: whole raster. Room: ~24 characters.
shell-gtia-render-raw = 全カラークロック
# Context: Shown before the first frame exists. Room: one line.
shell-gtia-render-waiting = フィールドを実行すると画像が表示されます。
# Context: Debug render layer toggle. Room: ~20 characters.
shell-gtia-layer-background = 背景
# Context: Debug render layer toggle for data of GTIA modes 9 and 11. Room: ~24 characters.
shell-gtia-layer-mode-data = GTIA モードのデータ
# Context: Legend of the debug render: blanked area. Room: ~20 characters.
shell-gtia-render-blank = ブランク
# Context: Legend of the debug render: priority conflict drawn black by the chip. Room: ~24 characters.
shell-gtia-render-conflict = 優先順位の競合
# Context: POKEY page when the chip cannot be read. Room: one line.
shell-pokey-unavailable = この時点では POKEY ビューアーを使用できません。
# Context: Heading of one sound channel; $number is 1 to 4. Room: ~16 characters.
shell-pokey-channel = チャンネル { $number }
# Context: Checkbox that silences a channel. Room: ~10 characters.
shell-pokey-mute = ミュート
# Context: Checkbox that plays only the chosen channels. Room: ~10 characters.
shell-pokey-solo = ソロ
# Context: Note above the channels. Room: one line.
shell-pokey-mix-note = ミュートとソロは再生にのみ影響します。ソロが優先されます。
# Context: Button that clears mute and solo. Room: ~30 characters.
shell-pokey-reset = ミュートとソロを解除
# Context: Channel waveform: a plain square wave. Room: ~24 characters.
shell-pokey-tone-pure = 純音
# Context: Channel waveform: a square wave with gaps. Room: ~24 characters.
shell-pokey-tone-gated = ゲート付きの音
# Context: Channel waveform: noise from the 9 or 17 bit generator. Room: ~30 characters.
shell-pokey-noise-long = 長周期多項式ノイズ
# Context: Channel waveform: noise from the 4 bit generator. Room: ~24 characters.
shell-pokey-noise-poly4 = 4 ビットノイズ
# Context: Channel holds its level without a waveform. Room: ~24 characters.
shell-pokey-volume-only = 音量のみ
# Context: Channel volume and current output level, both 0 to 15. Room: one line.
shell-pokey-volume = 音量 { $volume } · 出力 { $level }
# Context: Channel divider clock and current count. Room: one line.
shell-pokey-clock = クロック { $clock } · カウンター { $counter }
# Context: Value of the divider clock: the chip's own clock. Room: ~20 characters.
shell-pokey-clock-input = チップ入力
# Context: Value of the divider clock: the paired channel. Room: ~20 characters.
shell-pokey-clock-linked = ペアのチャンネル
# Context: Channel is the low byte of a 16-bit pair. Room: one line.
shell-pokey-low-of-pair = 連結ペアの下位側
# Context: Input clocks between two pulses of a channel. Room: one line.
shell-pokey-period = 周期 { $clocks } クロック
# Context: POKEY page heading over the interrupt table. Room: ~24 characters.
shell-pokey-irq = 割り込み
# Context: Column heading: interrupt enabled. Room: ~12 characters.
shell-pokey-enabled = 有効
# Context: Column heading: interrupt waiting. Room: ~12 characters.
shell-pokey-pending = 保留中
# Context: POKEY page heading over the paddle inputs. Room: ~24 characters.
shell-pokey-pots = ポット入力
# Context: A pot input is still being measured. Room: ~14 characters.
shell-pokey-pot-tracking = 計測中
# Context: A pot input has crossed its threshold. Room: ~20 characters.
shell-pokey-pot-above = しきい値超え
# Context: POKEY page heading over keyboard and serial status. Room: ~40 characters.
shell-pokey-keyboard = キーボードとシリアルの状態
# Context: Status flag set. Room: one line.
shell-pokey-framing-error = シリアルのフレーミングエラー
# Context: Status flag set. Room: one line.
shell-pokey-key-overrun = キーボードのオーバーラン
# Context: Status flag set. Room: one line.
shell-pokey-serial-overrun = シリアルのオーバーラン
# Context: The serial input pin reads high. Room: one line.
shell-pokey-serial-high = シリアル入力は High
# Context: Status flag set. Room: one line.
shell-pokey-shift-down = Shift が押されています
# Context: Status flag set. Room: one line.
shell-pokey-key-down = キーが押されています
# Context: Status flag set. Room: one line.
shell-pokey-serial-busy = シリアル入力は受信中


## PC Engine debugger symbols and guest output

# Context: Button: run to the next source line. Room: ~20 characters.
shell-debugger-pce-step-source = ソースステップ
# Context: Tooltip of the button that runs to the next source line. Room: one line.
shell-debugger-pce-step-source-help = 呼び出し先に入り、次のソース行まで実行
# Context: Window title: text printed by the running PC Engine program. Room: ~40 characters.
shell-debugger-pce-console = PCエンジン デバッグコンソール
# Context: Placeholder of the breakpoint field; the words show the accepted forms. Room: ~40 characters.
shell-debugger-pce-break-hint = ファイル:行、ラベル、またはバンク:オフセット
# Context: Window title: names from the program's symbol file. Room: ~20 characters.
shell-debugger-pce-symbols = シンボル
# Context: Placeholder of the symbol search field. Room: ~30 characters.
shell-debugger-pce-symbol-search = 名前、アドレス、ファイル
# Context: Symbol list: the search found nothing. Room: one line.
shell-debugger-pce-symbol-empty = 一致するシンボルがありません。
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-listing = 逆アセンブリに移動
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-break = ブレークポイントを設定
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-memory = メモリで開く
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-copy = すべてコピー
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-clear = 消去
# Context: Debug console: how many old lines were removed. Room: ~40 characters.
shell-debugger-pce-dropped = { $count } 行を破棄
# Context: Debug console: shown while nothing was printed. Room: one line.
shell-debugger-pce-waiting = PCエンジンのデバッグ出力を待っています。
# Context: Debug console field: CPU address whose writes are printed. Room: ~24 characters.
shell-debugger-pce-print-address = 書き込みアドレス
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-enable = 出力ルールを有効化
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-disable = 無効化
# Context: Debug console: which address is printed; $address is hexadecimal. Room: one line.
shell-debugger-pce-print-active = { $address } への書き込みを出力中
# Context: Debug console: the typed address was not understood. Room: one line.
shell-debugger-pce-print-invalid = 16進数のCPUアドレス、またはバンク:オフセットを入力してください。
# Context: One line of the debug console; $edge is a time and $text comes from the program. Room: one line.
shell-debugger-pce-console-line = [PCE { $edge } ティック] { $text }
## PC Engine bus and IRQ timing.

# Context: PC Engine debugger timing panel label.
shell-pce-timing = バス / IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-record = タイミングを記録
# Context: PC Engine debugger timing panel label.
shell-pce-timing-clear = 履歴を消去
# Context: PC Engine debugger timing panel label.
shell-pce-timing-counts = 記録の途切れ { $gaps } · 破棄した行: 待ち { $waits }、命令 { $instructions }、IRQ { $irqs }
# Context: PC Engine debugger timing panel label.
shell-pce-timing-unit = 時刻はマスタークロック単位です。新しい行から表示します。
# Context: PC Engine debugger timing panel label.
shell-pce-timing-waits = 映像バスの待ち時間
# Context: PC Engine debugger timing panel label.
shell-pce-timing-instructions = 速度切り替えとブロック転送
# Context: PC Engine debugger timing panel label.
shell-pce-timing-irqs = IRQ の遅延
# Context: PC Engine debugger timing panel label.
shell-pce-timing-access = アクセス
# Context: PC Engine debugger timing panel label.
shell-pce-timing-request = 要求
# Context: PC Engine debugger timing panel label.
shell-pce-timing-strobe = ストローブ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-end = 完了
# Context: PC Engine debugger timing panel label.
shell-pce-timing-fixed = 固定待ち
# Context: PC Engine debugger timing panel label.
shell-pce-timing-contention = 競合待ち
# Context: PC Engine debugger timing panel label.
shell-pce-timing-read = 読み出し
# Context: PC Engine debugger timing panel label.
shell-pce-timing-write = 書き込み
# Context: PC Engine debugger timing panel label.
shell-pce-timing-start = 開始
# Context: PC Engine debugger timing panel label.
shell-pce-timing-duration = 所要時間
# Context: PC Engine debugger timing panel label.
shell-pce-timing-cycle = 初期サイクル
# Context: PC Engine debugger timing panel label.
shell-pce-timing-block-bytes = 読み出し / 書き込みバイト数
# Context: PC Engine debugger timing panel label.
shell-pce-timing-source = 発生元
# Context: PC Engine debugger timing panel label.
shell-pce-timing-asserted = アサート
# Context: PC Engine debugger timing panel label.
shell-pce-timing-eligible = 有効
# Context: PC Engine debugger timing panel label.
shell-pce-timing-accepted = 受理
# Context: PC Engine debugger timing panel label.
shell-pce-timing-handler = ハンドラー
# Context: PC Engine debugger timing panel label.
shell-pce-timing-timer = タイマー

## PC Engine debugger diagnostics and coverage export.

# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults = ゲストの問題
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-record = 検出を有効にする
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-empty = 検出結果はまだありません。
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-pad = 選択から { $clocks } マスタークロックでパッドを読み出しました。通常は約 27 クロック待ちます。発生回数 { $count }。
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-palette = 表示中にパレットを書き換えました。実機では画面に乱れが出ることがあります。発生回数 { $count }。
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-block = ブロック転送中に { $irq } を検出し、その後解除されました。観測間隔は { $clocks } マスタークロックです。発生回数 { $count }。
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copy = ca65 ソースをコピー
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copied = バンク別のカバレッジを ca65 ソースとしてコピーしました。
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-export-error = カバレッジをエクスポートできませんでした。

## PC-FX debugger

# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX video chips. Room: ~16 characters.
debug-fx-video = ビデオ
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX chip event history. Room: ~16 characters.
debug-fx-events = イベント
# Context: PC-FX video debugger panel, VDC pages, page button that shows the background tiles in video memory. Room: ~10 characters.
debug-fx-tiles = タイル
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks which group of 256 tiles to show. Room: ~14 characters.
debug-fx-tile-page = タイルページ
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the palette used to draw the tiles. Room: ~12 characters.
debug-fx-palette = パレット
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the sprite to show. Room: ~12 characters.
debug-fx-sprite = スプライト
# Context: PC-FX video debugger panel, position of the raster beam; $line is the raster line, $clock the clock inside that line. Room: ~28 characters.
debug-fx-beam = 走査線 { $line } · クロック { $clock }
# Context: PC-FX video debugger panel, title of the collapsible register list. Also a page button in the PC-FXGA Aurora panel. Room: ~14 characters.
debug-fx-registers = レジスター
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the register names. Room: ~12 characters.
debug-fx-register = レジスター
# Context: PC-FX video debugger panel, button under a preview that saves it as a picture file; it opens a file picker. Room: ~16 characters.
debug-fx-save-png = PNG を保存…
# Context: PC-FX video debugger panel, warning shown under a preview when its picture file could not be made. Room: one line.
debug-fx-png-error = PNG をエンコードできませんでした。
# Context: PC-FX debugger panels, placeholder while the panel waits for its first data from the running console. Room: ~28 characters.
debug-fx-reading = セッションを読み取り中…
# Context: PC-FX video debugger panel, KING page, row label: the color mode number of the background layer. Room: ~16 characters.
debug-fx-mode = モード
# Context: PC-FX video debugger panel, KING and HuC6261 pages, label of a layer's drawing priority number. Room: ~14 characters.
debug-fx-priority = 優先度
# Context: PC-FX video debugger panel, KING page, row label for the horizontal and vertical scroll of the layer. Room: ~18 characters.
debug-fx-scroll = スクロール X / Y
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's main tile map. Room: ~18 characters.
debug-fx-main = メインマップ
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's second tile map. Room: ~18 characters.
debug-fx-sub = サブマップ
# Context: PC-FX video debugger panel, KING page, row label, answered On or Off: whether the layer repeats past its edges. Room: ~22 characters.
debug-fx-wrap = 座標の折り返し
# Context: PC-FX video debugger panel, KING page, row label of the rotation and scaling matrix; 8.8 is the fixed-point format, keep it. Room: ~24 characters.
debug-fx-matrix = アフィン行列 (8.8)
# Context: PC-FX video debugger panel, KING page, row label: the point the layer rotates and scales around. Room: ~20 characters.
debug-fx-center = アフィン変換の中心
# Context: PC-FX video debugger panel, KING page, title of the collapsible list of memory-fetch instructions. Also a filter checkbox in the PC-FX events panel. Room: ~22 characters.
debug-fx-program = KING マイクロプログラム
# Context: PC-FX video debugger panel, KING page, hint above the layer preview: the picture uses present memory and scroll values, not those of each past line. Room: one line.
debug-fx-king-preview = 全行のプレビューに現在の KRAM と走査線ラッチを使用します。
# Context: PC-FX video debugger panel, KRAM page, label of the address field; addresses count 16-bit words. Room: ~18 characters.
debug-fx-word-address = ワードアドレス
# Context: PC-FX video debugger panel, KRAM page, tooltip of the left arrow button. Room: ~20 characters.
debug-fx-previous = 前のページ
# Context: PC-FX video debugger panel, KRAM page, tooltip of the right arrow button. Room: ~20 characters.
debug-fx-next = 次のページ
# Context: PC-FX video debugger panel, KRAM page, line above the memory table; $page is a number, $bank is A or B. Room: ~28 characters.
debug-fx-kram-location = ページ { $page } · バンク { $bank }
# Context: PC-FX debugger panels, value of a yes/no row: the feature is on. Room: ~8 characters.
debug-fx-on = オン
# Context: PC-FX debugger panels, value of a yes/no row: the feature is off. Also the Rainbow decoder's state when it is disabled. Room: ~8 characters.
debug-fx-off = オフ
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is waiting for work. Room: ~24 characters.
debug-fx-idle = 待機
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is looking for the byte that starts a block. Room: ~24 characters.
debug-fx-search-marker = マーカーを検索中
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the byte that tells the block's type. Also the row label for that byte. Room: ~24 characters.
debug-fx-marker = ブロックマーカー
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the block's length. Room: ~24 characters.
debug-fx-block-size = ブロックサイズを読み取り中
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the quantization tables. Room: ~24 characters.
debug-fx-tables = テーブルを読み取り中
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder finished the block. Room: ~24 characters.
debug-fx-complete = 完了
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the block's data is invalid. Room: ~24 characters.
debug-fx-malformed = 不正なブロック
# Context: PC-FX video debugger panel, Rainbow page, decoder state: no valid block start was found. Also a row label answered On or Off. Room: ~24 characters.
debug-fx-no-header = ヘッダーなし
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the data did not arrive in time. Room: ~24 characters.
debug-fx-underrun = アンダーラン
# Context: PC-FX video debugger panel, Rainbow page, row label: what the picture decoder is doing. Room: ~20 characters.
debug-fx-phase = デコーダーの状態
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: lines left in the display window and the row being shown. Room: ~36 characters.
debug-fx-window-row = ウィンドウ残量 / 出力行
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: bytes left in the block and bytes searched for its start. Room: ~32 characters.
debug-fx-bytes = 残りバイト / スキャン済み
# Context: PC-FX video debugger panel, Rainbow page, row label: pixels decoded from run-length data. Keep RLE. Room: ~20 characters.
debug-fx-rle-pixels = RLE ピクセル
# Context: PC-FX video debugger panel, Rainbow page, row label for three numbers: the JPEG decoder's column, block and bit position. Room: ~32 characters.
debug-fx-jpeg-position = JPEG 列 / ブロック / ビット
# Context: PC-FX video debugger panel, Rainbow page, row label answered On or Off: the decoder started again at a marker. Room: ~22 characters.
debug-fx-marker-restart = マーカーによる再開
# Context: PC-FX video debugger panel, Rainbow page, shown instead of the preview before any picture strip was decoded. Room: ~40 characters.
debug-fx-no-strips = デコード済みの帯がありません。
# Context: PC-FX video debugger panel, HuC6261 page, hint above the layer table: the rows follow the order in use, from the back layer to the front one. Room: one line.
debug-fx-mixer-order = ラッチ済みの優先順 (奥から手前)。
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the layer names. Room: ~12 characters.
debug-fx-plane = プレーン
# Context: PC-FX video debugger panel, HuC6261 page, column heading answered On or Off: whether the layer is shown. Room: ~12 characters.
debug-fx-enabled = 有効
# Context: PC-FX video debugger panel, HuC6261 page, column heading: which pair of blending factors the layer uses. Room: ~14 characters.
debug-fx-blend-pair = ブレンド係数ペア
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the first palette entry of the layer. Room: ~18 characters.
debug-fx-palette-offset = パレットオフセット
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the background of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-bg = VDC 背景
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the sprites of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-sprites = VDC スプライト
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value as last written. Room: ~12 characters.
debug-fx-live = 現在値
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value the chip is using now. Room: ~12 characters.
debug-fx-latched = ラッチ値
# Context: PC-FX events debugger panel, button that starts recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-start = 記録を開始
# Context: PC-FX events debugger panel, button that stops recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-stop = 記録を停止
# Context: PC-FX events debugger panel, button that discards the recorded events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-clear = 履歴を消去
# Context: PC-FX events debugger panel, hint shown while recording is off. "Start capture" is the button above it. Room: one line.
debug-fx-capture-hint = 記録を開始してから実行またはステップ実行すると、イベントが記録されます。
# Context: PC-FX events debugger panel, shown while recording is on but nothing was recorded. Room: one line.
debug-fx-no-events = まだイベントが記録されていません。
# Context: PC-FX events debugger panel, first choice of the Field list: always follow the newest field. Room: ~18 characters.
debug-fx-latest = 最新のフィールド
# Context: PC-FX events debugger panel, label of the list that picks the recorded video field (half of a frame). Room: ~10 characters.
debug-fx-field-picker = フィールド
# Context: PC-FX events debugger panel, entry of the Field list; $field is its number, $tick the machine time it started at. Room: ~36 characters.
debug-fx-field = フィールド { $field } · ティック { $tick }
# Context: PC-FX events debugger panel, warning when a field had more events than fit; $count is how many were lost. Room: ~32 characters.
debug-fx-dropped = 欠落したイベント: { $count }
# Context: PC-FX events debugger panel, filter checkbox: writes to chip registers. Room: ~16 characters.
debug-fx-writes = チップへの書き込み
# Context: PC-FX events debugger panel, filter checkbox: disc sectors read. Room: ~16 characters.
debug-fx-sectors = CD セクター
# Context: PC-FX events debugger panel, filter checkbox: picture blocks of the Rainbow chip. Room: ~18 characters.
debug-fx-rainbow-blocks = Rainbow ブロック
# Context: PC-FX events debugger panel, filter checkbox and event text: the console was reset. A noun. Room: ~12 characters.
debug-fx-reset = リセット
# Context: PC-FX events debugger panel, name of the picture that places the events of a field by line and dot. Room: ~18 characters.
debug-fx-map = フィールドマップ
# Context: PC-FX events debugger panel, note under the field map telling what its axes are. Keep the arrows. Room: ~48 characters.
debug-fx-axes = 走査線 ↓ · ラスター切り替えからのドット →
# Context: PC-FX events debugger panel, line above the event list; $count is the number of events left by the filters. Room: ~28 characters.
debug-fx-event-count = 表示中のイベント: { $count }
# Context: PC-FX events debugger panel, event detail, who made the write when it was not the console's processor: the emulator or debugger. Fills $actor of the next message. Room: ~12 characters.
debug-fx-host = ホスト
# Context: PC-FX events debugger panel, event detail of a write; $address is the hexadecimal address, $actor is "Host" or a V810 program address. Room: one line.
debug-fx-writer = バスアドレス { $address } · 発行元 { $actor }
# Context: PC-FX events debugger panel, event detail of a KING memory fetch; $word is the memory word address or a dash, $accepted is On or Off. Room: one line.
debug-fx-fetch-detail = KRAM ワード { $word } · バンク一致 { $accepted }
# Context: PC-FX events debugger panel, event detail, button that shows the instruction in the disassembly. Room: ~22 characters.
debug-fx-listing = 逆アセンブリで表示
# Context: PC-FX events debugger panel, added after a field's name: recording started in the middle of it. Room: ~10 characters.
debug-fx-partial = 部分記録
# Context: PC-FX events debugger panel, added after a field's name: the field has not ended yet. An adjective. Room: ~10 characters.
debug-fx-open = 記録中
# Context: PC-FX events debugger panel, event text: a register write; $chip is a chip name, $port and $value are hexadecimal. Room: ~48 characters.
debug-fx-write = { $chip } 書き込み { $port } ← { $value }
# Context: PC-FX events debugger panel, event text: the interrupt lines changed; $lines is hexadecimal, $level a number or a dash. Room: ~48 characters.
debug-fx-irq = IRQ ライン { $lines } · V810 レベル { $level }
# Context: PC-FX events debugger panel, event text: the processor took an interrupt; $code is its hexadecimal exception code. Room: ~32 characters.
debug-fx-irq-accept = V810 が IRQ { $code } を受理
# Context: PC-FX events debugger panel, event text: a DMA byte was acknowledged; $initiator is a chip name, $lane the byte's number, $address and $value are hexadecimal. Room: ~48 characters.
debug-fx-ack = { $initiator } ACK バイト { $lane } · { $address } ← { $value }
# Context: PC-FX events debugger panel, event text: added after a DMA event: no memory exists at the address written. Room: ~28 characters.
debug-fx-unmapped = 未実装の書き込み先
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: a data sector. Room: ~10 characters.
debug-fx-data = データ
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: only the sector's header was read. Room: ~10 characters.
debug-fx-header = ヘッダー
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: an audio sector. Room: ~10 characters.
debug-fx-audio = 音声
# Context: PC-FX events debugger panel, event text: a disc sector was read; $lba is its block number, $kind is Data, Header or Audio. Room: ~32 characters.
debug-fx-sector = CD セクター { $lba } · { $kind }
# Context: PC-FX events debugger panel, event text: the KING chip ran a fetch instruction; $slot is its number, $instruction is hexadecimal, $dot the position on the line. Room: ~52 characters.
debug-fx-slot = KING スロット { $slot } · { $instruction } · フェッチドット { $dot }
# Context: PC-FX events debugger panel, event text: the Rainbow chip changed state on a picture block; $marker is hexadecimal, $state is a decoder state such as "Complete". Room: ~48 characters.
debug-fx-block = Rainbow ブロック { $marker } · { $state }
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the gamepad ports. Room: ~20 characters.
debug-fx-input = コントローラーポート
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the system control registers. Room: ~20 characters.
debug-fx-system = システム制御
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the timer. Room: ~12 characters.
debug-fx-timer = タイマー

## Atari 5200 video debugger

# Context: Atari 5200 debugger, Display list and ANTIC DMA panels before any video frame was captured. Room: one line.
debug-a5200-wait = Atari 5200 を実行またはステップ実行して映像処理を記録します。
# Context: Atari 5200 display list debugger: collapsible heading over the bytes the selected line reads. LMS is the ANTIC "load memory scan" instruction flag. Room: ~30 characters.
debug-a5200-screen-memory = LMS 画面メモリ
# Context: Atari 5200 display list debugger: collapsible heading over the pictures of the character sets. Room: ~24 characters.
debug-a5200-charset = 文字セット
# Context: Atari 5200 debugger: heading over the player/missile graphics, and the ANTIC DMA map legend entry for their fetches. Room: ~24 characters.
debug-a5200-player-missile = プレイヤー／ミサイル
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per scanline. Room: ~30 characters.
debug-a5200-single-line = 単一走査線の解像度
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per two scanlines. Room: ~30 characters.
debug-a5200-double-line = 二重走査線の解像度
# Context: Atari 5200 display list debugger: caption over the missile graphics column. Room: ~12 characters.
debug-a5200-missiles = ミサイル
# Context: Atari 5200 display list debugger: caption over one player graphics column; $number is 0 to 3. Room: ~12 characters.
debug-a5200-player = プレイヤー { $number }
# Context: Row of the Atari 5200 display list: a blank-line instruction; $count is the number of blank scanlines, 1 to 8. Room: ~16 characters.
debug-a5200-blank = 空白行 × { $count }
# Context: Row of the Atari 5200 display list: an ANTIC graphics or text mode; $mode is one hex digit. Room: ~12 characters.
debug-a5200-mode = モード { $mode }
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU had this cycle. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-cpu = CPU
# Context: Atari 5200 ANTIC DMA map, legend and cell details: memory refresh had this cycle. Room: ~28 characters.
debug-a5200-refresh = メモリリフレッシュ
# Context: Atari 5200 ANTIC DMA map, legend and cell details: display list fetch. Also the name of the display list debugger tab. Room: ~28 characters.
debug-a5200-dl = 表示リスト
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the address operand of a display list instruction. Room: ~28 characters.
debug-a5200-lms = LMS
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of a character code (which character to draw). Room: ~28 characters.
debug-a5200-name = 文字コード
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the pixel data of a character. Room: ~28 characters.
debug-a5200-data = 文字データ
# Context: Atari 5200 ANTIC DMA map, legend and cell details: one fetch serving as both character code and character data. Room: ~28 characters.
debug-a5200-name-data = 文字コードとデータ
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of bitmap screen data. Room: ~28 characters.
debug-a5200-playfield = プレイフィールド
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU was stopped by the WSYNC register. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-wsync = WSYNC
# Context: Atari 5200 ANTIC DMA map, legend and cell details: nobody used the cycle. Room: ~28 characters.
debug-a5200-idle = 待機
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the capture has no information about this cycle. Room: ~28 characters.
debug-a5200-unobserved = 未記録
# Context: Atari 5200 ANTIC DMA debugger: legend and event list entry for a CPU write to a hardware register. Room: ~24 characters.
debug-a5200-register-write = レジスタ書き込み
# Context: Atari 5200 ANTIC DMA debugger: the non-maskable interrupt, in the legend and event list. A hardware signal name. Room: ~12 characters.
debug-a5200-nmi = NMI
# Context: Atari 5200 ANTIC DMA debugger: an interrupt request from the POKEY chip, in the legend and event list. Room: ~16 characters.
debug-a5200-irq = POKEY IRQ
# Context: Atari 5200 ANTIC DMA debugger: selector for the page with the cycle-by-scanline map. Room: ~14 characters.
debug-a5200-grid = DMA マップ
# Context: Name of the Atari 5200 debugger tab about the cycles ANTIC takes from the CPU. Room: ~14 characters.
debug-a5200-dma = ANTIC DMA
# Context: Atari 5200 ANTIC DMA debugger: selector for the page listing register writes and interrupts. Room: ~14 characters.
debug-a5200-events = イベント
# Context: Atari 5200 ANTIC DMA debugger: selector for the page counting CPU cycles per scanline. Also used by the Atari 7800 DMA budget. Room: ~14 characters.
debug-a5200-budget = サイクル配分
# Context: Button in the Atari 5200 and 7800 DMA debuggers: jump to the selected instruction in the disassembly. Room: ~24 characters.
debug-a5200-listing = 逆アセンブリで表示
# Context: Atari 5200 ANTIC DMA debugger: the display list interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-dli = DLI
# Context: Atari 5200 ANTIC DMA debugger: the vertical blank interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-vbi = VBI
# Context: Atari 5200 ANTIC DMA debugger, event list: the moment the NMI line signals, followed by the interrupt name. Room: ~16 characters.
debug-a5200-edge = NMI エッジ
# Context: Atari 5200 ANTIC DMA debugger, event list: the CPU started an interrupt handler, followed by its name and address. Room: ~22 characters.
debug-a5200-entry = 割り込みルーチン開始
# Context: Atari 5200 ANTIC DMA cycle budget: label before the count for the whole screen. Room: ~12 characters.
debug-a5200-screen = 画面
# Context: Atari 5200 ANTIC DMA cycle budget: explains the "CPU/observed" number pairs below. Room: two lines.
debug-a5200-budget-description = CPU サイクル／記録したサイクル。DLI の走査線は画面の集計にも含まれます。
# Context: Atari 5200 ANTIC DMA debugger: empty state of the event list. Room: one line.
debug-a5200-no-events = レジスタ書き込みや割り込みは記録されていません。

## PC-FXGA debugger

# Context: PC-FXGA Aurora debugger panel, page button for one of the two picture buffers; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-buffer = 表示バッファー { $buffer }
# Context: PC-FXGA Aurora debugger panel, page button for the depth buffer of the 3D chip. Room: ~12 characters.
debug-fxga-depth = Z バッファー
# Context: PC-FXGA Aurora debugger panel, page button for the texture memory. Room: ~14 characters.
debug-fxga-texture = テクスチャー RAM
# Context: PC-FXGA Aurora debugger panel, label of the number field that picks the part of texture memory to show. Room: ~16 characters.
debug-fxga-bank = テクスチャーバンク
# Context: PC-FXGA Aurora debugger panel, position of the Aurora chip's raster beam; $line is the line, $dot the dot. Room: ~28 characters.
debug-fxga-beam = Aurora 走査線 { $line } · ドット { $dot }
# Context: PC-FXGA Aurora debugger panel, which picture buffer is on screen; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-front = 表示中のバッファー: { $buffer }
# Context: PC-FXGA Aurora debugger panel, hint above the depth buffer preview: brightness stands for the upper 8 bits of the depth. Room: one line.
debug-fxga-depth-preview = グレースケールは各 Z 値の上位バイトを表します。
# Context: PC-FXGA Aurora debugger panel, hint above the texture preview: brightness stands for the stored value; $bits is the size of one texel in bits. Room: one line.
debug-fxga-texture-preview = グレースケールは { $bits } ビットのテクセル値を表します。
# Context: PC-FXGA Aurora debugger panel, title of the collapsible list with the results of the last 3D vertex transform. Room: ~24 characters.
debug-fxga-results = 変換結果
# Context: PC-FXGA Aurora debugger panel, FIFO page, how full the command queue is; $used is a number of words out of 32. Keep FIFO. Room: ~24 characters.
debug-fxga-fifo = FIFO: { $used } / 32 ワード
# Context: PC-FXGA Aurora debugger panel, FIFO page, the command being received; $header is hexadecimal, $received and $target count its words. Room: ~48 characters.
debug-fxga-packet = パケット { $header } · データ { $received } / { $target } ワード
# Context: PC-FXGA Aurora debugger panel, FIFO page, heading above the list of the last commands. Room: ~20 characters.
debug-fxga-recent = 最近のコマンド
# Context: PC-FXGA Aurora debugger panel, FIFO page, shown while recording is on but no command has completed. Room: one line.
debug-fxga-no-commands = 記録中に完了したコマンドはありません。
# Context: PC-FXGA Aurora debugger panel, FIFO page, hint shown while recording is off. Room: one line.
debug-fxga-capture-commands = 完了したコマンドを記録するには、イベント記録を開始してください。
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip changed the buffer on screen or its interrupts; $buffer is 0 or 1, $causes is hexadecimal. Room: ~40 characters.
debug-fxga-state = Aurora バッファー { $buffer } · IRQ 要因 { $causes }
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip completed a command; $code is its hexadecimal number, $words the count of words after its header. Also in the Aurora panel. Room: ~36 characters.
debug-fxga-command = Aurora コマンド { $code } · データ { $words } ワード

## Atari 5200 guest diagnostics

# Context: Debugger tab that opens the panel listing likely bugs in the running game (the guest), not faults of the emulator. Room: ~24 characters.
debug-guest-faults = プログラムの不具合
# Context: Guest faults debugger panel: button that empties the list and lets every rule report again. Room: ~24 characters.
debug-guest-fault-again = 再検出を許可
# Context: Guest faults debugger panel: note above the findings, on systems where the detectors have no start button. Room: one or two lines.
debug-guest-fault-open = このページを開いている間だけ検出します。各ルールの報告は1回です。
# Context: Guest faults debugger panel: note when reads of memory the game never wrote cannot be detected. Room: one or two lines.
debug-guest-fault-no-ram = 未初期化メモリの検査は無効です。電源投入時から検出が動作している必要があります。
# Context: Guest faults debugger panel: empty state while the detectors run. Room: one line.
debug-guest-fault-empty = まだ検出されていません。
# Context: Button in the Atari 5200 code and data coverage panel: copy the disassembly as source for the MADS assembler (a program name). Room: ~24 characters.
shell-a5200-cdl-copy-mads = MADS ソースをコピー
# Context: Note in the Atari 5200 code and data coverage panel after the assembler source was copied. Room: one line.
shell-a5200-cdl-copied = カートリッジのソースをクリップボードにコピーしました。

# Context: Atari 5200 Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-a5200-fault-start = 検出を開始
# Context: Atari 5200 Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-a5200-fault-stop = 検出を停止
# Context: Atari 5200 Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-a5200-fault-clear = 検出結果を消去
# Context: Atari 5200 Guest faults panel: hint shown when the detectors were started too late to check for reads of unwritten RAM. Room: one or two lines.
debug-a5200-fault-cold = 書き込み前のRAM読み出しを調べるには、電源投入時から検出を有効にしてください。
# Context: Atari 5200 Guest faults panel: empty state while the detectors run. Room: one line.
debug-a5200-fault-empty = まだ何も検出されていません。
# Context: Atari 5200 Guest faults panel: title of a finding that may be intentional behaviour. Room: ~32 characters.
debug-a5200-observation = 観察結果
# Context: Atari 5200 Guest faults panel: title of a finding that is likely a bug in the game. Room: ~32 characters.
debug-a5200-fault = プログラムの不具合の可能性
# Context: Atari 5200 Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a5200-copy-prompt = プロンプトをコピー
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the display list wrapped within its 1 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-list = ANTICは表示リストの1 KiBページの末尾に達し、次のバイトを同じページの先頭から読みました。意図した動作の場合もあります。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): screen data wrapped within its 4 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-screen = ANTICは画面データの4 KiBページの末尾に達し、次のバイトを同じページの先頭から読みました。意図した動作の場合もあります。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a graphics base address has bits the hardware ignores. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-base = PMBASEまたはCHBASEに書いた値には、このアドレス境界でANTICが無視するビットが含まれています。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a display list interrupt nested inside another. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-dli = 前の表示リスト割り込みの処理中に次の割り込みが発生しました。次の割り込みまでに処理から戻るか確認してください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the vertical blank handler overran. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vbi = 次の垂直帰線期間が始まったときも、前回の処理が続いていました。戻るまでに行う処理の量を確認してください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an interrupt vector was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vector = 割り込み処理が、まだ書き込まれていないRAM上のベクターのバイトを読みました。割り込みを有効にする前に両方のバイトを書いてください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a POKEY interrupt was never acknowledged. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-irq = 同じPOKEY割り込み要因が、割り込み処理に3回入っても保留されたままでした。処理のどこでその要因を解除するか確認してください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an analog controller position was read too early. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-pot = ゲームが測定中にPOTレジスターを読みました。最終値が必要なら、ALLPOTの該当ビットが0になるまで待ってください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): RAM was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-ram = CPUが、まだ書き込まれていないRAMのバイトを読みました。プログラムがそのバイトをどこで初期化するか確認してください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the stack overflowed. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-stack = スタック上で256バイトを超えるデータを保持しようとして、まだ必要なバイトが上書きされました。プッシュとプルの数や、戻らない呼び出しを確認してください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the CPU stopped on a JAM instruction. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-jam = SALLYがJAM命令を読み込み、実行を停止しました。その命令と、そこに至るまでの流れを確認してください。
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a cartridge bank switch that looks accidental. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-hotspot = カートリッジのバンク切り替えアドレスに書き込みが発生しました。切り替え範囲の外からのインデックス付き書き込みか、命令に伴う補助的な書き込みです。アドレスと、切り替えが意図したものかを確認してください。
# Context: Atari 5200 Guest faults panel: where a finding happened. $address is a hex address, $frame and $line count the video frame and scanline, $slot is the machine cycle within the line. Room: one line.
debug-a5200-fault-facts = アドレス { $address } · フレーム { $frame } · ライン { $line } · サイクル { $slot }
# Context: Atari 5200 Guest faults panel: the byte involved in a finding; $value is hex. Added after the location line. Room: ~20 characters.
debug-a5200-fault-value = 値 { $value }
# Context: Line of the copied Atari 5200 finding prompt: $pc is the address of the CPU instruction, maybe with a symbol name. Room: one line.
debug-a5200-fault-pc = CPU命令 { $pc }
# Context: Question ending the copied prompt for a finding that may be intentional; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-observation = Atari 5200でこの動作が意図したものかを確認し、実機の動作を説明してください。
# Context: Question ending the copied prompt for a likely fault; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-fault = Atari 5200でこの結果が出た原因を調べ、必要であれば修正案を出してください。
# Context: MARIA display list tab in the Atari 7800 debugger.
debug-a7800-dl = MARIA 表示リスト

# Context: Empty state of the MARIA display list debugger.
debug-a7800-dl-wait = MARIA の DMA を待機中…

# Context: Zone list heading in the MARIA display list debugger.
debug-a7800-zones = ゾーン

# Context: Raster line selector in the MARIA display list debugger.
debug-a7800-lines = 走査線

# Context: Object list heading in the MARIA display list debugger.
debug-a7800-objects = オブジェクト

# Context: Heading above the indexed-colour object preview.
debug-a7800-object-preview = オブジェクトのプレビュー（パレット番号）

# Context: Atari 7800 debugger toolbar: button that runs to the next line of the loaded source file.
shell-debugger-step-source = ソースステップ
# Context: Atari 7800 debugger toolbar: tooltip of the "Step source" button. It follows calls into subroutines.
shell-debugger-step-source-help = 呼び出し先に入り、次のソース行まで実行

# Context: Atari 7800 debugger tab and headings above the recent opcode fetches.
debug-a7800-symbols = シンボルとソース
# Context: Atari 7800 debugger, Symbols and source panel: column header for the SALLY (6502) CPU address of each recently fetched opcode.
debug-a7800-fetch-address = SALLY アドレス
# Context: Atari 7800 debugger, Symbols and source panel: column header for the cartridge ROM offset each recently fetched opcode was read from.
debug-a7800-fetch-offset = ROM オフセット
# Context: Atari 7800 debugger, Symbols and source panel: shown in place of the recent opcode fetches table when nothing was captured.
debug-a7800-fetch-empty = このフィールドの命令フェッチは記録されていません。

## Atari 7800 graphics viewers

# Context: Debugger tab that opens the Atari 7800 graphics viewers (frame, character sheet, palettes, line buffers).
debug-a7800-gfx = グラフィックス
# Context: Atari 7800 debugger, Graphics panel: shown when the emulator cannot provide the graphics view at the current stopping point.
debug-a7800-gfx-unavailable = この時点ではグラフィックスビューアを使用できません。
# Context: Atari 7800 debugger, Graphics panel: tab showing the captured video frame.
debug-a7800-gfx-frame = フレーム
# Context: Atari 7800 debugger, Graphics panel: tab showing cartridge graphics decoded from a chosen address, as pixels or as characters.
debug-a7800-gfx-sheet = グラフィックスと文字
# Context: Atari 7800 debugger, Graphics panel: tab showing the background colour and the eight MARIA palettes.
debug-a7800-gfx-palettes = パレット
# Context: Atari 7800 debugger, Graphics panel: tab showing the contents of MARIA's two line RAM buffers.
debug-a7800-gfx-lines = ラインバッファ
# Context: Atari 7800 debugger, Graphics panel: warning that the capture buffer overflowed. { $count } is the number of records lost.
debug-a7800-gfx-dropped = { $count } 件の記録がキャプチャに収まりませんでした。
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each object on the captured frame.
debug-a7800-gfx-objects = オブジェクトの枠
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each display zone on the captured frame.
debug-a7800-gfx-zones = ゾーンの枠
# Context: Atari 7800 debugger, Graphics panel: note explaining black lines, which were displayed by the TIA (2600 video chip) and are not captured.
debug-a7800-gfx-tia = キャプチャした一部のラインは TIA 映像だったため、ここでは黒で表示されます。
# Context: Atari 7800 debugger, Graphics panel: shown instead of the frame before any frame has been captured.
debug-a7800-gfx-wait = キャプチャを開始し、実行またはステップするとフレームが表示されます。
# Context: Atari 7800 debugger, Graphics panel: label above the checkboxes that hide palettes, zones or objects from the drawn image only, without changing the game.
debug-a7800-gfx-hide = この表示でのみ非表示
# Context: Atari 7800 debugger, Graphics panel: button that unhides every hidden palette, zone and object.
debug-a7800-gfx-show-all = すべて表示
# Context: Atari 7800 debugger, Graphics panel: checkbox that hides one display zone. { $address } is the zone's hexadecimal address, such as $1F00.
debug-a7800-gfx-zone = ゾーン { $address }
# Context: Atari 7800 debugger, Graphics panel: checkbox that decodes the graphics as character (indirect) mode, where bytes are character codes.
debug-a7800-gfx-characters = 文字
# Context: Atari 7800 debugger, Graphics panel: label of the hexadecimal start address of the graphics being decoded.
debug-a7800-gfx-address = アドレス
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many bytes wide each decoded object is.
debug-a7800-gfx-bytes = 幅のバイト数
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many scan lines tall each decoded object is.
debug-a7800-gfx-rows = ライン数
# Context: Atari 7800 debugger, Graphics panel: label of the number input choosing which palette (0 to 7) colours the decoded graphics.
debug-a7800-gfx-palette = パレット
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently displaying.
debug-a7800-gfx-shown = 表示中
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently filling for a later line.
debug-a7800-gfx-building = 構築中
# Context: Debugger tab that opens the Atari 7800 memory, trace, code/data and profiler views.
debug-a7800-memory = Atari 7800 メモリ
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's work RAM, including its mirrored addresses.
debug-a7800-ram = 本体 RAM とミラー
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM inside the RIOT (6532) chip.
debug-a7800-riot-ram = RIOT RAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the I/O and timer registers of the RIOT (6532) chip.
debug-a7800-riot-io = RIOT レジスタ
# Context: Atari 7800 debugger, memory panel: memory region choice for the registers of the MARIA video chip.
debug-a7800-maria = MARIA レジスタ
# Context: Atari 7800 debugger, memory panel: memory region choice for the recorded copy of values written to the write-only TIA registers.
debug-a7800-tia-shadow = TIA 書き込みシャドウ
# Context: Atari 7800 debugger, memory panel: memory region choice for the cartridge's ROM.
debug-a7800-cart-rom = カートリッジ ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for RAM on the cartridge.
debug-a7800-cart-ram = カートリッジ RAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's BIOS ROM.
debug-a7800-bios = BIOS ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for the ROM of the High Score Cartridge (HSC).
debug-a7800-hsc-rom = HSC ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for the battery-backed save RAM of the High Score Cartridge (HSC).
debug-a7800-hsc-sram = HSC SRAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM of the XM expansion module.
debug-a7800-xm-ram = XM RAM
# Context: Atari 7800 debugger, memory panel: tab listing the captured execution and bus events.
debug-a7800-trace = トレース
# Context: Atari 7800 debugger, memory panel: tab of the code/data log, which marks how each cartridge byte was used.
debug-a7800-cdl = コード / データ
# Context: Atari 7800 debugger, memory panel: legend of the code/data log; each two-digit hexadecimal value is a flag bit. DLL is display list list, DL is display list.
debug-a7800-cdl-key = 01 CPU オペコード · 02 CPU オペランド · 04 CPU データ · 08 DLL · 10 DL · 20 MARIA マップ · 40 MARIA グラフィック
# Context: Atari 7800 debugger, memory panel: column headings above the profiler rows: program counter, storage location, instruction count, clock ticks spent.
debug-a7800-profile-columns = PC · 記憶領域 · 命令数 · ティック
# Context: Atari 7800 debugger, memory panel: placeholder in the search box for finding a byte value, typed in hexadecimal, in the memory view.
debug-a7800-find-byte = 16 進バイトを検索
# Context: Atari 7800 debugger, memory panel: heading above the last recorded SALLY CPU write to the selected byte.
debug-a7800-last-writer = 最後の書き込み
# Context: Atari 7800 debugger, memory panel: shown when the captured history holds no write to the selected byte.
debug-a7800-no-writer = 記録内に書き込みなし
# Context: Atari 7800 debugger, memory panel: label of the number input choosing which page of a long region or log is shown.
debug-a7800-bank = バンク
# Context: Atari 7800 debugger, memory panel: warning that trace records were lost; the number lost follows this text.
debug-a7800-dropped = 破棄された記録
## Atari 7800 DMA budget and events
# Context: Debugger tab and heading for MARIA's DMA time per scan line and the DMA and register events.
debug-a7800-dma-budget = DMA 予算とイベント
# Context: Atari 7800 debugger, DMA budget panel: shown before any DMA or register events have been captured.
debug-a7800-dma-wait = Atari 7800 を実行またはステップ実行して、DMA とレジスターの動作を記録します。
# Context: Atari 7800 debugger, DMA budget panel: warning that the capture does not cover the whole frame. { $lost } is the number of records lost.
debug-a7800-dma-partial = 部分記録 · { $lost } 件の記録を破棄
# Context: Atari 7800 debugger, DMA budget panel: toggle that selects the grid of events by scan line and position, instead of the budget view.
debug-a7800-dma-grid = イベントグリッド
# Context: Atari 7800 debugger, DMA budget panel: legend entry and event label for time the CPU is stopped by MARIA's HALT signal.
debug-a7800-dma-halt = MARIA の HALT
# Context: Atari 7800 debugger, DMA budget panel: legend entry for where MARIA ran out of DMA time on a line.
debug-a7800-dma-overrun = 予算上限
# Context: Atari 7800 debugger, DMA budget panel: label of the slider choosing which scan line's figures are shown.
debug-a7800-dma-line = ライン
# Context: Atari 7800 debugger, DMA budget panel: figures for the chosen line. { $dma } is MARIA DMA time in dots, { $cpu } CPU cycles granted, { $slow } slow CPU cycles, { $seen } clock ticks captured.
debug-a7800-dma-line-budget = DMA { $dma } ドット · CPU に割り当てた { $cpu } サイクル · 低速 { $slow } サイクル · 観測 { $seen } ティック
# Context: Atari 7800 debugger, DMA budget panel: button that filters events to the line's display zone. { $address } is the hexadecimal DLL (display list list) entry address.
debug-a7800-dma-zone = DLL { $address } のイベントを表示
# Context: Atari 7800 debugger, DMA budget panel: checkbox that shows DMA passes and CPU cycle events alongside register accesses.
debug-a7800-dma-timing = DMA と CPU のタイミング
# Context: Atari 7800 debugger, DMA budget panel: button that removes the display zone filter. { $address } is the filtered hexadecimal DLL entry address.
debug-a7800-dma-clear-zone = DLL フィルターを解除 ({ $address })
# Context: Atari 7800 debugger, DMA budget panel: caption of the event grid: rows are scan lines, columns are clock ticks from the start of the line.
debug-a7800-dma-grid-axis = ライン × ライン内の基準ティック
# Context: Atari 7800 debugger, DMA budget panel: button that clears the grid cell filter. { $line } is the selected scan line, { $tick } the selected tick within it.
debug-a7800-dma-show-all = すべてのイベントを表示 (選択位置 { $line } × { $tick })
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the MARIA video chip.
debug-a7800-dma-maria = MARIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the TIA chip.
debug-a7800-dma-tia = TIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the RIOT (6532) chip.
debug-a7800-dma-riot = RIOT
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the POKEY sound chip.
debug-a7800-dma-pokey = POKEY
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering writes to the cartridge's bank switching registers.
debug-a7800-dma-bank = バンクレジスター
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: it reached the end marker of the display list.
debug-a7800-dma-terminator = 終端
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out before the next object header could be read.
debug-a7800-dma-header-cutoff = 次のヘッダーの前に予算を使い切りました
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out partway through an object's graphics.
debug-a7800-dma-graphics-cutoff = 現在のオブジェクトが途中で打ち切られました
# Context: Atari 7800 debugger, DMA budget panel: event row for one MARIA DMA pass. { $request } is when DMA was requested, { $dots } its duration in dots, { $release } when the CPU is due to be released, { $cutoff } the translated reason it ended.
debug-a7800-dma-pass = DMA 要求 { $request } · { $dots } ドット · 解放予定 { $release } · { $cutoff }
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA letting the CPU run again.
debug-a7800-dma-release = MARIA が HALT を解除
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA raising a display list interrupt (DLI).
debug-a7800-dma-dli = DLI
# Context: Atari 7800 debugger, DMA budget panel: event label for a CPU cycle run at the slow clock speed.
debug-a7800-dma-slow = 低速 CPU サイクル

# Atari 7800 guest observations
# Context: Debugger tab listing likely programming faults found in the running game.
debug-a7800-guest = ゲストの問題
# Context: Atari 7800 debugger, Guest faults panel: button that clears what was already reported, so the faults can be reported again.
debug-a7800-guest-again = 再度報告
# Context: Atari 7800 debugger, Guest faults panel: hint that reads of uninitialised RAM are only tracked if the console is restarted while this panel is open.
debug-a7800-guest-ram = RAM の初期化を追跡するには、このパネルを開いたまま本体の電源を入れ直してください。
# Context: Atari 7800 debugger, Guest faults panel: shown when no faults have been found.
debug-a7800-guest-empty = まだ問題は見つかっていません。
# Context: Atari 7800 debugger, Guest faults panel: button that copies a fault description as a prompt for an AI assistant.
debug-a7800-guest-copy = プロンプトをコピー
# Context: Debugger tab and heading showing the state of the Atari 7800 sound chips.
debug-a7800-audio = 7800 オーディオ
# Context: Atari 7800 debugger, audio panel: column header for the sound channel number.
debug-a7800-channel = チャンネル
# Context: Atari 7800 debugger, audio panel: column header for a POKEY channel's counter, also the label before the two YM2151 timer values.
debug-a7800-timer = タイマー
# Context: Atari 7800 debugger, audio panel: column header for the value a POKEY channel currently feeds to the digital-to-analog converter.
debug-a7800-dac = DAC
# Context: Atari 7800 debugger, audio panel: column header for the note and frequency a POKEY channel is playing.
debug-a7800-pitch = 音程
# Context: Atari 7800 debugger, audio panel: checkbox that silences one sound channel.
debug-a7800-mute = ミュート
# Context: Atari 7800 debugger, audio panel: checkbox that plays only the checked sound channels.
debug-a7800-solo = ソロ
# Context: Atari 7800 debugger, audio panel: footnote under the POKEY tables about the accuracy of the pitch column; Φ2 is the chip's clock.
debug-a7800-pitch-hint = POKEY の音名は公称の高速 Φ2 クロックに基づきます。低速バスサイクルでは音程が下がることがあります。

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Game menu item and command palette row, Atari 5200 only: shows or hides the on-screen keypad. Room: ~24 characters.
shell-menu-keypad = テンキー
# Context: Game menu item and command palette row, Atari 5200 only: opens joystick calibration. Room: ~28 characters.
shell-menu-calibrate-stick = ジョイスティック調整…
# Context: Title of the on-screen keypad window (Atari 5200, Jaguar and others). Room: ~20 characters.
keypad-title = テンキー
# Context: Title of the on-screen keyboard window, for a console that takes a keyboard. Room: ~20 characters.
keyboard-title = キーボード
# Context: Keypad window: tab for the controller in one port of the console; $port is 1 to 4. Room: ~10 characters.
keypad-port = ポート { $port }
# Context: Keypad window: tab for the keys on the console's own case, beside the tabs for its ports. Room: ~10 characters.
keypad-console = 本体
# Context: Screen reader name of a keypad key: $key is the mark on the key, $name is what the game's manual calls it.
keypad-key-named = { $key }: { $name }
# Context: Screen reader name of the picture the player chose to show above the keypad.
keypad-picture-alt = このゲームのテンキー用の画像
# Context: Keypad window button: opens joystick calibration. Room: ~28 characters.
keypad-calibrate = ジョイスティック調整…
# Context: Keypad window button: picks a PNG file to show above the keys. Room: ~22 characters.
keypad-choose-picture = 画像を選ぶ…
# Context: Keypad window button: stops showing the chosen picture. Room: ~22 characters.
keypad-remove-picture = 画像を外す
# Context: Keypad window, help for players using a gamepad. South and East are button positions. Room: two lines.
keypad-pad-hint = 十字キーで移動。下のボタンはキーを押して閉じます。右のボタンは閉じるだけです。
# Context: Keypad window: the chosen picture file cannot be shown. Room: two lines.
keypad-picture-unreadable = この画像は表示できません。PNG ファイルを選んでください。
# Context: Shown when the chosen keypad picture has a file name that cannot be stored. Room: one or two sentences.
keypad-picture-name = このファイル名は保存できません。ファイル名を変えて、もう一度選んでください。
# Context: Keypad window checkbox: puts key outlines directly on the chosen card picture instead of below it. Room: ~24 characters.
keypad-keys-on-picture = 画像の上にキーを置く
# Context: Keypad window button: shows or hides the four inset sliders for Keys on the picture. Room: ~16 characters.
keypad-key-area = キーの範囲
# Context: Keypad window slider: left inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-left = 左
# Context: Keypad window slider: top inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-top = 上
# Context: Keypad window slider: right inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-right = 右
# Context: Keypad window slider: bottom inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-bottom = 下
# Context: Title of the window with the player's own image over the picture of the game. Room: ~24 characters.
screen-overlay-title = 画面オーバーレイ
# Context: Screen overlay window: checkbox that shows the image over the picture. Room: ~16 characters.
screen-overlay-show = 表示する
# Context: Screen overlay window: screen reader name of the list of the game's overlays.
screen-overlay-slot = オーバーレイ
# Context: Screen overlay window: one row of the list of overlays; $slot is its number, 1 to 8, and $file the name of its file. Room: ~28 characters.
screen-overlay-named = { $slot }: { $file }
# Context: Screen overlay window: stands for the file name in a row that has no file. Room: ~16 characters.
screen-overlay-empty = なし
# Context: Screen overlay window: help for a row that has no file. Room: three lines.
screen-overlay-empty-help = テレビに貼るシートのように、画面に重ねる PNG 画像を選んでください。透明な部分からゲームが見えます。
# Context: Screen overlay window button: picks a PNG file. Room: ~22 characters.
screen-overlay-choose = 画像を選ぶ…
# Context: Screen overlay window button: takes the image out of this row. The file is kept. Room: ~22 characters.
screen-overlay-remove = 取り除く
# Context: Screen overlay window: the chosen file cannot be shown. Room: two lines.
screen-overlay-unreadable = この画像は表示できません。PNG ファイルを選んでください。
# Context: Shown when the chosen overlay has a file name that cannot be stored. Room: one or two sentences.
screen-overlay-name = このファイル名は保存できません。ファイル名を変えて、もう一度選んでください。
# Context: Screen overlay window: slider for the left edge of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-left = 左
# Context: Screen overlay window: slider for the top edge of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-top = 上
# Context: Screen overlay window: slider for the width of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-width = 幅
# Context: Screen overlay window: slider for the height of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-height = 高さ
# Context: Screen overlay window: slider for how opaque the image is. Room: ~16 characters.
screen-overlay-opacity = 不透明度
# Context: Screen overlay window: slider for the light of the room on the front of the image. Room: ~16 characters.
screen-overlay-room = 部屋の明るさ
# Context: Screen overlay window: help under the room light slider. Room: three lines.
screen-overlay-room-help = 画面の暗い部分でシートがどれだけ見えるかを決めます。
# Context: Screen overlay window button: puts the image back over the whole picture. Room: ~28 characters.
screen-overlay-reset = 画面全体に重ねる
# Context: Title of the joystick calibration dialog; $port is the console port, 1 to 4. Room: one line.
calibration-title = ジョイスティック調整（ポート { $port }）
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-left-stick = コントローラー{ $number } 左スティックの調整
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-right-stick = コントローラー{ $number } 右スティックの調整
# Context: Title of the dialog that adjusts one stick, trigger or knob. $control is the control and its port. Room: one line.
adjust-title = { $control }の調整
# Context: Adjust dialog, above a bar that follows the player's stick or trigger; also the bar's accessible name. Room: one line.
adjust-place = 現在の位置
# Context: Adjust dialog, choice for a knob: it goes where the stick is. Room: ~26 characters.
adjust-follow = スティックに合わせる
# Context: Adjust dialog, choice for a knob: it turns for as long as the stick is held. Room: ~26 characters.
adjust-turn = 倒している間だけ回す
# Context: Adjust dialog, slider in percent: how far or fast the control moves. Room: ~20 characters.
adjust-sensitivity = 感度
# Context: Adjust dialog, slider in percent: travel near the rest of a stick or trigger that does nothing. Room: ~20 characters.
adjust-dead-zone = デッドゾーン
# Context: Adjust dialog button: exchanges the control's two directions. Room: ~18 characters.
adjust-reverse = 反転
# Context: Adjust dialog button: puts the knob of the running game in its middle. Room: ~18 characters.
adjust-center = 中央に戻す
# Context: Adjust dialog button: opens the calibration of the stick. Room: ~22 characters.
adjust-calibrate = スティックを調整…
# Context: Adjust dialog button that closes it. Every change is already in use. Room: ~16 characters.
adjust-done = 完了
# Context: Game menu item, command palette row and quick menu item: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
shell-menu-console-panel = 本体のスイッチ
# Context: Title of the window with the switches and knobs on the case of the emulated console. Room: ~24 characters.
console-panel-title = 本体のスイッチ
# Context: Console controls window: a switch is on. Room: ~8 characters.
console-panel-on = オン
# Context: Console controls window: a switch is off. Room: ~8 characters.
console-panel-off = オフ
# Context: Console controls window, button beside a knob: puts it in its middle. Room: ~12 characters.
console-panel-center = 中央
# Context: Console controls window, accessible name of "Center". $control is the knob. Read by screen readers only.
console-panel-center-for = { $control }を中央に戻す
# Context: One button in the list of shell-chip-start-buttons. $button is its name on the console, $key the key or controller button that presses it. Room: ~16 characters.
console-panel-button-key = { $button }: { $key }
# Context: Console controls window, help for players using a gamepad. South and East are button positions. Room: two lines.
console-panel-pad-hint = 上下で選び、左右で変更します。下のボタンは切り替え、または中央に戻します。右のボタンで閉じます。
# Context: Same help when the window has only buttons to press. Room: two lines.
console-panel-pad-hint-buttons = 上下で選びます。下のボタンで押し、右のボタンで閉じます。
# Context: Console controls window, while a recorded movie plays. Room: one line.
console-panel-movie = 再生中の記録がこれらを操作しています。
# Context: Joystick calibration, step 1. Room: two lines.
calibration-rest = スティックから指を離して「次へ」を選んでください。
# Context: Joystick calibration, step 2. Room: two lines.
calibration-circle = スティックを端まで数回ぐるりと回して「保存」を選んでください。
# Context: Joystick calibration, help for players using a gamepad. South and East are button positions. Room: two lines.
calibration-pad-hint = 下のボタン：次へ／保存。右のボタン：キャンセル。
# Context: Joystick calibration button: go to step 2. Room: ~16 characters.
calibration-next = 次へ
# Context: Joystick calibration button: keep what was measured. Room: ~16 characters.
calibration-save = 保存
# Context: Joystick calibration button: go back to step 1. Room: ~18 characters.
calibration-restart = やり直す
# Context: Joystick calibration button: forget the measurements and use the standard range. Room: ~18 characters.
calibration-defaults = 初期値を使う
# Context: Screen reader name of the square that shows where the stick is.
calibration-plot = スティックの位置

# Atari 5200 debugger
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the GTIA chip registers. Room: ~24 characters.
debug-a5200-gtia-shadow = GTIA 書き込みシャドー
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the ANTIC chip registers. Room: ~24 characters.
debug-a5200-antic-shadow = ANTIC 書き込みシャドー
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the POKEY chip registers. Room: ~24 characters.
debug-a5200-pokey-shadow = POKEY 書き込みシャドー
# Context: Atari 5200 profiler: collapsible heading over the execution cost of each cartridge bank. Room: ~30 characters.
debug-a5200-profile-banks = カートリッジバンク別の集計
# Context: Atari 5200 profiler: name of the code that is in no cartridge bank. Room: ~16 characters.
debug-a5200-unbanked = バンクなし
# Context: Atari 5200 profiler: collapsible heading over the cost of each interrupt handler. Room: ~30 characters.
debug-a5200-profile-interrupts = 割り込みハンドラー
# Context: Atari 5200 profiler row: $name is a hex bank number or the unbanked label; $instructions counts executed instructions; $ticks counts master clock ticks. Room: one line.
debug-a5200-bank-cost = { $name } · { $instructions } 命令 · マスタークロック { $ticks } サイクル
# Context: Atari 5200 profiler row: $source is a hardware interrupt name, $address where the handler starts, $entries how often it ran, $ticks its master clock ticks including what it calls. Room: one line.
debug-a5200-handler-cost = { $source } ({ $address }) · { $entries } 回 · マスタークロック { $ticks } サイクル（呼び出し先を含む）

## PC Engine video viewers (#597).

# Context: Video debugger tab of a PC Engine game. Room: ~10 characters.
shell-debugger-pce-tab = 映像
# Context: PC Engine video panel while the other video chip is being read. Room: one line.
shell-debugger-pce-reading = セッションを読み込み中…
# Context: PC Engine video panel when the viewers cannot be read. Room: one line.
shell-debugger-pce-unavailable = この停止位置では映像ビューアーを使用できません。
# Context: Button that picks one of the two video chips of a SuperGrafx; VDC is the chip name. Room: ~8 characters.
shell-debugger-pce-vdc = VDC { $number }
# Context: Page button in the PC Engine video panel: tile graphics. Room: ~12 characters.
shell-debugger-pce-tiles = タイル
# Context: Page button and table column: color palette. Room: ~12 characters.
shell-debugger-pce-palette = パレット
# Context: Page button: chip registers. Room: ~12 characters.
shell-debugger-pce-registers = レジスタ
# Context: Page button: per-line raster information. Room: ~12 characters.
shell-debugger-pce-raster = ラスター
# Context: Choice of which tiles to show: the background's. Room: ~24 characters.
shell-debugger-pce-background-tiles = 背景タイル
# Context: Choice of which tiles to show: the 16×16 sprite blocks. Room: ~24 characters.
shell-debugger-pce-sprite-cells = スプライトセル
# Context: Palette picker entry; $number is 0–15. Room: ~14 characters.
shell-debugger-pce-palette-number = パレット { $number }
# Context: Checkbox: draw sprite cells from the second pair of bit planes. Room: ~28 characters.
shell-debugger-pce-plane-pair = 2番目のプレーン組
# Context: Tooltip of a sprite cell; $cell and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-cell-hover = セル { $cell } · VRAM ワード { $address }
# Context: Tooltip of a background tile; $tile and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-tile-hover = タイル { $tile } · VRAM ワード { $address }
# Context: Size of the background map (BAT) in tiles. Room: one line.
shell-debugger-pce-bat-size = BAT: { $width }×{ $height } タイル
# Context: Legend of the outline drawn on the map; BXR and BYR are register names. Room: one line.
shell-debugger-pce-bat-window = 枠: BXR/BYR 位置の画面範囲（マップ端で折り返し）
# Context: Tooltip of a map cell; $tile is a hexadecimal number. Room: one line.
shell-debugger-pce-bat-hover = 列 { $column }、行 { $row } · タイル { $tile } · パレット { $palette }
# Context: Sprite page: no screen line exceeds the sprite limit. Room: one line.
shell-debugger-pce-no-overflow = スプライトセルが16個を超えるラインはありません。
# Context: Sprite page warning; $lines is a list such as 3–5, 9. Room: one line.
shell-debugger-pce-overflow-lines = スプライト上限を超えるライン: { $lines }
# Context: Slider that picks the screen line to inspect. Room: ~20 characters.
shell-debugger-pce-display-line = 画面ライン
# Context: Sprite use of the chosen screen line. Room: one line.
shell-debugger-pce-line-load = ライン { $line }: 必要セル { $cells }、表示は最大 { $limit }
# Context: Note under the sprite counts; SATB is the sprite table. Room: two lines.
shell-debugger-pce-selection-note = SATB の順に選択されます。ブランキングが短いと、さらにセルが欠けることがあります。
# Context: Sprite table column: the sprite picture. Room: ~10 characters.
shell-debugger-pce-image = 画像
# Context: Sprite table column: width and height. Room: ~10 characters.
shell-debugger-pce-size = サイズ
# Context: Sprite table column: pattern number. Room: ~10 characters.
shell-debugger-pce-pattern = パターン
# Context: Sprite table column: priority over the background. Room: ~12 characters.
shell-debugger-pce-priority = 優先度
# Context: Sprite table column: mirroring. Room: ~10 characters.
shell-debugger-pce-flip = 反転
# Context: Sprite table column: state on the chosen screen line. Room: ~14 characters.
shell-debugger-pce-on-line = このライン
# Context: Sprite priority value: drawn over the background. Room: ~10 characters.
shell-debugger-pce-front = 前面
# Context: Sprite priority value: drawn behind the background. Room: ~10 characters.
shell-debugger-pce-behind = 背面
# Context: Sprite state on the line: displayed. Room: ~12 characters.
shell-debugger-pce-shown = 表示
# Context: Sprite state on the line: cut by the sprite limit. Room: ~12 characters.
shell-debugger-pce-sprite-dropped = 除外
# Context: Sprite state on the line: half cut by the sprite limit. Room: ~16 characters.
shell-debugger-pce-partly-dropped = 半分除外
# Context: Heading over the background colors. Room: ~28 characters.
shell-debugger-pce-background-palettes = 背景パレット
# Context: Heading over the sprite colors. Room: ~28 characters.
shell-debugger-pce-sprite-palettes = スプライトパレット
# Context: Tooltip of a color; $index and $value are hexadecimal numbers. Room: one line.
shell-debugger-pce-entry = エントリ { $index } · 値 { $value }
# Context: Raster page: where the beam stopped; clocks are master clocks. Room: one line.
shell-debugger-pce-beam = ライン { $line }、クロック { $clocks }、ラスターカウンタ { $counter }
# Context: Programmed horizontal display window in dots. Room: one line.
shell-debugger-pce-horizontal = 水平: 同期 { $sync }、開始 { $start }、幅 { $width }、終了 { $end } ドット
# Context: Programmed vertical display window in lines. Room: one line.
shell-debugger-pce-vertical = 垂直: 同期 { $sync }、開始 { $start }、高さ { $height }、終了 { $end } ライン
# Context: Burst mode (display off for the whole field) is active. Room: one line.
shell-debugger-pce-burst-on = バーストモード: オン
# Context: Burst mode is not active. Room: one line.
shell-debugger-pce-burst-off = バーストモード: オフ
# Context: Registers of the VRAM copy (DMA); values are hexadecimal. Room: one line.
shell-debugger-pce-vram-dma = VRAM DMA: 転送元 { $source }、転送先 { $destination }、長さ { $length }
# Context: Sprite table copy that runs when requested. Room: one line.
shell-debugger-pce-satb-once = SATB DMA: 転送元 { $source }、要求時のみ
# Context: Sprite table copy that runs every field. Room: one line.
shell-debugger-pce-satb-repeat = SATB DMA: 転送元 { $source }、毎フィールド
# Context: Button that starts recording per-line information. Room: ~20 characters.
shell-debugger-pce-start-capture = 記録開始
# Context: Button that stops the recording. Room: ~20 characters.
shell-debugger-pce-stop-capture = 記録停止
# Context: Button that empties the recording. Room: ~20 characters.
shell-debugger-pce-clear-capture = 履歴を消去
# Context: Note under the recording buttons. Room: two lines.
shell-debugger-pce-capture-hint = 開始後に実行またはステップしてください。停止やステートの読み込みで記録は破棄されます。
# Context: Checkbox: show the field before the one in progress. Room: ~28 characters.
shell-debugger-pce-previous-field = 前のフィールドを表示
# Context: Heading of the recorded lines; $field is the field number. Room: one line.
shell-debugger-pce-field = フィールド { $field }
# Context: Raster table column: video line. Room: ~8 characters.
shell-debugger-pce-line = ライン
# Context: Raster table column: the chip's raster counter. Room: ~10 characters.
shell-debugger-pce-counter = カウンタ
# Context: Raster table column: display, blanking or burst. Room: ~10 characters.
shell-debugger-pce-state = 状態
# Context: Raster table column: clock of the line where the raster interrupt fired. Room: ~12 characters.
shell-debugger-pce-compare-clock = RCR クロック
# Context: Raster table value: burst mode. Room: ~10 characters.
shell-debugger-pce-burst = バースト
# Context: Raster table value: picture lines. Room: ~10 characters.
shell-debugger-pce-display = 表示
# Context: Raster table value: lines outside the picture. Room: ~10 characters.
shell-debugger-pce-blanking = ブランク
# Context: SuperGrafx priority chip: width of one of its two windows. Room: one line.
shell-debugger-pce-window = ウィンドウ { $number } の幅: { $width }
# Context: SuperGrafx: which video chip the ST0, ST1 and ST2 instructions write. Room: one line.
shell-debugger-pce-st-target = ST0～ST2 の書き込み先: VDC { $number }
# Context: Button that saves the shown graphics as a PNG file. Room: ~16 characters.
shell-debugger-pce-save-png = PNG を保存…
# Context: Context menu item: copy the picture. Room: ~24 characters.
shell-debugger-pce-copy-image = 画像をコピー
# Context: Context menu item: save the picture. Room: ~24 characters.
shell-debugger-pce-save-image = 画像を保存…

# Game Boy Advance debugger panels
# Context: GBA debugger, engine panels: state label of a channel, timer or DMA that is running now. Room: ~32 characters.
debug-gba-active = アクティブ
# Context: GBA debugger: button that writes the edited value. Room: ~32 characters.
debug-gba-apply = 適用
# Context: Title of the GBA audio debugger panel. Room: ~32 characters.
debug-gba-audio = GBA オーディオ
# Context: GBA PPU panel: view of the two bitmap pages (modes 3 to 5). Room: ~32 characters.
debug-gba-bitmap = ビットマップページ
# Context: GBA PPU panel: label before the number of the 16 KiB tile data block. Room: ~32 characters.
debug-gba-charblock = キャラクターブロック
# Context: GBA events panel: button that forgets the collected events. Room: ~32 characters.
debug-gba-clear = 履歴を消去
# Context: GBA debugger: the direct memory access engine. Keep the acronym. Room: ~32 characters.
debug-gba-dma = DMA
# Context: GBA events panel: label before the count of events that did not fit in the log. Room: ~32 characters.
debug-gba-dropped = 破棄されたイベント
# Context: GBA audio panel: volume envelope of a sound channel. Room: ~32 characters.
debug-gba-envelope = エンベロープ
# Context: Title of the GBA events debugger panel. Room: ~32 characters.
debug-gba-events = GBA イベント
# Context: GBA events panel: label before the number of the video field. Room: ~32 characters.
debug-gba-field = フィールド
# Context: GBA events panel: event type, a Direct Sound FIFO asked for more data. Room: ~32 characters.
debug-gba-fifo-request = FIFO 補充要求
# Context: GBA debugger: the horizontal blanking period. Keep the term. Room: ~32 characters.
debug-gba-hblank = 水平帰線
# Context: Title of the GBA I/O register panel. Room: ~32 characters.
debug-gba-io = GBA I/O
# Context: GBA events panel: event type, the program wrote an I/O register. Room: ~32 characters.
debug-gba-io-write = I/O 書き込み
# Context: GBA events panel: event type, an interrupt was requested. Room: ~32 characters.
debug-gba-irq = IRQ 要求
# Context: GBA events panel: button that shows the newest field. Room: ~32 characters.
debug-gba-latest = 最新フィールド
# Context: GBA PPU panel: view of the separate picture layers. Room: ~32 characters.
debug-gba-layers = レイヤー
# Context: GBA debugger: label before a scanline number. Room: ~32 characters.
debug-gba-line = ライン
# Context: GBA PPU panel: checkbox that redraws the line being displayed from the current registers. Room: ~32 characters.
debug-gba-line-preview = 現在の表示ラインを再合成
# Context: GBA PPU panel: view of a background tile map. Room: ~32 characters.
debug-gba-map = タイルマップ
# Context: GBA audio panel: checkbox that silences one channel in the speakers only; the emulated sound is unchanged. Room: ~32 characters.
debug-gba-mute = ホスト再生をミュート
# Context: GBA events panel: shown while the log is empty. Room: ~32 characters.
debug-gba-no-events = 実行またはステップしてイベントを記録します。
# Context: GBA PPU panel: shown when the current video mode has no such picture. Room: ~32 characters.
debug-gba-no-image = 現在のモードではこの画像を表示できません。
# Context: GBA PPU panel: view of the sprite list. Room: ~32 characters.
debug-gba-oam = オブジェクト
# Context: GBA PPU panel: sprite drawing cycles a line needs against the cycles it has. Room: ~32 characters.
debug-gba-obj-cost = ラインの OAM 負荷 / 上限（サイクル）
# Context: GBA events panel: button that opens the panel of the engine behind the event. Room: ~32 characters.
debug-gba-open-engine = ユニットを開く
# Context: GBA events panel: button that shows the instruction that caused the event. Room: ~32 characters.
debug-gba-open-instruction = 命令を開く
# Context: GBA PPU panel: view of the color palette. Room: ~32 characters.
debug-gba-palette = パレット
# Context: GBA PPU panel: note under the palette, background colors are above and sprite colors below. Room: ~32 characters.
debug-gba-palette-banks = 上が BG、下が OBJ
# Context: GBA audio panel: period of a sound channel. Room: ~32 characters.
debug-gba-period = 周期
# Context: GBA audio panel: follows a number, bytes of a FIFO sample word still to be played. Room: ~32 characters.
debug-gba-pipe-bytes = 再生パイプ内のバイト
# Context: Title of the GBA picture debugger panel. Room: ~32 characters.
debug-gba-ppu = GBA PPU
# Context: GBA debugger: the cartridge prefetch buffer. Room: ~32 characters.
debug-gba-prefetch = ゲームパックのプリフェッチ
# Context: GBA events panel: legend of the raster chart, lines go down and dots go right; D+cycle is the notation used in the details. Room: ~32 characters.
debug-gba-raster-axis = ライン ↓ · ドット → · 詳細では D+サイクル
# Context: GBA debugger: label before the oscillator cycle at which an engine can run again. Room: ~32 characters.
debug-gba-ready = 準備完了オシレーターサイクル
# Context: GBA debugger: reload value of a timer or DMA counter. Room: ~32 characters.
debug-gba-reload = リロード値
# Context: GBA debugger: units a DMA channel still has to move. Room: ~32 characters.
debug-gba-remaining = 残り
# Context: GBA debugger: state label of a DMA channel that may take the bus. Room: ~32 characters.
debug-gba-runnable = 実行可能
# Context: GBA PPU panel: button that saves the picture shown, opens a file dialog. Room: ~32 characters.
debug-gba-save = PNG を保存…
# Context: GBA audio panel: label before the step number of the sound sequencer. Room: ~32 characters.
debug-gba-sequencer = シーケンサーステップ
# Context: GBA audio panel: checkbox that plays only this channel in the speakers. Room: ~32 characters.
debug-gba-solo = ホスト再生でソロ
# Context: GBA events panel: button that starts collecting events. Room: ~32 characters.
debug-gba-start = 記録を開始
# Context: GBA events panel: button that stops collecting events. Room: ~32 characters.
debug-gba-stop = 記録を停止
# Context: GBA PPU panel: view of the tile data. Room: ~32 characters.
debug-gba-tiles = タイル
# Context: GBA events panel: event type, a timer overflowed. Room: ~32 characters.
debug-gba-timer = タイマーオーバーフロー
# Context: GBA audio panel: sample memory of the wave channel. Keep the term. Room: ~32 characters.
debug-gba-wave = 波形 RAM
# Context: GBA PPU panel: checkbox that outlines the windows on the picture. Room: ~32 characters.
debug-gba-window-preview = ウィンドウの範囲と現在のラインでサンプリングされた OBJ ウィンドウ
# Context: GBA PPU panel: heading of the window and blending registers. Room: ~32 characters.
debug-gba-windows = ウィンドウと色合成
# Context: GBA debugger: label before the video mode number or the mode of an engine. Room: ~32 characters.
debug-gba-mode = モード
# Context: GBA PPU panel: label before the bitmap page number. Room: ~32 characters.
debug-gba-page = ページ
# Context: GBA PPU panel: DISPCNT bit that frees sprite memory during horizontal blanking. Room: ~32 characters.
debug-gba-hblank-obj = HBlank 中の OBJ アクセス
# Context: GBA PPU panel: DISPCNT bit, sprite tiles are laid out in one dimension. Room: ~32 characters.
debug-gba-obj-layout = OBJ 1D
# Context: GBA PPU panel: DISPCNT bit that turns the picture off. Room: ~32 characters.
debug-gba-blank = 強制ブランク
# Context: GBA PPU panel: the current line equals the line chosen for the interrupt. Keep VCOUNT. Room: ~32 characters.
debug-gba-vcount-match = VCOUNT 一致
# Context: GBA PPU panel: drawing priority of a layer or sprite. Room: ~32 characters.
debug-gba-priority = 優先度
# Context: GBA PPU panel: the mosaic effect. Room: ~32 characters.
debug-gba-mosaic = モザイク
# Context: GBA PPU panel: label before the number of the 2 KiB tile map block. Room: ~32 characters.
debug-gba-screenblock = スクリーンブロック
# Context: GBA PPU panel: an affine background repeats beyond its edges. Room: ~32 characters.
debug-gba-wrap = ラップ
# Context: GBA PPU panel: size of a background or sprite. Room: ~32 characters.
debug-gba-size = サイズ
# Context: GBA DMA registers: how the destination address changes. Room: ~32 characters.
debug-gba-dst-mode = 転送先モード
# Context: GBA DMA registers: how the source address changes. Room: ~32 characters.
debug-gba-src-mode = 転送元モード
# Context: GBA DMA registers: the channel starts again at the next trigger. Room: ~32 characters.
debug-gba-repeat = リピート
# Context: GBA DMA registers: what triggers the transfer. Room: ~32 characters.
debug-gba-start-timing = 開始タイミング
# Context: GBA registers: enable bit of a channel or timer. Room: ~32 characters.
debug-gba-enable = 有効
# Context: GBA timer registers: clock divider. Room: ~32 characters.
debug-gba-prescaler = プリスケーラー
# Context: GBA timer registers: the timer counts the overflows of the timer before it. Room: ~32 characters.
debug-gba-cascade = カスケード
# Context: GBA registers: WAITCNT bit that tells a Game Boy cartridge from a GBA one. Room: ~32 characters.
debug-gba-pak-type = ゲームパックの種類
# Context: GBA events panel: event type, DMA refilled a Direct Sound FIFO. Room: ~32 characters.
debug-gba-fifo-refill = DMA による FIFO 補充
# Context: GBA PPU panel: blending register value, no effect. Room: ~32 characters.
debug-gba-blend-none = 色効果なし
# Context: GBA PPU panel: blending register value, two layers are mixed. Room: ~32 characters.
debug-gba-blend-alpha = アルファ合成
# Context: GBA PPU panel: blending register value, fade to white. Room: ~32 characters.
debug-gba-blend-light = 明るくする
# Context: GBA PPU panel: blending register value, fade to black. Room: ~32 characters.
debug-gba-blend-dark = 暗くする
# Context: GBA debugger: button that starts editing a value. Room: ~32 characters.
debug-gba-edit = 編集
# Context: GBA debugger: input label, hexadecimal byte offset of the edit. Room: ~32 characters.
debug-gba-offset = バイトオフセット（16 進）
# Context: GBA debugger: input label, hexadecimal 16-bit value of the edit. Room: ~32 characters.
debug-gba-word = 半ワード（16 進）
## Atari 7800 CPU and bus

# Context: Debugger tab for the SALLY CPU's instructions and the bus events shared with MARIA.
debug-a7800-cpu-bus = CPU とバス
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until MARIA starts the next display zone.
debug-a7800-step-zone = 次のゾーン
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until the next display list interrupt (DLI).
debug-a7800-next-dli = 次の DLI
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists individual bus events.
debug-a7800-bus-events = バスイベント
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists executed instructions.
debug-a7800-instructions = 命令
# Context: Atari 7800 debugger, CPU and bus panel: shown before any activity has been captured.
debug-a7800-cpu-bus-waiting = 実行を再開すると CPU とバスの動作を記録します。
# Context: Atari 7800 debugger, CPU and bus panel: describes the capture. { $since } is the clock tick it starts at, { $dropped } the number of records lost.
debug-a7800-bus-coverage = 記録開始 { $since } ティック · { $dropped } 件破棄
# Context: Atari 7800 debugger, CPU and bus panel: shown in an instruction row when the instruction's bytes could not be read, so it cannot be disassembled.
debug-a7800-bytes-unavailable = 命令バイトを取得できません
# Context: Atari 7800 debugger, CPU and bus panel: tag on an event row where the CPU was given the bus for one access.
debug-a7800-grant = 許可
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU being stopped. { $pin } is HALT or WSYNC, { $address } the hexadecimal address it was accessing, { $until } the tick it resumes.
debug-a7800-hold = { $pin } が ${ $address } を { $until } ティックまで保持
# Context: Atari 7800 debugger, CPU and bus panel: event row for MARIA giving the bus back to the CPU.
debug-a7800-bus-release = MARIA がバスを解放
# Context: Atari 7800 debugger, CPU and bus panel: event row for a display list interrupt (DLI) reaching the CPU.
debug-a7800-dli-delivered = DLI を通知
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt. { $pin } is NMI or IRQ, { $ticks } the delay in clock ticks.
debug-a7800-interrupt-latency = { $pin } 開始 · { $ticks } ティック
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt whose delay is unknown. { $pin } is NMI or IRQ.
debug-a7800-interrupt-unavailable = { $pin } 開始 · 遅延不明
# Context: Instruction in the Remote debugger section for an Atari 7800 game, above the server address.
debug-a7800-gdb-client = MOS 6502 に対応するローカルの GDB クライアントで接続します。

# Context: Atari 7800 debugger, memory panel: button in the code/data tab that copies the disassembled cartridge as DASM assembler source.
debug-a7800-dasm-copy = DASM ソースをコピー
# Context: Atari 7800 debugger, memory panel: confirmation shown after the disassembly was copied to the clipboard.
debug-a7800-dasm-copied = カートリッジの逆アセンブリをクリップボードにコピーしました。
# Context: Atari 7800 debugger, memory panel: error shown when the disassembly could not be produced.
debug-a7800-dasm-error = カートリッジの逆アセンブリをエクスポートできませんでした。

# Context: Atari 7800 debugger, memory panel: heading shown when editing the High Score Cartridge save RAM.
debug-a7800-score-editor = ハイスコアエディター
# Context: Atari 7800 debugger, memory panel: warning under the high-score editor heading that all games use the same save and debugger edits are not kept afterwards.
debug-a7800-score-sram = このセーブはゲーム間で共有されます。デバッガーでの変更はこのセッション内に限られます。
# Context: Atari 7800 debugger, memory panel: hint shown while the game is running and bytes cannot be edited.
debug-a7800-pause-to-edit = バイトを編集または固定するには一時停止してください。
# Context: Atari 7800 debugger, memory panel: hint shown when paused and no byte is selected.
debug-a7800-select-to-edit = 編集または固定する範囲の先頭バイトを選択してください。
# Context: Atari 7800 debugger, memory panel: placeholder in the text box for the new byte values in hexadecimal.
debug-a7800-edit-bytes = 16 進バイト列
# Context: Atari 7800 debugger, memory panel: button that writes the typed bytes starting at the selected address.
debug-a7800-write-bytes = バイトを書き込む
# Context: Atari 7800 debugger, memory panel: label of the number input for how many bytes to freeze from the selected address.
debug-a7800-freeze-length = 固定するバイト数
# Context: Atari 7800 debugger, memory panel: button that locks the selected bytes at their current values.
debug-a7800-freeze-bytes = 現在の値を固定
# Context: Atari 7800 debugger, memory panel: button beside a frozen address range that releases it.
debug-a7800-unfreeze = 固定を解除

## Atari Jaguar video viewers

# Context: Title and menu item of the debugger panel for sound output.
debug-jag-audio = Jaguar オーディオ
# Context: Title and menu item of the debugger panel for the CD unit.
debug-jag-cd = Jaguar CD
# Context: Title and menu item of the debugger panel for the save memories.
debug-jag-saves = セーブデバイス
# Context: Title and menu item of the debugger panel for the controllers.
debug-jag-ports = コントローラーポート
# Context: Device panels when the emulation stopped where the device cannot be read.
debug-jag-device-unavailable = 現在の時点ではこのデバイスを利用できません。
# Context: Audio panel label: the serial clock in use. SCLK is a register name.
debug-jag-sclk = 実効 SCLK
# Context: Audio panel, value of Effective SCLK: no clock is running.
debug-jag-sclk-idle = 停止中
# Context: Audio panel, value of Effective SCLK: the Jerry chip makes the clock.
debug-jag-sclk-internal = Jerry クロック
# Context: Audio panel, value of Effective SCLK: the CD unit makes the clock.
debug-jag-sclk-external = 外部クロック
# Context: Audio panel, title of the graph with the console's sound. I²S is the link's name.
debug-jag-i2s-output = I²S 出力
# Context: Audio panel, title of the graph with the disc's sound. CD-DA is the format's name.
debug-jag-cdda-input = CD-DA 入力
# Context: Audio panel graphs before any sound was recorded.
debug-jag-no-audio = オーディオサンプルを待機中
# Context: CD and audio panels, note above a list whose oldest entries are gone.
debug-jag-history-cut = 古い項目を { $count } 件破棄
# Context: CD panel label: the disc in the tray.
debug-jag-disc = ディスク
# Context: CD panel, title of the list with waiting data. FIFO is the hardware's queue.
debug-jag-fifo = FIFO（32 ビットワード）
# Context: CD panel label: the half of a queue entry that is kept for the next read.
debug-jag-fifo-low = ラッチ済み下位ワード
# Context: CD panel, title of one session's track list. TOC means table of contents.
debug-jag-toc-session = セッション { $session } の TOC
# Context: CD panel, title of the log of messages with the drive. DSA is the link's name.
debug-jag-dsa = DSA コマンドと応答のログ
# Context: Drive log, kind of entry: sent to the drive.
debug-jag-dsa-command = コマンド
# Context: Drive log, kind of entry: received from the drive.
debug-jag-dsa-response = 応答
# Context: CD panel, disc number in the list of sectors read.
debug-jag-sector-disc = ディスク { $disc }
# Context: Save devices panel, section title: the save memory in the cartridge.
debug-jag-cart-eeprom = カートリッジ EEPROM
# Context: Save devices panel, section title: the save memory in the CD unit.
debug-jag-cd-eeprom = CD EEPROM
# Context: Save devices panel, section title. The product name of a save cartridge.
debug-jag-memory-track = Memory Track
# Context: Save devices panel, when the machine does not have this device.
debug-jag-save-unfitted = このセーブデバイスは装着されていません。
# Context: Save devices panel, size and number of the last change.
debug-jag-save-size = { $bytes } バイト · 世代 { $generation }
# Context: Save devices panel, label of the field to jump to a hexadecimal position.
debug-jag-save-offset = 16 進オフセット
# Context: Controller ports panel label: the button row that the game selected.
debug-jag-port-latch = 行ラッチ
# Context: Controller ports panel, title of one port.
debug-jag-port = ポート { $port }
# Context: Controller ports panel: nothing is connected.
debug-jag-port-empty = 未接続
# Context: Controller ports panel, device name: the console's own controller.
debug-jag-port-pad = Jaguar パッド
# Context: Controller ports panel, device name: an adapter for four controllers. A product name.
debug-jag-port-tap = Team Tap
# Context: Controller ports panel, device name: a controller with a turning knob.
debug-jag-port-rotary = ロータリーコントローラー
# Context: Controller ports panel, device name: the knob controller with an identification part.
debug-jag-port-rotary-id = 識別ダイオード付きロータリーコントローラー
# Context: Controller ports panel, device name: an Atari ST mouse.
debug-jag-port-mouse-st = ST マウス
# Context: Controller ports panel, device name: a Commodore Amiga mouse.
debug-jag-port-mouse-amiga = Amiga マウス
# Context: Controller ports panel, device name: an Amiga mouse on an adapter for the Atari ST.
debug-jag-port-mouse-amiga-st = ST アダプター接続の Amiga マウス
# Context: Controller ports panel, state of a mouse or knob: position, movement left to report, buttons.
debug-jag-port-encoder = X/Y 位相 { $x }/{ $y } · 保留 { $dx }/{ $dy } · ボタン { $buttons }
# Context: Controller ports panel, title of the button grid. Pro buttons are extra buttons of a later controller.
debug-jag-port-matrix = スイッチマトリックスの行 0–3 · Pro ボタン
# Context: Controller ports panel, one socket of the Team Tap adapter.
debug-jag-port-socket = ソケット { $socket }

# Context: Tab and title of the viewer for the picture's objects.
debug-jag-video-objects = オブジェクト
# Context: Tab and title of the viewer for the two buffers of one screen line.
debug-jag-video-line-buffers = ラインバッファ
# Context: Tab and title of the palette viewer. CLUT is the hardware's name.
debug-jag-video-clut = CLUT
# Context: Tab and title of the viewer for the beam position and video interrupts.
debug-jag-video-timing = ビデオタイミング
# Context: Video viewers when the emulation stopped where they cannot be read.
debug-jag-video-unavailable = この停止位置ではビデオビューアを使用できません。
# Context: Objects viewer status line. OLP and OBF are register names.
debug-jag-video-status = OLP ${ $olp } · OBF { $flag } · 記録したライン { $lines }
# Context: Objects viewer before any line was recorded.
debug-jag-video-no-pass = オブジェクトの処理はまだありません。ゲームを実行するかステップ実行してください。
# Context: Objects viewer while recording is off.
debug-jag-video-start-frame = キャプチャを開始してから 1 フレーム実行してください。
# Context: Objects viewer hint above the recorded picture.
debug-jag-video-click-pixel = ピクセルをクリックすると描画したオブジェクトがわかります。記録したラインごとに 1 行です。
# Context: Objects viewer button that saves the picture. The ellipsis means a file dialog follows.
debug-jag-video-save-png = PNG を保存…
# Context: Objects viewer, title of the graph with the time spent on each line.
debug-jag-video-line-cost = ラインごとのコスト（システムティック）
# Context: Tooltip on one line of the cost graph. VC is the line counter, a phrase is eight bytes.
debug-jag-video-line-row = VC { $vc } · オブジェクト { $objects } · フレーズ { $phrases } · { $ticks } ティック
# Context: State of a recorded line: the object list is still being processed.
debug-jag-video-line-running = 処理中
# Context: State of a recorded line: the time ran out before the list ended.
debug-jag-video-line-cut-off = 打ち切り
# Context: Objects viewer, title of the list for the chosen line. VC is the line counter.
debug-jag-video-list-at = VC { $vc } のオブジェクトリスト
# Context: Objects viewer, note below a list that was shortened.
debug-jag-video-omitted = ほかに { $count } 個のオブジェクトは表示されていません。
# Context: Object list header: where the object is in memory. Room: ~10 characters.
debug-jag-video-col-address = アドレス
# Context: Object list header: kind of object. Room: ~10 characters.
debug-jag-video-col-type = 種類
# Context: Object list header: remaining lines. Room: ~8 characters.
debug-jag-video-col-height = 高さ
# Context: Object list header: bits per pixel. Room: ~8 characters.
debug-jag-video-col-depth = 色深度
# Context: Object list header: zoom factors. Room: ~10 characters.
debug-jag-video-col-scale = スケール
# Context: Object list header: option bits. Room: ~8 characters.
debug-jag-video-col-flags = フラグ
# Context: Object list header: pixels written to the line. Room: ~8 characters.
debug-jag-video-col-words = ワード
# Context: Object list header: time spent. Room: ~8 characters.
debug-jag-video-col-ticks = ティック
# Context: Object list header: result of a branch object. Room: ~12 characters.
debug-jag-video-col-branch = 分岐
# Context: Object list, condition of a branch object: the beam is in the second half of the line.
debug-jag-video-second-half = 後半
# Context: Object list, condition of a branch object that is never true.
debug-jag-video-never = なし
# Context: Object list, a branch object that was followed. $target is an address.
debug-jag-video-taken = { $condition } → ${ $target } 分岐した
# Context: Object list, a branch object that was not followed. $target is an address.
debug-jag-video-not-taken = { $condition } → ${ $target } 分岐しない
# Context: Details of the chosen object, first line. Header and link are its fields in memory.
debug-jag-video-object-head = { $kind }（${ $address }）· ヘッダー ${ $header } · リンク ${ $link }
# Context: Details of the chosen object, second line. pitch, dwidth, iwidth, index and firstpix are field names.
debug-jag-video-object-data = データ ${ $data } · pitch { $pitch } · dwidth { $dwidth } · iwidth { $iwidth } · index { $index } · firstpix { $first }
# Context: Details of the chosen object when none of its lines were drawn. OP is the Object Processor.
debug-jag-video-no-rows = OP はこのオブジェクトの行に到達していません。
# Context: Details of the chosen object when it has no picture to show.
debug-jag-video-no-bitmap = ビットマップのプレビューはありません。
# Context: Title of the chosen object's picture, read from the current memory.
debug-jag-video-bitmap = 現在のメモリから読んだビットマップ { $width }×{ $height }
# Context: Result of a click on the picture: the object that drew that pixel. VC is the line counter.
debug-jag-video-pick-object = VC { $vc } ワード { $word }: オブジェクト { $index }、{ $kind }（${ $address }）
# Context: Result of a click on the picture: the object is not in the shortened list.
debug-jag-video-pick-past = VC { $vc } ワード { $word }: リスト上限を超えたオブジェクトが描画
# Context: Result of a click on the picture: only background is there.
debug-jag-video-pick-none = VC { $vc } ワード { $word }: 書き込んだオブジェクトはありません
# Context: Line buffers viewer hint. VMODE is a register name.
debug-jag-video-lines-help = 各 720 ワードを現在の VMODE でデコードしています。ワードをクリックしてください。
# Context: Line buffers viewer, title of the buffer that is on screen now.
debug-jag-video-buffer-scan = バッファ { $name } · 出力中
# Context: Line buffers viewer, title of the buffer being filled. OP is the Object Processor.
debug-jag-video-buffer-write = バッファ { $name } · OP 書き込みバッファ
# Context: Line buffers viewer, the chosen word in buffers A and B.
debug-jag-video-word = ワード { $word } · A ${ $a } · B ${ $b }
# Context: Palette viewer, number and value of the chosen colour.
debug-jag-video-entry = エントリ { $index } · ${ $value }
# Context: Video timing viewer: current beam position. HC and VC are counter names.
debug-jag-video-beam = ビーム: HC { $hc }（{ $half } 半分目）· VC { $vc }（フィールド { $field }）
# Context: Video timing viewer, beam position of one interrupt, after its sources. HC and VC are counter names.
debug-jag-video-irq-at = 位置: HC { $hc }（{ $half } 半分目）· VC { $vc }（フィールド { $field }）
# Context: Video timing viewer: interrupts the game turned on. INT1 is a register name.
debug-jag-video-int-enabled = INT1 有効: { $sources }
# Context: Video timing viewer: interrupts that wait for the processor. INT1 is a register name.
debug-jag-video-int-pending = INT1 保留中: { $sources }
# Context: Video timing viewer, interrupt source: the line counter.
debug-jag-video-source-video = ビデオ
# Context: Video timing viewer, interrupt source: a stop object of the Object Processor.
debug-jag-video-source-op-stop = OP 停止
# Context: Video timing viewer: the list of interrupt sources is empty.
debug-jag-video-none = なし
# Context: Video timing viewer, title of the interrupt log.
debug-jag-video-irqs = 発生した割り込み（新しい順）
# Context: Video timing viewer: recording is on and the interrupt log is empty.
debug-jag-video-irqs-empty = 記録はありません。
# Context: Video timing viewer: recording is off, so there is no interrupt log.
debug-jag-video-irqs-start = 記録するにはキャプチャを開始してください。
# Context: Tab and title of the viewer for blitter commands. The blitter copies and fills memory.
debug-jag-blit-log = ブリッターログ
# Context: Blitter log choice: show the previous complete field.
debug-jag-blit-last-field = 直近の完全なフィールド
# Context: Blitter log choice: show the field that is still being drawn.
debug-jag-blit-running-field = 進行中のフィールド
# Context: Blitter log status line: number of commands and their total time.
debug-jag-blit-status = コマンド { $blits } 件 · { $ticks } ティック
# Context: Blitter log warning when recording began in the middle of a field.
debug-jag-blit-partial = フィールドの途中で記録を開始したため、それ以前のコマンドはありません。
# Context: Blitter log warning when there were too many commands to keep.
debug-jag-blit-omitted = ログは打ち切られました：さらに { $count } 件のコマンドは保存されていません。
# Context: Blitter log when the chosen field has no commands.
debug-jag-blit-empty = このフィールドにブリッターコマンドはありません。
# Context: One row of the blitter log: number, line, size, source and destination address generators, time.
debug-jag-blit-row = #{ $index } · VC { $vc } · { $size } · A{ $source } → A{ $destination } · { $ticks } ティック
# Context: Blitter log, mark on a command that the game stopped.
debug-jag-blit-aborted = 中止
# Context: Details of the chosen blitter command. $bits lists hardware flag names.
debug-jag-blit-mode = コマンド ${ $command } · { $bits }
# Context: Details of the chosen blitter command: colour shading and depth, each on or off.
debug-jag-blit-shading = グーロー: { $gouraud } · Z: { $depth }
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-on = オン
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-off = オフ
# Context: Details of the chosen blitter command: where it reads. bpp means bits per pixel.
debug-jag-blit-source = 転送元 A{ $generator }: ベース ${ $base } · ピクセル ({ $x }, { $y }) · { $bpp } bpp · 幅 { $width } · X ステップ { $step }
# Context: Details of the chosen blitter command: where it writes. bpp means bits per pixel.
debug-jag-blit-destination = 転送先 A{ $generator }: ベース ${ $base } · ピクセル ({ $x }, { $y }) · { $bpp } bpp · 幅 { $width } · X ステップ { $step }
# Context: Value of X step in the blitter details: eight bytes at a time.
debug-jag-blit-step-phrase = フレーズ
# Context: Value of X step in the blitter details: one pixel at a time.
debug-jag-blit-step-pixel = ピクセル
# Context: Value of X step in the blitter details: the position does not move.
debug-jag-blit-step-hold = 固定
# Context: Value of X step in the blitter details: a fractional amount set by the game.
debug-jag-blit-step-increment = 増分
# Context: Details of the chosen blitter command: time, memory accesses and beam position at the start.
debug-jag-blit-cost = システムティック { $ticks } · 読み出し { $reads } 回 · 書き込み { $writes } 回 · 開始位置 HC { $hc } VC { $vc }
# Context: Blitter details, title of the register table.
debug-jag-blit-registers = 開始時のレジスタ
# Context: Blitter viewer hint above the picture that marks a command's pixels.
debug-jag-blit-overlay = 記録された画面ライン。印の付いたピクセルは、このコマンドが書き込んだバイトを表示しています。フレーズ書き込みは 8 バイトすべてを数えます。
# Context: Blitter viewer when the command wrote nothing that is on screen.
debug-jag-blit-not-visible = 書き込まれたバイトを表示する画面ラインは記録されていません。
# Context: Blitter viewer warning when a command wrote to too many places to record.
debug-jag-blit-spans-cut = 書き込み範囲が記録の上限を超えたため、印は不完全です。

## PC Engine event viewer (#603).

# Context: Debugger tab: timeline of hardware events of the PC Engine. Room: ~14 characters.
shell-debugger-pce-events-tab = PCE イベント
# Context: Button that begins recording events. Room: ~20 characters.
shell-debugger-pce-events-start = キャプチャ開始
# Context: Button that stops recording events. Room: ~20 characters.
shell-debugger-pce-events-stop = キャプチャ停止
# Context: Button that empties the recorded history. Room: ~20 characters.
shell-debugger-pce-events-clear = 履歴を消去
# Context: Shown while the event capture is off. Room: ~70 characters.
shell-debugger-pce-events-hint = キャプチャを開始してから、ゲームを実行またはステップしてください。
# Context: Shown while the recorded events are being fetched. Room: ~30 characters.
shell-debugger-pce-events-reading = セッションを読み込み中…
# Context: Shown when the capture is on and nothing was recorded yet. Room: ~50 characters.
shell-debugger-pce-events-empty = イベントはまだありません。ゲームを実行してください。
# Context: List entry that always shows the newest video field. Room: ~30 characters.
shell-debugger-pce-events-latest = 最新の完全なフィールド
# Context: Label of the list of video fields. Room: ~12 characters.
shell-debugger-pce-events-field-picker = フィールド
# Context: One video field, numbered. Room: ~20 characters.
shell-debugger-pce-events-field = フィールド { $field }
# Context: Mark on a video field recorded only in part. Room: ~12 characters.
shell-debugger-pce-events-partial = 一部
# Context: Warning: events beyond the limit were not kept. Room: ~50 characters.
shell-debugger-pce-events-lost = { $count } 件がフィールドの上限を超えました
# Context: Number of events listed below. Room: ~30 characters.
shell-debugger-pce-events-count = { $count } 件を表示
# Context: Accessible name of the plot of events by scanline and position. Room: ~40 characters.
shell-debugger-pce-events-map = PC Engine フィールドのイベント図
# Context: Caption of the plot: rows are scanlines, columns are master clocks. Room: ~40 characters.
shell-debugger-pce-events-axes = ライン ↓ · マスタークロック →
# Context: Which CPU instruction was running when the event happened. Room: ~40 characters.
shell-debugger-pce-events-during = { $address } の命令の実行中
# Context: Button that opens the disassembly at that instruction. Room: ~24 characters.
shell-debugger-pce-events-listing = リストで表示
# Context: Filter checkbox: CPU writes to the video display controller. Room: ~16 characters.
shell-debugger-pce-events-vdc = VDC 書き込み
# Context: Filter checkbox: CPU writes to the color encoder. Room: ~16 characters.
shell-debugger-pce-events-vce = VCE 書き込み
# Context: Filter checkbox: CPU writes to the sound generator. Room: ~16 characters.
shell-debugger-pce-events-psg = PSG 書き込み
# Context: Filter checkbox: interrupt activity. Room: ~16 characters.
shell-debugger-pce-events-irq = 割り込み
# Context: Filter checkbox: direct memory transfers. Room: ~16 characters.
shell-debugger-pce-events-dma = DMA
# Context: Filter checkbox: CD sectors delivered by the drive. Room: ~16 characters.
shell-debugger-pce-events-cd = CD セクタ
# Context: Filter checkbox: 4-bit samples of the ADPCM decoder. Room: ~16 characters.
shell-debugger-pce-events-adpcm = ADPCM ニブル
# Context: Event: the video controller raised status bits. Room: ~30 characters.
shell-debugger-pce-events-status = { $chip } ステータス { $bits }
# Context: Event: an interrupt input became active. Room: ~30 characters.
shell-debugger-pce-events-asserted = { $line } アサート
# Context: Event: an interrupt input became inactive. Room: ~30 characters.
shell-debugger-pce-events-released = { $line } 解除
# Context: Event: the timer asked for an interrupt. Room: ~30 characters.
shell-debugger-pce-events-timer-set = タイマー要求セット
# Context: Event: the timer interrupt request was cleared. Room: ~30 characters.
shell-debugger-pce-events-timer-clear = タイマー要求クリア
# Context: Event: the CPU read an interrupt vector. Room: ~40 characters.
shell-debugger-pce-events-handler = 割り込みベクタ { $vector } → { $target }
# Context: Event: the drive delivered a data sector. Room: ~30 characters.
shell-debugger-pce-events-data-sector = データセクタ { $lba }
# Context: Event: playback reached an audio sector. Room: ~30 characters.
shell-debugger-pce-events-audio-sector = CD-DA セクタ { $lba }
# Context: Event: the ADPCM decoder read a 4-bit sample. Room: ~40 characters.
shell-debugger-pce-events-nibble = ADPCM ニブル { $value }({ $address })

# Context: Tab and title of the viewer that shows which chip used the main bus over time.
debug-jag-bus-timeline = バス調停
# Context: Bus timeline when the emulation stopped where it cannot be read.
debug-jag-bus-unavailable = この停止位置ではバスのタイムラインを使用できません。
# Context: Bus timeline, the period on show.
debug-jag-bus-field = フィールド · ティック { $start }–{ $end }
# Context: Bus timeline warning when the field had too many entries. Occupancy is the summary table.
debug-jag-bus-truncated = 記録上限に達しました。占有率はフィールド全体の値です。
# Context: Bus timeline, bus owner: the memory refresh.
debug-jag-bus-refresh = DRAM リフレッシュ
# Context: Bus timeline table header with three columns.
debug-jag-bus-columns = 基準ティック · バス占有 · 待機中のマスター
# Context: Bus timeline, bus owner: nobody.
debug-jag-bus-idle = アイドル
# Context: Bus timeline entry: a memory bank opened another row.
debug-jag-bus-page = DRAM バンク { $bank } · 行 { $row } を開く
# Context: Bus timeline, label of the field for a memory address.
debug-jag-bus-address = DRAM アドレス（16 進）
# Context: Bus timeline error below the address field.
debug-jag-bus-invalid-address = $000000 から $1FFFFF までの DRAM アドレスを入力してください。
# Context: Bus timeline button that shows the instruction that last wrote the address.
debug-jag-bus-writer-pc = 最後に書き込んだ命令 { $pc } へ移動
# Context: Bus timeline result: a chip wrote the address without a processor. DMA is that kind of transfer.
debug-jag-bus-writer-dma = 最後の書き込み：ティック { $at } の DMA 転送 { $beat }
# Context: Bus timeline result: a write is known but not where it came from.
debug-jag-bus-writer-unknown = 最後の書き込みは記録されていますが、実行した命令は不明です。
# Context: Bus timeline result: no write since recording began.
debug-jag-bus-writer-missing = ティック { $from } 以降、このバイトへの書き込みは記録されていません。

# Context: Atari 7800 debugger, audio panel: label before the YM2151 status register value.
debug-a7800-ym-status = ステータス
# Context: Atari 7800 debugger, audio panel: column header for which operators of a YM2151 channel are keyed on (playing).
debug-a7800-ym-key-on = キーオン

# Context: Button that starts the search for programming mistakes in the running game.
debug-jag-fault-start = 検出を開始
# Context: Button that stops the search for programming mistakes.
debug-jag-fault-stop = 検出を停止
# Context: Button on a finding that lets its rule report once more.
debug-jag-fault-again = 再検出を許可
# Context: Note in the panel with programming mistakes.
debug-jag-fault-coverage = ルールごとに最大4件を表示します。検出を停止すると結果が消去されます。
# Context: Panel with programming mistakes while its list is empty.
debug-jag-fault-empty = まだ検出されていません。
# Context: Finding, first line: which processor used which address.
debug-jag-fault-at = { $cpu } のアドレス { $address }。
# Context: Finding, second line: address of the instruction.
debug-jag-fault-pc = 命令のアドレスは { $pc } です。
# Context: Finding with advice: a jump outside the chip's own memory (SRAM).
debug-jag-fault-jag-external-branch = 外部メモリからの分岐で先読みした命令が壊れる可能性があります。分岐命令をローカル SRAM に移してください。
# Context: Finding with advice: a jump right after another jump. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-branch = 成立した分岐の遅延スロットに分岐命令があります。2番目の分岐をスロットの外に移してください。
# Context: Finding with advice. MOVEI and MOVE PC are instruction names. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-move = 成立した分岐の遅延スロットに MOVEI または MOVE PC があります。命令をスロットの外に移してください。
# Context: Finding with advice for step-by-step execution. MOVEI is an instruction name.
debug-jag-fault-jag-step-movei = 外部メモリの MOVEI をシングルステップすると先読みキューが空になることがあります。ローカル SRAM にコピーして実行してください。
# Context: Finding with advice: an address that is not a multiple of the data size.
debug-jag-fault-jag-operand-alignment = RISC オペランドが境界に揃っていません。オペランドのサイズに合わせて配置してください。
# Context: Finding with advice: a write used a value before it was ready.
debug-jag-fault-jag-indexed-store = インデックス付きストアが未確定の結果を読みました。先に読み取り依存関係を作ってください。
# Context: Finding with advice: a late read replaces a newer value in the same register.
debug-jag-fault-jag-load-overwrite = 保留中の外部ロードが同じレジスターを更新します。上書きの前に読み取り依存関係を作ってください。
# Context: Finding with advice. DMAEN is the name of a control bit.
debug-jag-fault-jag-dsp-dma-store = DSP が DMAEN を有効にしたまま DRAM にロングワードを書き込みました。外部アクセスの前に DMAEN を無効にしてください。
# Context: Finding with advice: the blitter was still busy. IDLE is the name of a status bit.
debug-jag-fault-jag-active-blitter-write = 転送中にブリッターのレジスターが変更されました。設定する前に IDLE を待ってください。
# Context: Finding with advice: a picture object at a wrong address.
debug-jag-fault-jag-object-alignment = 処理対象のビットマップヘッダーが境界に揃っていません。固定ヘッダーは16バイト、拡縮ヘッダーは32バイト境界に揃えてください。
# Context: Finding with advice: a picture list without an end mark. STOP is an object name.
debug-jag-fault-jag-object-no-stop = オブジェクトリストが STOP なしで終了しました。走査経路の末尾にタイプ4の STOP オブジェクトを置いてください。
# Context: Finding with advice: the save memory was locked. EWEN is a command name.
debug-jag-fault-jag-eeprom-protected = 書き込み保護中の EEPROM にプログラム命令が送られました。先に EWEN を送ってください。

## Game Boy Advance link desk (ADR-0034 D14).

# Context: Heading of the Game Boy Advance link desk.
gba-link-title = ゲームボーイアドバンス通信
# Context: Button: leave the link desk.
gba-link-back = ライブラリに戻る
# Context: Button: pause the linked consoles.
gba-link-pause = 一時停止
# Context: Button: continue the paused consoles.
gba-link-resume = 再開
# Context: Button: power off every linked console.
gba-link-end = 通信を終了
# Context: Label of the console count selector.
gba-link-consoles = 本体の数
# Context: Name of one linked console; $number is 1 to 4.
gba-link-console = 本体{ $number }
# Context: Title over the screen of the focused console; $number is 1 to 4.
gba-link-console-focus = 本体{ $number } · 操作中
# Context: Label of the choice between one window and a window per console.
gba-link-screens = 画面
# Context: Choice: every console in one window.
gba-link-one-window = 1つのウィンドウ
# Context: Choice: each console in a window of its own.
gba-link-windows = 本体ごとのウィンドウ
# Context: Checkbox: the console whose window is active is the one heard.
gba-link-follow-focus = 選択中のウィンドウの音を出す
# Context: Checkbox: the gamepad or keys of console 1 drive whichever console has the focus.
gba-link-follow-controls = 本体1の操作を対象の本体に移す
# Context: Label of the choice of the focused console, which is heard; F6 and Alt are key names.
gba-link-focus = 操作対象 (F6 または Alt+1–4)
# Context: Title of one console's window; $number is 1 to 4.
gba-link-window-title = ゲームボーイアドバンス — 本体{ $number }
# Context: Title of the window of the focused console.
gba-link-window-title-focus = ゲームボーイアドバンス — 本体{ $number }（操作中）
# Context: Notice after the player closed one console's window.
gba-link-window-closed = 本体のウィンドウが閉じられたため、すべての本体をここに表示します。
# Context: Error for a console window; $reason is English text from the system.
gba-link-window-failed = 本体のウィンドウを表示できません: { $reason }
# Context: Notice: the linked consoles stopped on an error.
gba-link-stopped = 通信セッションが停止しました。
# Context: Notice: a command was not accepted; $reason is English text from the program.
gba-link-refused = 通信セッションがコマンドを拒否しました: { $reason }
# Context: Notice: the session started without sound; $reason is English text from the system.
gba-link-no-audio = オーディオデバイスがありません: { $reason }
# Context: Button: put the cartridge of the first console in every console.
gba-link-copy-cartridge = 本体1のカートリッジを全部に使う
# Context: Button on a console: opens the file picker.
gba-link-choose-cartridge = カートリッジを選ぶ…
# Context: Button on a console: empty its cartridge slot.
gba-link-remove-cartridge = 取り外す
# Context: Under a console without a cartridge. Single-Pak is Nintendo's name for one-cartridge multiplayer.
gba-link-empty-slot = スロットは空：1カートリッジ通信の受信を待ちます。
# Context: Explains the empty cartridge slot, in the setup of the link.
gba-link-download-hint = カートリッジのない本体はBIOSから起動し、他の本体からゲームを受信できます。
# Context: Shown instead of the start button while every slot is empty.
gba-link-need-cartridge = 少なくとも1台にカートリッジを選んでください。
# Context: Error: a multiboot (.mb) program was chosen as a cartridge.
gba-link-multiboot = マルチブートプログラムはカートリッジではありません。ライブラリから起動してください。
# Context: Button: power on every console on the cable.
gba-link-start = 通信を開始
# Context: Shown until the first picture of the linked consoles.
gba-link-starting = 本体を起動中…
# Context: Shown in the main window while each console has its own.
gba-link-windows-live = 各本体は専用のウィンドウに表示されています。
# Context: Label before the controller assigned to one console.
gba-link-controls = 操作:
# Context: Controller choice: a gamepad; $number is 1 to 4.
gba-link-pad = ゲームパッド{ $number }
# Context: Controller choice: a keyboard layout; $number is 1 to 3.
gba-link-keys = キーボード{ $number }
# Context: Controller choice: a gamepad and a keyboard layout together.
gba-link-pad-keys = ゲームパッド{ $pad } + キーボード{ $keyboard }
# Context: Controller choice: nothing drives this console.
gba-link-unassigned = 割り当てなし
# Context: Keys of keyboard 1, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-first = 矢印 · Z X · A S · Backspace · Enter
# Context: Keys of keyboard 2, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-second = I J K L · N M · U O · H · P
# Context: Keys of keyboard 3 (numeric keypad), in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-third = テンキー 8 4 6 2 · 0 . · 7 9 · + · Enter

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Performance panel heading: how the Jaguar processors share the memory bus. Room: ~32 characters.
shell-performance-jag-bus = プロセッサー別のメモリバス
# Context: Performance panel note under the Jaguar bus heading. Room: two lines.
shell-performance-jag-note = 1フィールドのうちバスを占有した割合です。数秒ごとに1フィールドだけ計測します。
# Context: Performance panel line under one Jaguar processor; $percent of a field waiting for the bus, $transfers a count. Room: one line.
shell-performance-jag-wait = 待ち { $percent }% · 転送 { $transfers } 回

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Title and menu item of the debugger panel that measures where the processors spend time.
shell-debugger-profiler = プロファイラー
# Context: Debugger panels, button that starts recording. Room: ~20 characters.
shell-debugger-capture-start = 記録を開始
# Context: Debugger panels, button that stops recording. Room: ~20 characters.
shell-debugger-capture-stop = 記録を停止
# Context: Debugger panels, button that empties the record. Room: ~20 characters.
shell-debugger-capture-clear = 履歴を消去
# Context: Profiler summary line. Both values are counts.
shell-debugger-jag-profile-totals = { $instructions } 命令 · 基準ティック { $ticks }
# Context: Profiler note that explains how a processor's time is counted.
shell-debugger-jag-profile-time = 命令の開始から完了までの時間を数えます。命令の時間は重なることがあります。
# Context: Profiler warning when the record has gaps. All values are counts.
shell-debugger-jag-profile-loss = 部分的なプロファイル · 省略した実行 { $omitted } · 対応のない完了 { $unpaired } · 破棄した開始 { $abandoned }
# Context: Profiler table header with three columns. Keep the spacing between them.
shell-debugger-jag-profile-columns = アドレス    実行回数     ティック
# Context: Title of the panel that shows how much each chip uses the main bus.
shell-debugger-jag-load = バス負荷
# Context: Bus load panel, the measured period. $ticks is its length.
shell-debugger-jag-load-field = 直近の完全な映像フィールド · 基準ティック { $ticks }
# Context: Bus load table header: the chip that uses the bus. Room: ~16 characters.
shell-debugger-jag-load-master = バスマスター
# Context: Bus load table header: percentage of time on the bus. Room: ~16 characters.
shell-debugger-jag-load-busy = バス占有率
# Context: Bus load table header: how often the chip got the bus. Room: ~16 characters.
shell-debugger-jag-load-grants = 獲得回数
# Context: Bus load table header: time spent waiting for the bus. Room: ~16 characters.
shell-debugger-jag-load-wait = 待ちティック
# Context: Bus load panel before the first measurement.
shell-debugger-jag-load-waiting = バス負荷を見るには、映像フィールドを1つ最後まで実行してください。
# Context: Bus load table row: the chip that builds the picture. A hardware name.
shell-debugger-jag-object-processor = Object Processor
# Context: Bus load table row: the chip that copies and fills memory. A hardware name.
shell-debugger-jag-blitter = Blitter
