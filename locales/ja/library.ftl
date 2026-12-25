# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/library.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## First-run screen, shown in place of the game list before any folder.

# Context: First-run screen heading. Room: one line, ~40 characters.
library-first-run-heading = ゲームの入ったフォルダーを追加
# Context: First-run screen, help text under the heading. Room: two lines at the default width.
library-first-run-help = ライブラリには、フォルダーとそのサブフォルダーにあるゲームが並びます。フォルダーの追加や削除は「設定」でできます。
# Context: First-run screen, primary button that opens the folder picker. Room: ~20 characters.
library-first-run-add-folder = フォルダーを追加…
# Context: Accessible name of the game list, also when it is empty. Read by screen readers only.
library-collection = ゲームコレクション

## ROM hacks: fan-made versions of a game. Never the emulator's own
## approximations, which are Accuracy workarounds (UX-A2).

# Context: Library game details (Overview) and the game's context menu: looks up ROM hacks for this game. Room: ~24 characters.
library-find-rom-hacks = ROM ハックを探す…
# Context: Title of the ROM hacks browser window. Room: ~24 characters.
library-rom-hacks-title = ROM ハック

## Game details sidebar and library controls. Added in UX-A5.

# Context: Game details sidebar, Details tab: fold header over the code, header name, file path, CRC32, SHA-1, board and Copy hashes. Closed in the Player view. Room: ~16 characters.
library-details-technical = 技術情報
# Context: Game details sidebar, Details tab: heading over what the original package of a title of the build held, such as cards, dice and a screen sheet. Room: ~24 characters.
library-details-box = 箱の中身
# Context: Game details sidebar, Details tab: heading over the names a game had in other regions, and its file name. Room: ~24 characters.
library-details-names = ほかの名前
# Context: Game details sidebar, Details tab, Other names: the region of one name. Room: ~14 characters.
library-name-region = { $region ->
       [usa] アメリカ
       [europe] ヨーロッパ
       [france] フランス
       [brazil] ブラジル
       [japan] 日本
       [korea] 韓国
       [asia] アジア
      *[world] 全世界
    }
# Context: Systems sidebar entry under All Games that lists the games played most recently. Also its accessible name. Room: ~20 characters.
library-recently-played = 最近遊んだゲーム
# Context: Icon-only Library toolbar button that rescans folders and clears the search and filters. Also its tooltip and accessible name.
library-refresh-library = ライブラリを更新して検索をクリア

## Continue playing shelf at the top of All Games in the Grid. Added in UX-C2.

# Context: Library, Grid view, All Games: heading of the shelf of the games played last, above the grid. Room: one line, ~24 characters.
library-continue-playing = 続きから遊ぶ
# Context: Library, Continue playing shelf: accessible name of one game's card, which starts the game. Read by screen readers only. $title is the game's title.
library-continue-card = { $title } の続きから
# Context: Library, Continue playing shelf: one line under a card's title giving when its latest save state was written. $time is a date or time formatted by the app. Room: ~24 characters, elided.
library-continue-saved = 保存 { $time }
# Context: Library, Continue playing shelf: one line under a card's title when the game has no save state, so its cover is shown instead of a save picture. Room: ~24 characters, elided.
library-continue-no-save = ステートセーブなし

## Game details hero, picture filmstrip and picture viewer. Added in UX-C3.

# Context: Game details sidebar, label above the horizontal strip of game pictures. Room: ~20 characters.
library-pictures = 画像
# Context: Caption of the front of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-front = パッケージ表
# Context: Caption of the back of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-back = パッケージ裏
# Context: Caption of the game's title screen picture, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-title = タイトル画面
# Context: Caption of a screenshot, in the picture strip (accessible name) and the picture viewer. $index is the screenshot's number, 1 to 5. Room: ~24 characters.
library-picture-screenshot = スクリーンショット { $index }
# Context: Picture viewer, bottom bar: which picture is shown out of how many. $index is the picture's position, $total the number of pictures. Room: ~8 characters.
library-viewer-counter = { $index } / { $total }
# Context: Accessible name of the full-screen picture viewer. Read by screen readers only.
library-viewer = ゲーム画像ビューアー
# Context: Picture viewer, round arrow button over the left edge of the picture. Accessible name only. Read by screen readers.
library-viewer-previous = 前の画像
# Context: Picture viewer, round arrow button over the right edge of the picture. Accessible name only. Read by screen readers.
library-viewer-next = 次の画像
# Context: Picture viewer, bottom bar button that closes the viewer. Room: ~16 characters.
library-viewer-close = 画像を閉じる
# Context: Picture viewer, bottom bar toggle button for title screens and screenshots: show the picture at a whole-number scale, with sharp pixels. Room: ~16 characters.
library-viewer-integer-scale = 整数倍拡大
    .tooltip = 画像を整数倍で表示し、ピクセルをくっきり見せます
# Context: Picture viewer, bottom bar button that makes the shown picture the game's backdrop at the top of its details. Room: ~20 characters.
library-viewer-set-backdrop = 背景に設定
# Context: Picture viewer, bottom bar tag shown instead of "Set as backdrop" when the shown picture is already the game's backdrop. Also read by screen readers on that picture in the strip. Room: ~20 characters.
library-viewer-current-backdrop = 現在の背景
# Context: Picture viewer, shown in place of the picture while it downloads. Room: ~24 characters.
library-viewer-loading = 読み込み中…
# Context: Picture viewer, shown in place of the picture when it cannot be downloaded or read. Room: ~24 characters.
library-viewer-unavailable = 画像を利用できません

## Soundtrack player and the library's Now playing bar. Added in UX-C4.

# Context: Soundtrack tab and Now playing bar: a track without a name in the games repository. $number is its two-digit track number, such as 02. Room: ~24 characters.
library-soundtrack-track = トラック { $number }
# Context: Soundtrack tab and Now playing bar: a cartridge track without a name. $number is its two-digit track number, $command its sound command, such as $05. Room: ~24 characters.
library-soundtrack-track-command = トラック { $number }（{ $command }）
# Context: Soundtrack tab, under the album's title: how many tracks and how long the album plays. $duration is a time such as 48:12 or 1:02:05. Room: ~28 characters.
library-soundtrack-summary = { $count ->
       *[other] { $count } トラック · { $duration }
    }
# Context: Soundtrack tab, under the album's title: where the music of a disc comes from. Room: ~16 characters.
library-soundtrack-source-cd = CD 音声
# Context: Soundtrack tab, shown instead of the player when the game's file is missing. Room: one line.
library-soundtrack-missing = ゲームファイルが見つかりません。
# Context: Soundtrack tab, shown before the host answers with the game's tracks. Room: one line.
library-soundtrack-looking = 音声トラックを探しています…
# Context: Soundtrack tab, for a disc without audio tracks. Room: one line.
library-soundtrack-no-cd-audio = このディスクにはCDオーディオトラックがありません。
# Context: Soundtrack tab: accessible name of the seek line under the current track. Read by screen readers only.
library-soundtrack-position = 再生位置
# Context: Soundtrack tab: what a screen reader says for the seek line's value. $elapsed and $total are times such as 0:18 and 2:30. Read by screen readers only.
library-soundtrack-position-value = { $elapsed } / { $total }
# Context: Soundtrack tab, right of the seek line and on the playing track's row: the time left in the track. $time is a time such as 1:12. Room: ~8 characters.
library-soundtrack-remaining = -{ $time }
# Context: Soundtrack tab: accessible name of the large round Play button, which plays or resumes the selected track. Read by screen readers only.
library-soundtrack-play = トラックを再生
# Context: Soundtrack tab: accessible name of the large round Pause button. Read by screen readers only.
library-soundtrack-pause = トラックを一時停止
# Context: Soundtrack tab: accessible name of the Previous track button. Read by screen readers only.
library-soundtrack-previous = 前のトラック
# Context: Soundtrack tab: accessible name of the Next track button. Read by screen readers only.
library-soundtrack-next = 次のトラック
# Context: Soundtrack tab: accessible name of the Shuffle toggle, which plays the album's tracks in a random order. Read by screen readers only, with its on or off state.
library-soundtrack-shuffle = シャッフル
# Context: Soundtrack tab: accessible name of the Repeat toggle, which plays the current track again and again. Read by screen readers only, with its on or off state.
library-soundtrack-repeat = トラックをリピート
# Context: Soundtrack tab: label of the volume slider. Room: ~12 characters.
library-soundtrack-volume = 音量
# Context: Soundtrack tab: accessible name of one track's row. $number is its two-digit number, $title its name, $time its length such as 2:30. Read by screen readers only.
library-soundtrack-row = { $number }. { $title }、{ $time }
# Context: Soundtrack tab: accessible name of the row of the track playing or paused. $time is the time left in it, such as 1:12. Read by screen readers only.
library-soundtrack-row-current = { $number }. { $title }、再生中、残り { $time }
# Context: Soundtrack tab, when Play is refused because a game is running in front of the library. Room: two lines.
library-soundtrack-blocked-game = ゲームがサウンドを使用中です。ここで聴くには、ゲームを一時停止してライブラリに戻ってください。
# Context: Soundtrack tab, when Play is refused because the music editor is open. Room: two lines.
library-soundtrack-blocked-music = ここで聴くには、ミュージックエディターを閉じてください。
# Context: Soundtrack tab, when a GBA soundtrack file (GSF) cannot be read. Room: two lines.
library-soundtrack-gsf-unreadable = 読み込めるGSFトラックが見つかりません。
# Context: Soundtrack tab, when a GBA soundtrack track fails to start. $detail is the technical reason, in English. Room: two lines.
library-soundtrack-gsf-failed = このGSFトラックは再生できません：{ $detail }
# Context: Accessible name of the Now playing bar at the bottom of the library, which keeps playing a game's soundtrack while the player browses. $title is that game's title. Read by screen readers only.
library-now-playing-region = サウンドトラック: { $title }
# Context: Now playing bar: accessible name of the album area (cover and titles), which shows the game and its Soundtrack tab. $track is the track's title, $title the game's. Read by screen readers only.
library-now-playing-show = { $title } の { $track }。サウンドトラックを表示
# Context: Now playing bar: accessible name of the round Close button, which stops the music and hides the bar. Read by screen readers only.
library-now-playing-close = 停止してプレーヤーを閉じる
# Context: Now playing bar: accessible name of the round Play button, which resumes the paused soundtrack. Read by screen readers only.
library-now-playing-play = サウンドトラックを再生
# Context: Now playing bar: accessible name of the round Pause button. Read by screen readers only.
library-now-playing-pause = サウンドトラックを一時停止
# Context: Now playing bar: accessible name of the Next button, which skips to the album's next track. Read by screen readers only.
library-now-playing-next = サウンドトラックの次のトラック

## Library list, toolbar and pad hints. Migrated in UX-B2.

# Context: Library, title of the systems sidebar (painted over its top), its accessible name and the name of the systems drawer. Room: ~16 characters.
library-systems = システム
# Context: Library, Systems sidebar: the first entry, which lists every game of every system. Room: ~20 characters.
library-systems-all = すべてのゲーム
# Context: Library, systems sidebar fold button while the sidebar is a narrow rail: accessible name and tooltip. Room: ~32 characters.
library-systems-open = システムサイドバーを開く
# Context: Library, systems sidebar fold button while the sidebar is open: accessible name and tooltip. Room: ~32 characters.
library-systems-collapse = システムサイドバーを折りたたむ
# Context: Library, systems sidebar: accessible name and tooltip of one system's row. $system is the system's name (never translated), $count the number of matching games. Room: ~48 characters.
library-system-row = { $count ->
       *[other] { $system }、{ $count } 本
    }
# Context: Library toolbar, label before the search field. Room: ~10 characters; the toolbar keeps to one line down to ~1000 pt windows.
library-filter = 絞り込み
# Context: Library toolbar, placeholder text inside the empty search field. Room: ~28 characters, the field may be 88 pt wide.
library-filter-hint = タイトル、システム、地域
# Context: Library toolbar, number of games when every game is shown. $total is the number of games. Room: ~16 characters.
library-game-count = { $total ->
       *[other] { $total } 本
    }
# Context: Library toolbar, number of games while a filter hides some. $shown is the number listed, $total the number in the library. Room: ~24 characters.
library-game-count-shown = { $total ->
       *[other] { $total } 本中 { $shown } 本
    }
# Context: Library toolbar, why Refresh is disabled while the library folders are being scanned: tooltip and accessible description. Room: one line.
library-refresh-scanning = ライブラリのフォルダーをスキャン中です。
# Context: Library toolbar, why Refresh is disabled when there is no library folder: tooltip and accessible description. Room: one line.
library-refresh-no-folders = 先にライブラリのフォルダーを追加してください。
# Context: Library, empty list after a search. $query is what the player typed. Room: one line.
library-empty-search = 「{ $query }」に一致するゲームはありません。
# Context: Library, help under "No games match" in Recently played. Room: one line.
library-empty-search-recent-help = ここでは遊んだことのあるゲームだけを検索します。
# Context: Library, help under "No games match" after a search. Room: one line.
library-empty-search-help = タイトル、システム、地域を検索します。
# Context: Library, empty list when the filters or the chosen system hide every game. Room: one line.
library-empty-filters = 絞り込み条件に一致するゲームはありません。
# Context: Library, help under "No games match the filters." Room: one line.
library-empty-filters-help = 条件を変えるか、別のシステムを選んでください。
# Context: Library, Recently played when no game was played yet. Room: one line.
library-empty-recent = まだ何も遊んでいません。
# Context: Library, help under "Nothing played yet." Room: one line.
library-empty-recent-help = 起動したゲームが新しい順にここに表示されます。
# Context: Library, empty list while the first scan of the folders runs. Room: one line.
library-empty-scanning = フォルダーをスキャン中…
# Context: Library, help under "Scanning your folders…". Room: one line.
library-empty-scanning-help = 識別されたゲームから順にここに表示されます。
# Context: Library, empty list when the folders hold no game. Room: one line.
library-empty = ライブラリにゲームがありません。
# Context: Library, help under "No games in the library." Refresh is the toolbar's rescan button. Room: one line.
library-empty-help = 「更新」でフォルダー内のゲームを探します。
# Context: First-run screen, question above the two view choices. TopEmu is the product name. Room: ~32 characters.
library-first-run-audience = TopEmu をどう使いますか？
# Context: First-run screen, first view choice (radio button): the Player view. Room: ~24 characters.
library-first-run-audience-player = ゲームを遊ぶ
# Context: First-run screen, second view choice (radio button): the Developer view. Room: ~24 characters.
library-first-run-audience-developer = ゲームを作る・デバッグする
# Context: First-run screen, help under the two view choices. Settings and Help are menu names. Room: two lines.
library-first-run-audience-help = 「ゲームを作る・デバッグする」を選ぶと、デバッガー、コマ送り、開発者ツールが加わります。「設定」または「ヘルプ」メニューで変更できます。
# Context: Library, Recently played: context menu entry that removes a game from the list (the game and its saves stay). Room: ~32 characters.
library-remove-recent = 「最近遊んだゲーム」から削除
# Context: Library, Recently played: appended to a game's accessible description. $key is the shortcut, such as Delete or ⌘⌫. Read by screen readers only.
library-remove-recent-shortcut = { $key } で「最近遊んだゲーム」から削除します。
# Context: Library, painted over a game's row or card while it is being loaded, beside a spinner. Room: ~12 characters.
library-loading = 読み込み中…
# Context: Library, accessible description of the game being loaded. $title is the game's title. Read by screen readers only.
library-loading-title = { $title } を読み込み中…
# Context: Library context menu and game details: starts the two-console Game Gear link for this game. Room: ~28 characters.
library-link-game-gears = Game Gear を 2 台接続
# Context: Library, disc menu of a 32X cartridge: pairs it with a Mega CD disc. Room: ~28 characters.
library-disc-pair-mega-cd = Mega CD の組み合わせを設定…
# Context: Library, disc menu of a paired 32X cartridge: removes the Mega CD pairing. Room: ~28 characters.
library-disc-unpair-mega-cd = Mega CD の組み合わせを解除
# Context: Library, companion disc menu: find the disc to start with on its own. Room: ~24 characters.
library-disc-auto = 自動検出
# Context: Library, companion disc menu: choose a CUE sheet to start with. CUE is a file type. Room: ~24 characters.
library-disc-cue = CUE で起動…
# Context: Library, companion disc menu: start without a disc. Room: ~12 characters.
library-disc-off = オフ
# Context: Library, value read by screen readers for a game's system, region or size when it is not known. Room: ~12 characters.
library-value-unknown = 不明
# Context: Library, value read by screen readers for "Last played" when the game was never played. Room: ~12 characters.
library-value-never = なし
# Context: Library, accessible description of a game's row or card. $system, $region and $size are values or "Unknown"; $played is a date or "Never". Read by screen readers only.
library-row-description = システム: { $system }。地域: { $region }。サイズ: { $size }。最終プレイ: { $played }。
# Context: Library, appended to the accessible description of an XBAND cartridge. XBAND is a product name. Read by screen readers only.
library-row-xband = XBAND 周辺機器カートリッジ。
# Context: Library, one more fact in a game's accessible description. $label is one of the field names below, $value its value. Read by screen readers only.
library-row-field = { $label }: { $value }。
# Context: Name of a game fact: the name stored in the game's header, when it differs from the title. Room: ~16 characters.
library-field-header-name = ヘッダー名
# Context: Name of a game fact: the archive (zip, 7z) the game file is in. Room: ~16 characters.
library-field-archive = アーカイブ
# Context: Name of a game fact: the disc paired with a cartridge. Room: ~16 characters.
library-field-companion-disc = 組み合わせディスク
# Context: Name of a game fact: the product code, such as T-12046. Room: ~16 characters.
library-field-code = 品番
# Context: Name of a game fact: the publisher. Room: ~16 characters.
library-field-publisher = 発売元
# Context: Name of a game fact: the release year. Room: ~16 characters.
library-field-year = 年
# Context: Name of a game fact: how well the game runs. Room: ~16 characters.
library-field-compatibility = 互換性
# Context: Library Table, tooltip line over a title: the header name. $name is the name stored in the game. Room: one line.
library-tooltip-header-name = ヘッダー名: { $name }
# Context: Library Table, tooltip line over a title: the archive. $archive is a file name. Room: one line.
library-tooltip-archive = アーカイブ: { $archive }

## Controller hints at the bottom of the library, painted while a controller is in use.

# Context: Library controller hint: what the X button does in the game details (fold them). Room: ~10 characters.
library-hint-fold = 折りたたむ
# Context: Library controller hint: what the X button does in the game details (open them). Room: ~10 characters.
library-hint-open = 開く
# Context: Library controller hint: the A button starts the selected game. Room: ~10 characters.
library-hint-play = 遊ぶ
# Context: Library controller hint: the X button opens the game details. Room: ~10 characters.
library-hint-details = 詳細
# Context: Library controller hint: the X button on a table header opens the list of columns to show. Room: ~10 characters.
library-hint-columns = 列
# Context: Library controller hint: the A button on a table header sorts by that column. Room: ~10 characters.
library-hint-sort = 並べ替え
# Context: Library controller hint: the shoulder buttons move between the library's areas. Room: ~10 characters.
library-hint-areas = エリア
# Context: Library controller hint: the D-pad Left moves to the systems sidebar. Room: ~10 characters.
library-hint-systems = システム
# Context: Library controller hint: the D-pad Up and Down pick a system. Room: ~10 characters.
library-hint-system = システム
# Context: Library controller hint: the A button moves from the systems sidebar to the games. Room: ~14 characters.
library-hint-to-games = ゲームへ
# Context: Library controller hint, key cap: the D-pad's Left direction. Room: ~6 characters.
library-hint-key-left = 左
# Context: Library controller hint, key cap: the D-pad's Up and Down directions. Room: ~8 characters.
library-hint-key-up-down = 上下
# Context: Game details controller hint: the A button chooses the focused control. Room: ~10 characters.
library-hint-choose = 決定
# Context: Game details controller hint: the B button goes back. Room: ~10 characters.
library-hint-back = 戻る
# Context: Game details controller hint: the X button closes the details. Room: ~10 characters.
library-hint-close = 閉じる
# Context: Game details controller hint: the D-pad Up and Down move between controls. Room: ~10 characters.
library-hint-controls = 項目
# Context: Game details controller hint: the D-pad Left and Right move between tabs. Room: ~10 characters.
library-hint-tabs = タブ

## Compatibility states: how well a game runs, from the games repository. Painted beside a five-bar meter.

# Context: Compatibility state: plays from start to finish with nothing wrong. Painted beside the meter in a Table cell 88 pt wide. Room: ~10 characters.
library-compat-perfect = 完璧
# Context: Compatibility state: can be finished, small problems. Room: ~10 characters.
library-compat-playable = プレイ可
# Context: Compatibility state: reaches gameplay, with problems. Room: ~10 characters.
library-compat-ingame = ゲーム内
# Context: Compatibility state: shows its intro or menus, then stops. Room: ~10 characters.
library-compat-intro = イントロ
# Context: Compatibility state: starts and shows a picture. Room: ~10 characters.
library-compat-loads = 起動のみ
# Context: Compatibility state: does not start. Room: ~10 characters.
library-compat-nothing = 起動せず
# Context: Compatibility state: nobody tested the game yet. Room: ~10 characters.
library-compat-untested = 未テスト
# Context: Game details, meaning of the Perfect compatibility state. Room: one line.
library-compat-perfect-says = 最初から最後まで問題なく遊べます。
# Context: Game details, meaning of the Playable compatibility state. Room: one line.
library-compat-playable-says = クリアできます。軽微な問題があります。
# Context: Game details, meaning of the In-game compatibility state. Room: one line.
library-compat-ingame-says = ゲームは遊べますが、進行を妨げる問題があります。
# Context: Game details, meaning of the Intro compatibility state. Room: one line.
library-compat-intro-says = イントロやメニューを表示した後に止まります。
# Context: Game details, meaning of the Loads compatibility state. Room: one line.
library-compat-loads-says = 起動して画面を表示します。それ以上は未確認です。
# Context: Game details, meaning of the Nothing compatibility state. Room: one line.
library-compat-nothing-says = 起動しません。
# Context: Game details, meaning of the Untested compatibility state. Room: one line.
library-compat-untested-says = まだ誰もテストしていません。

## Library Filters menu and the active filter chips.

# Context: Library toolbar, the Filters menu button when no filter is on. Room: ~10 characters.
library-filters = 絞り込み
# Context: Library toolbar, the Filters menu button with filters on. $count is how many. Room: ~14 characters.
library-filters-count = 絞り込み · { $count }
# Context: Filters menu, heading over the region check boxes. Room: ~16 characters.
library-filters-region = 地域
# Context: Filters menu, heading over the compatibility state check boxes. Room: ~16 characters.
library-filters-compatibility = 互換性
# Context: Filters menu check box and active filter chip: games with fan-made ROM hacks. Room: ~20 characters.
library-filter-hacks = ROM ハックあり
# Context: Filters menu check box and active filter chip: games with cheats. Room: ~20 characters.
library-filter-cheats = チートあり
# Context: Filters menu check box and active filter chip: games with save states. Room: ~20 characters.
library-filter-saves = セーブあり
# Context: Accessible name of an active filter chip, which removes the filter. $filter is the filter's name. Read by screen readers only.
library-filter-remove = 絞り込み「{ $filter }」を解除

## Library views, columns and sorting.

# Context: Library toolbar, accessible name of the three-segment view switch (Table, Grid, List). Read by screen readers only.
library-view = 表示
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-table = 表形式
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-grid = グリッド表示
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-list = リスト表示
# Context: Library toolbar, the Sort menu button. $column is a column name below, $arrow ↑ or ↓ for the order. Room: ~24 characters; the toolbar measures the longest column name.
library-sort = 並び順: { $column } { $arrow }
# Context: Library Table column header, Sort menu entry and column picker: the game's system. Room: ~14 characters.
library-column-system = システム
# Context: Library Table column header, Sort menu entry and column picker: the game's title. Room: ~14 characters.
library-column-title = タイトル
# Context: Library Table column header, Sort menu entry and column picker: the name stored in the game's header. Room: ~14 characters.
library-column-header-name = ヘッダー名
# Context: Library Table column header, Sort menu entry and column picker: the file size. Room: ~14 characters.
library-column-size = サイズ
# Context: Library Table column header, Sort menu entry and column picker: the game's regions. Room: ~14 characters.
library-column-region = 地域
# Context: Library Table column header, Sort menu entry and column picker: how well the game runs. Room: ~14 characters.
library-column-compatibility = 互換性
# Context: Library Table column header, Sort menu entry and column picker: when the game was last played. Room: ~14 characters.
library-column-last-played = 最終プレイ
# Context: Library table, a column header's accessible description. $key is the shortcut, Shift+F10. Read by screen readers only.
library-columns-shortcut = { $key } で表示する列を選びます。

## Game details sidebar: hero, tabs, actions and the Details tab. Migrated in UX-B2.

# Context: Library, accessible name of the game details sidebar (or sheet). Read by screen readers only.
library-details = ゲームの詳細
# Context: Library, the narrow rail's button that opens the game details: accessible name. Read by screen readers only.
library-details-open = ゲームの詳細を開く
# Context: Game details sidebar, chevron button at the hero's top right that folds the details: accessible name and tooltip. Room: ~24 characters.
library-details-fold = ゲームの詳細を折りたたむ
# Context: Game details as a narrow sheet: button painted at the hero's top left that returns to the list. Room: ~8 characters; the button is 56 pt wide.
library-details-back = 戻る
# Context: Game details, accessible name of the row of tabs. Read by screen readers only.
library-details-sections = ゲームの詳細の項目
# Context: Game details tab. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-details = 詳細
# Context: Game details tab: the game's music player. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-soundtrack = サウンドトラック
# Context: Game details tab: save states and save RAM. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-saves = セーブ
# Context: Game details tab: the game's cheat codes. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-cheats = チート
# Context: Game details, primary button that starts the game. Room: ~16 characters.
library-play = 遊ぶ
# Context: Game details, accessible name of the "…" button beside Play, which opens more actions. Read by screen readers only.
library-more-actions = ゲームのその他の操作
# Context: Game details "…" menu and context menu: opens this game's settings. Room: ~24 characters.
library-game-settings = ゲームの設定
# Context: Game details "…" menu: shows the game file in the system's file manager. Room: ~24 characters.
library-show-in-folder = フォルダーに表示
# Context: Game details "…" menu and Technical fold: copies the game's CRC32 and SHA-1 hashes. Room: ~16 characters.
library-copy-hashes = ハッシュをコピー
# Context: Game details, Technical fold: name of the game file. Room: ~12 characters.
library-field-file = ファイル
# Context: Game details, Technical fold: the cartridge board, such as a mapper name. Room: ~12 characters.
library-field-board = 基板
# Context: Game details of a Mega CD or 32X CD disc: label of the choice of the console it starts on, also a submenu of the "…" menu. Room: ~20 characters.
library-disc-system = ディスクのシステム
# Context: Disc system submenu: start the disc on a Mega CD. Mega CD is a system name. Room: ~20 characters.
library-disc-use-mega-cd = Mega CD を使う
# Context: Disc system submenu: start the disc on a 32X CD. 32X CD is a system name. Room: ~20 characters.
library-disc-use-32x-cd = 32X CD を使う
# Context: Game details, Neo Geo games: label before the support chip (the chip's value is data). Room: ~12 characters.
library-neogeo-support = 対応状況
# Context: Game details, Neo Geo games: chip for a set that runs only on the home console. AES is a hardware name. Room: ~12 characters.
library-neogeo-aes-only = AES のみ
# Context: Game details, Neo Geo games: label before the set picker. Room: ~12 characters.
library-neogeo-version = バージョン
# Context: Game details, Neo Geo set picker entry. $version is the set's label, $kind parent or clone, $support the support status (data). Room: ~40 characters.
library-neogeo-version-choice = { $version }（{ $kind ->
        [parent] 親
       *[clone] クローン
    } · { $support }）
# Context: Game details, Details tab: heading of guest diagnostics notes. Room: ~28 characters.
library-developer-notes = 開発者向けメモ
# Context: Game details, Details tab: copies a developer note's prompt. Room: ~14 characters.
library-developer-notes-copy = プロンプトをコピー

## Game details: compatibility card.

# Context: Game details, compatibility card: opens the game's compatibility report. Room: ~16 characters.
library-compat-view-report = レポートを見る
# Context: Game details, compatibility card: opens a form to report a problem with the game. Room: ~20 characters.
library-compat-report = 問題を報告
# Context: Tooltip on "Report a problem" when the game has no report yet and a diagnostic log exists. Room: two lines.
library-compat-report-new-with-log = 新規ゲームのフォームを開き、提案されたタイトルをコピーします。Logs フォルダーの診断ログを添付してください。
# Context: Tooltip on "Report a problem" when the game has no report yet. Room: one line.
library-compat-report-new = 新規ゲームのフォームを開き、提案された件名をコピーします
# Context: Tooltip on "Report a problem" when the game has a report and a diagnostic log exists. Room: two lines.
library-compat-report-existing-with-log = 報告を開き、コメント用に診断ログのメモをコピーします。Logs フォルダーのファイルを添付してください。
# Context: Compatibility card byline: a person checked the game. Room: one line.
library-compat-checked = 人が確認済み。
# Context: Compatibility card byline. $build is a seven-character build id. Room: one line.
library-compat-checked-build = ビルド { $build } で人が確認済み。
# Context: Compatibility card byline. $date is a date such as 5 Mar 2026. Room: one line.
library-compat-checked-date = 人が確認済み（{ $date }）。
# Context: Compatibility card byline. $build is a seven-character build id, $date a date such as 5 Mar 2026. Room: one line.
library-compat-checked-build-date = ビルド { $build } で人が確認済み（{ $date }）。
# Context: Compatibility card byline: only an automatic check ran. Room: one line.
library-compat-automatic = 自動チェックのみ。まだ誰も通しで遊んでいません。
# Context: Compatibility card byline: only an automatic check ran. $build is a seven-character build id. Room: one line.
library-compat-automatic-build = ビルド { $build } での自動チェックのみ。まだ誰も通しで遊んでいません。
# Context: Compatibility card byline, alone or after the sentences above: the automatic result is from an older build. Room: one line.
library-compat-stale = 古いビルドでの自動チェック結果です。
# Context: Compatibility card, the date a person checked the game. $day is the day of the month, $month its number (1 to 12), $year the year. Room: ~12 characters.
library-compat-date = { $year }年{ $month ->
        [1] 1
        [2] 2
        [3] 3
        [4] 4
        [5] 5
        [6] 6
        [7] 7
        [8] 8
        [9] 9
        [10] 10
        [11] 11
       *[12] 12
    }月{ $day }日

## Game details: ROM hacks, Saves and Cheats tabs.

# Context: Game details, ROM hacks tab, when the games repository lists none. Room: one line.
library-hacks-none = 登録されている ROM ハックはありません。
# Context: Game details, ROM hacks tab, under a hack: it patches the player's exact ROM. Room: ~24 characters.
library-hack-matches = あなたの ROM 用
# Context: Game details, ROM hacks tab, under a hack: it needs a different dump of the game. Room: ~24 characters.
library-hack-other-dump = 別のダンプが必要
# Context: Game details, ROM hacks tab, under a button that starts the game with overlay packs from the Packs folder. Room: ~40 characters.
library-variant-pack = パックフォルダーから
# Context: Game details, ROM hacks tab, under the name of an overlay pack that cannot be applied; $error is one technical sentence in English. Room: two or three lines.
library-variant-refused = 使用できません。{ $error }
# Context: Game details, ROM hacks tab: a fold with the checksums of the original ROM, each pack and the result. Room: ~24 characters.
library-variant-identity = チェックサム
# Context: Game details, ROM hacks tab, checksum list: the ROM before any pack. Room: ~14 characters.
library-variant-base = 元の ROM
# Context: Game details, ROM hacks tab, checksum list: pack number $number, in the order they apply. Room: ~14 characters.
library-variant-link = パック { $number }
# Context: Game details, ROM hacks tab, checksum list: the ROM after every pack. Room: ~14 characters.
library-variant-result = 結果
# Context: Game details, ROM hacks tab: a fold listing packs of the Packs folder that have errors, for any game. Room: ~36 characters.
library-packs-refused = エラーのあるパック
# Context: Game details, ROM hacks tab: a button that opens a file dialog to choose an overlay pack for this game. Room: ~24 characters.
library-pack-add = パックを追加…
# Context: Game details, ROM hacks tab: a button that forgets a pack the player added; the pack's files stay. $name is its name. Room: ~30 characters.
library-pack-remove = { $name } を外す
# Context: Game details, ROM hacks tab, under a pack the player added that lists another game or dump, or is another kind of pack. Room: two lines.
library-pack-unused = このパックは、このバージョンのゲームを変更しません。
# Context: Notice when a pack was chosen whose path has characters the settings file cannot hold. Room: one or two lines.
library-pack-bad-path = このパックを記憶できません。フォルダーまたはファイルの名前を変えて、もう一度追加してください。
# Context: Game details, Saves tab, before the host reports the game's saves. Room: one line.
library-saves-checking = セーブファイルを確認中…
# Context: Game details, Saves tab: the game's battery save. $value is a size or a dash. The three spaces align the value. Room: ~24 characters.
library-saves-ram = セーブ RAM   { $value }
# Context: Game details, Saves tab, label under a save state picture. $number is the slot, from 1. Room: ~8 characters, under a 52 pt picture.
library-saves-slot = スロット { $number }
# Context: Game details, Cheats tab, when the games repository lists none. Room: one line.
library-cheats-none = 登録されているチートはありません。
# Context: Game details, Cheats tab, help: where to turn cheats on. View and Cheats are menu names. Room: one line.
library-cheats-help = チートはプレイ中に「表示」→「チート」で有効にできます。

## Game Boy capability badges.

# Context: Library table, list and details badge for a Game Boy cartridge with Super Game Boy enhancements. Room: ~16 characters.
library-badge-sgb-enhanced = SGB Enhanced
# Context: Library row accessible description appended for an SGB Enhanced cartridge. Read by screen readers only.
library-row-sgb-enhanced = スーパーゲームボーイ対応。

## Media attached to a game (ADR-0066): cartridges in other slots.

# Context: Game details, Details tab: heading over one menu for each further slot of the console. Room: ~24 characters.
library-attached = 接続中のメディア
# Context: Game details, Attached menu: the slot is empty. Room: ~24 characters.
library-attached-nothing = なし
# Context: Game details, Attached menu, last entry: opens a file dialog. Room: ~24 characters.
library-attached-file = ファイルを選択…
# Context: Game details, help under the Attached menus. Room: two lines.
library-attached-help = 変更は次にゲームを起動したときに有効になります。
# Context: Game details, Attached menu: the stored setting of this slot cannot be read. Room: ~24 characters.
library-attached-unknown = 設定を読み取れません
