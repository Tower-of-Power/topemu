# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/errors.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Dialog line when a game file cannot be opened; $detail is the system's error text. Room: a paragraph.
error-open-game = ゲームを開けませんでした。{ $detail }
# Context: Dialog line when the settings file cannot be saved; $detail is the system's error text. Room: a paragraph.
error-save-settings = 設定を保存できませんでした。{ $detail }

## Launch-failure dialog (UX-B3): its title, buttons and notes. The lines
## below come from typed failures and are worded again on every frame, so
## a language switch reaches an open dialog.

# Context: Launch-failure dialog title; $game is the game's title. Room: one line.
error-launch-title = 「{ $game }」を起動できませんでした
# Context: Launch-failure dialog title when the library entry no longer names a game. Room: one line.
error-launch-title-unknown = ゲームを起動できませんでした
# Context: Launch-failure dialog, note under the reason when the disc can be started as Mega CD instead. Room: one line.
error-mega-cd-retry-note = Mega CD として起動すると、このディスクまたはプレイリストのシステムとしても保存されます。
# Context: Launch-failure dialog button: start the refused disc as a Mega CD disc. Room: ~20 characters.
error-action-start-mega-cd = Mega CD として起動
# Context: Launch-failure dialog button: open the game's settings at its cartridge board menu. Room: ~28 characters.
error-action-choose-board = カートリッジ基板を選ぶ…
# Context: Launch-failure dialog button: open the game's settings at its cartridge system menu. Room: ~28 characters.
error-action-choose-system = カートリッジのシステムを選ぶ…
# Context: Launch-failure dialog button: open the BIOS settings page. Room: ~24 characters.
error-action-open-bios = BIOS 設定を開く
# Context: Launch-failure line for one Game Gear of a linked pair; $seat is "Game Gear A" or "Game Gear B", $message the reason (already translated). Room: a paragraph.
error-seat-could-not-start = { $seat } を起動できませんでした。{ $message }

## Why a game did not start: the library, the loader's preparation and the
## desktop's bookkeeping.

# Context: Launch-failure reason: the library entry has no file any more. Room: a paragraph.
error-not-in-library = このゲームはもうライブラリにありません。「ライブラリを更新」を選んでから、もう一度開いてください。
# Context: Launch-failure reason: the background loader could not be started. Room: a paragraph.
error-queue-failed = { -product-name } はこのゲームの読み込みを開始できませんでした。もう一度開いてください。繰り返し起きる場合は { -product-name } を再起動してください。
# Context: Launch-failure reason: the background loader crashed. Room: a paragraph.
error-worker-stopped = このファイルを読み込めませんでした。読み取り中に { -product-name } で内部エラーが発生しました。診断ログを添えて報告してください。
# Context: Launch-failure reason: a step before the start failed. $step selects it; $path is the disc description file for attach-disc. Room: a paragraph.
error-launch-setup = { -product-name } は{ $step ->
        [mega-cd-system] Mega CD をこのディスクのシステムとして保存
        [mega-cd-pairing] Mega CD の組み合わせを保存
        [attach-disc] { $path } の接続
        [megasd-firmware] このゲームの MegaSD ファームウェア設定の適用
       *[mdplus-pack] MD+ パックの選択を保存
    }できなかったため、ゲームを起動しませんでした。ゲームのファイルが読み取れること、{ -product-name } の設定フォルダーに書き込めることを確認して、もう一度お試しください。
# Context: Launch-failure reason: settings changed during loading. Room: a paragraph.
error-settings-changed = このゲームの読み込み中に設定が変更されたため、起動しませんでした。新しい設定で起動するには、もう一度開いてください。
# Context: Launch-failure reason: a data folder moved during loading. Room: a paragraph.
error-data-folders-changed = このゲームの読み込み中にデータフォルダーが変更されたため、起動しませんでした。もう一度開いてください。
# Context: Launch-failure reason when nothing more specific is known. Room: a paragraph.
error-could-not-start = { -product-name } はこのゲームを起動できませんでした。
# Context: Launch-failure reason: the running game's save could not be written, so the new file was not opened; $folder is the save folder. Room: a paragraph.
error-save-kept = 実行中のゲームの進行状況を保存できなかったため、そのゲームは実行を続けており、このファイルは開いていません。このフォルダーに書き込めることを確認してから、ファイルをもう一度開いてください: { $folder }

## The file itself.

# Context: Launch-failure reason: the file is gone (the dialog offers Locate file… and Remove from library). Room: a paragraph.
error-file-missing = ファイルが見つかりません。移動または名前の変更が行われた可能性があります。
# Context: Launch-failure reason: the system refuses to let the app read the file. Room: a paragraph.
error-permission-denied = { -product-name } にはこのファイルを読み取る権限がありません。ファイルのアクセス権を確認してください。
# Context: Launch-failure reason: a folder was opened as a game. Room: a paragraph.
error-folder = これはフォルダーです。「設定 → ゲームリスト」でライブラリに追加してください。
# Context: Launch-failure reason: any other read failure. Room: a paragraph.
error-unreadable = ファイルを読み取れませんでした。
# Context: Launch-failure reason: the file has no bytes. Room: a paragraph.
error-empty-file = ファイルが空です。コピーが完了していない可能性があります。もう一度コピーしてください。
# Context: Launch-failure reason: the file is not a Mega Drive cartridge. Room: a paragraph.
error-not-cartridge = このファイルは Mega Drive のカートリッジではありません。
# Context: Launch-failure reason: the file is a console's firmware (BIOS), not a game. Room: a paragraph.
error-firmware-file = このファイルはゲーム機のファームウェアです。
# Context: Launch-failure reason: an archive; $format is its format's name, such as ZIP or 7z. Room: a paragraph.
error-archive = これは { $format } アーカイブです。{ -product-name } はこの形式を開けません。中のカートリッジを展開してから、そのファイルを開いてください。
# Context: Launch-failure reason: a Mega CD disc opened alone. Room: a paragraph.
error-mega-cd-disc = これは Mega CD のディスクです。Mega CD 単体での起動には対応していません。サウンドトラックを使うには、組み合わせるカートリッジを開いてください。
# Context: Launch-failure reason: a disc description file; $format is its type, such as cue or CHD. Room: a paragraph.
error-disc-file = これはディスクファイル（{ $format }）です。Mega CD 単体での起動には対応していません。サウンドトラックを使うには、組み合わせるカートリッジを開いてください。
# Context: Launch-failure reason: a 32X cartridge opened as a Mega Drive one. Room: a paragraph.
error-needs-32x = このカートリッジには 32X アダプターが必要です。カートリッジのシステムを自動検出にしてください。
# Context: Launch-failure reason: another console's image; $system is that console's name. Room: a paragraph.
error-other-system = これは { $system } のイメージです。このビルドで動くのは Mega Drive、32X、Master System、Game Gear、SG-1000、SC-3000 のカートリッジです。
# Context: Launch-failure reason: the cartridge fits two systems; $first and $second are their names. Room: a paragraph.
error-ambiguous-family = このカートリッジは { $first } 用か { $second } 用か判別できません。カートリッジのシステムを選んでから、もう一度開いてください。
# Context: Launch-failure reason: no system recognises the cartridge. Room: a paragraph.
error-unidentified = { -product-name } はこのカートリッジを識別できませんでした。対応するシステムがわかる場合は、カートリッジのシステムを選んでもう一度開いてください。
# Context: Launch-failure reason: the battery save file is the wrong size; $path is that file. Room: a paragraph.
error-battery-size = バッテリーセーブがこのカートリッジに合いません。{ $path } を別の場所に移すと、セーブなしで起動できます。
# Context: Launch-failure reason: the game's save file is the wrong size; $path is that file. Button: error-action-start-without. Room: a paragraph.
error-unfit-save = セーブファイル { $path } のサイズがこのゲームに合わないため、ゲームを起動しませんでした。このファイルなしで起動すると、ゲームはセーブがない状態で始まり、ファイルは元のまま残ります。
# Context: Launch-failure reason: the SVP internal ROM file chosen cannot be used; $path is that file. Room: a paragraph.
error-svp-irom-file = { $path } にある 2,048 バイトの SVP 内蔵 ROM を使用できませんでした。「設定 → BIOS」でファイルを選んでください。

## The cartridge loader's refusals. $feature names what the header leaves
## open: serial-eeprom, extended-mapper, known-unresolved or another board.

# Context: Launch-failure reason: a ROM too large for the widest supported mapper. Room: a paragraph.
error-board-wide-ssf-capacity = この ROM は Wide SSF 互換マッパーの容量 128 MiB を超えています。
# Context: Launch-failure reason: a ROM larger than any board this build has. Room: a paragraph.
error-board-large-image = このカートリッジは標準のマッパーを超える 32 MiB 以上の ROM を使用しています。このビルドには対応するカートリッジ基板がないため、このゲームを起動できません。これほど大きなイメージは、通常フラッシュカートリッジ独自のマッパー向けに作られています。そのマッパーを追加できるよう、ファイルを報告してください。
# Context: Launch-failure reason: the cartridge needs a board this build lacks; $feature selects what it uses. Room: a paragraph.
error-board-unsupported = このカートリッジは{ $feature ->
        [serial-eeprom] シリアル EEPROM のセーブチップ（T-5740 基板）
        [extended-mapper] 拡張バンク切り替えマッパー（SSF）
        [large-image] 標準のマッパーを超える 32 MiB 以上の ROM
        [wide-ssf] 128 MiB を超える ROM
       *[known-unresolved] 既知の未解決の基板
    }を使用しています。このビルドには対応するカートリッジ基板がないため、このゲームを起動できません。
# Context: Launch-failure reason: the player must choose a board in the game's settings (a button opens them); $feature selects what the cartridge uses. Room: a paragraph.
error-board-needs-profile = このカートリッジは{ $feature ->
        [serial-eeprom] シリアル EEPROM のセーブチップ（T-5740 基板）
        [large-image] 標準のマッパーを超える 32 MiB 以上の ROM
        [wide-ssf] 128 MiB を超える ROM
        [known-unresolved] 既知の未解決の基板
       *[extended-mapper] 拡張バンク切り替えマッパー（SSF）
    }を使用していますが、ヘッダーに十分な記述がないため、ローダーには基板プロファイルが必要です。このゲームの設定でカートリッジ基板を選んでください。
# Context: Launch-failure reason: Virtua Racing's SVP internal ROM is needed. Room: a paragraph.
error-svp-irom = 現在の設定では、このカートリッジに 2,048 バイトの SVP 内蔵 ROM が必要です。「設定 → BIOS」でファイルを選んでください。
# Context: Launch-failure reason: a damaged SMD or MDX copier image. Room: a paragraph.
error-image-container = このファイルはコピー機イメージ（SMD または MDX）のようですが、内容が壊れています。ゲームの別のコピーをお試しください。
# Context: Launch-failure reason: one part of a split copier image. Room: a paragraph.
error-image-part-chain = これは分割されたコピー機イメージの一部です。このビルドは 1 つのファイルからしかゲームを開けないため、分割イメージは起動できません。1 ファイルにまとまったゲームのコピーを使ってください。
# Context: Launch-failure reason: out of memory. Room: a paragraph.
error-image-allocation = このファイルを読み込むためのメモリが足りませんでした。
# Context: Launch-failure reason: the saved game does not fit the cartridge's save memory; $path is the save file. Room: a paragraph.
error-save-length = このカートリッジのセーブデータがセーブメモリに収まらないため、ゲームを起動しませんでした。セーブなしで起動するには、このファイルを別の場所に移してください: { $path }
# Context: Message when the game's own saves stop reaching their file, because the player loaded a state with other save data. Room: a paragraph.
save-detached-loaded = ロードしたステートのセーブデータが異なるため、ゲーム内のセーブはセーブファイルに書き込まれなくなりました。ファイルにはロード前のセーブが残ります。今のセーブをファイルに書き込むには、「ゲーム」メニューの「このセーブを残す」を選んでください。ファイルの内容に戻すには、ゲームを起動し直してください。
# Context: Message when the game's own saves stop reaching their file, because another running game has the save file open. Room: a paragraph.
save-detached-locked = 実行中の別のゲームがこのセーブファイルを使っているため、ゲーム内のセーブはファイルに書き込まれなくなりました。新しい進行状況を残すにはステートをセーブしてください。ファイルを使うには、別のゲームを閉じてからこのゲームを起動し直してください。
# Context: Message when the game's own saves stop reaching their file, because another program changed the save file during the game. Room: a paragraph.
save-detached-replaced = 別のプログラムがセーブファイルを変更したため、ゲーム内のセーブはファイルに書き込まれなくなりました。今のセーブをファイルに書き込むには、「ゲーム」メニューの「このセーブを残す」を選んでください。変更後のファイルを使うには、ゲームを起動し直してください。
# Context: Message when the game's own saves stop reaching their file, because the game started without a save file of the wrong size or format. Room: a paragraph.
save-detached-unfit = セーブファイルのサイズまたは形式がこのゲームに合わないため、ファイルは元のまま残り、ゲーム内のセーブは書き込まれません。今のセーブをファイルに書き込むには、「ゲーム」メニューの「このセーブを残す」を選んでください。元のファイルのコピーは保存されます。
# Context: Message after the player chose “Keep these saves” (shell-menu-keep-saves). Room: one line.
save-keep-done = ゲームのセーブは再びファイルに書き込まれます
# Context: Message: “Keep these saves” (shell-menu-keep-saves) was not possible, for example while a movie plays. Room: a paragraph.
save-keep-refused = このセーブをファイルに残せませんでした。新しい進行状況を残すにはステートをセーブしてください。
# Context: Launch-failure reason: the chosen board is too small; $bytes and $capacity are byte counts written as plain digits. Room: a paragraph.
error-image-too-large = このカートリッジは { $bytes } バイトですが、選択した基板は { $capacity } バイトまでしか扱えません。このゲームの設定でより大きな基板を選んでください。
# Context: Launch-failure reason: the chosen board needs a header that declares SRAM. The quoted text is the board's name in the board menu. Room: a paragraph.
error-board-mismatch = カートリッジ基板がこのカートリッジに合いません。"SRAM at the header's range" には SRAM を宣言したヘッダーが必要です。このゲームの設定で別の基板を選んでください。
# Context: Launch-failure reason: the console profile has no cartridge slot. Room: a paragraph.
error-no-native-interface = このゲーム機プロファイルには Mega Drive のネイティブなカートリッジインターフェースがありません。
# Context: Launch-failure reason: the XBAND modem image is not the USA one. Room: a paragraph.
error-xband-modem-image = モデムイメージは XBAND（USA）でなければなりません。
# Context: Launch-failure reason: the game paired with XBAND uses an unsupported board. Room: a paragraph.
error-xband-game-board = XBAND に装着するゲームは、対応する Mega Drive のリニア基板を使う必要があります。
# Context: Launch-failure reason: the emulated console could not be built from the settings. Room: a paragraph.
error-machine-setup = 現在の設定ではゲーム機を準備できませんでした。「設定 → 本体」と「入力」を確認するか、既定値に戻してください。

## 32X CD firmware. $slot is a BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: a 32X CD firmware file is missing; $slot names it. Room: a paragraph.
error-x32cd-firmware-missing = 「設定 → BIOS」で { $slot } を選んでください。
# Context: Launch-failure reason: the chosen 32X CD firmware file is unusable; $slot names it. Room: a paragraph.
error-x32cd-firmware-invalid = 32X CD で選択した { $slot } を使用できませんでした。「設定 → BIOS」でファイルを確認してください。
# Context: Launch-failure reason: a Japanese console board at 50 Hz has no Mega CD. Names the options Region and Console board and its choice Match the region. Room: a paragraph.
error-x32cd-unsupported-board = 50 Hz の日本の基板には Mega CD がないため、32X CD を開始できません。「設定 → 一般」で別のリージョンを選ぶか、「本体の基板」を「リージョンに合わせる」にしてください。
# Context: Launch-failure reason: the Mega CD BIOS is for another region. $actual is the BIOS's region and $expected the console's: japan, usa or europe. Room: a paragraph.
error-x32cd-region-mismatch = Mega CD の BIOS は{ $actual ->
        [japan] 日本
        [usa] 北米
       *[europe] 欧州
    }用です。「設定 → BIOS」で{ $expected ->
        [japan] 日本
        [usa] 北米
       *[europe] 欧州
    }用の BIOS を選んでください。

## Game Boy / Game Boy Color firmware.

# Context: Launch-failure reason: Official boot ROM mode is selected, and the official boot ROM for $role was not found. $fallback is open or handover. Room: a paragraph.
error-gb-firmware-missing = { $fallback ->
        [open] { $role }が見つかりません。設定 → BIOS で公式イメージを追加するか、ブート ROM を自動にしてオープンブート ROM で起動してください。
       *[handover] { $role }が見つかりません。設定 → BIOS で公式イメージを追加するか、ブート ROM を自動にしてダンプなしで起動してください。
    }
# Context: Launch-failure reason: chosen Game Boy boot ROM has the wrong byte count; $role names it, $expected and $found are plain numbers. Room: a paragraph.
error-gb-firmware-wrong-length = { $role }に選ばれたファイルは { $found } バイトですが、{ $expected } バイトが必要です。設定 → BIOS で正しいイメージを選んでください。
# Context: Launch-failure reason: chosen Game Boy boot ROM SHA-1 is not in the catalogue; $role names it. Room: a paragraph.
error-gb-firmware-unknown = { $role }に選ばれたファイルは既知の SHA-1 と一致しません。設定 → BIOS で検証済みイメージを選んでください。
# Context: Launch-failure reason: chosen file belongs to another Game Boy boot ROM role; $role is expected, $found is actual. Room: a paragraph.
error-gb-firmware-wrong-role = このファイルは{ $found }であり、{ $role }ではありません。設定 → BIOS で対応するイメージを選んでください。
# Context: Launch-failure reason: user chose Official boot ROM mode, but the selected file is the project open boot ROM; $role names it. Room: a paragraph.
error-gb-firmware-open-not-official = { $role }に選ばれたファイルはオープンブート ROM ですが、公式モードが有効です。設定 → BIOS で公式イメージを選ぶか、自動に切り替えてください。
# Context: Launch-failure reason: chosen Game Boy boot ROM file could not be read; $role names it, $detail is the OS error. Room: a paragraph.
error-gb-firmware-unreadable = { -product-name }は{ $role }を読み込めませんでした。設定 → BIOS のファイルを確認してください。{ $detail }

## Atari Lynx boot ROM firmware.

# Context: Launch-failure reason: stock Atari Lynx cartridge opened without a verified 512-byte boot ROM; $slot names it. Room: a paragraph.
error-lynx-firmware-missing = { $slot } が見つかりませんでした。設定 → BIOS で検証済み 512 バイトイメージを選択してください。
# Context: Launch-failure reason: chosen Atari Lynx boot ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-lynx-firmware-wrong-length = { $slot } に選択されたファイルは { $found } バイトですが、{ $expected } バイトが必要です。設定 → BIOS で正しいイメージを選択してください。
# Context: Launch-failure reason: chosen Atari Lynx boot ROM SHA-1 is not in the catalogue; $slot names it. Room: a paragraph.
error-lynx-firmware-unknown = { $slot } に選択されたファイルは既知の SHA-1 ダイジェストと一致しません。設定 → BIOS で検証済みイメージを選択してください。
# Context: Launch-failure reason: chosen Atari Lynx boot ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-lynx-firmware-unreadable = { -product-name } は { $slot } を読み込めませんでした。設定 → BIOS でファイルを確認してください。{ $detail }

## Famicom Disk System BIOS firmware. $slot is the BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: Famicom Disk System disk opened without a verified 8,192-byte BIOS ROM; $slot names it. Room: a paragraph.
error-fds-firmware-missing = { $slot } が見つかりませんでした。設定 → BIOS で検証済み 8,192 バイトイメージを選択してください。
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-fds-firmware-wrong-size = { $slot } に選択されたファイルは { $found } バイトですが、{ $expected } バイトが必要です。設定 → BIOS で正しいイメージを選択してください。
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM SHA-256 is not verified; $slot names it. Room: a paragraph.
error-fds-firmware-unverified = { $slot } に選択されたファイルは検証済みの SHA-256 ダイジェストと一致しません。設定 → BIOS で検証済みイメージを選択してください。
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-fds-firmware-unreadable = { -product-name } は { $slot } を読み込めませんでした。設定 → BIOS でファイルを確認してください。{ $detail }

## Hosted libretro cores (E3.8-2).

# Context: Error dialog when a hosted libretro core binary could not be loaded; $detail is the technical error text. Room: a paragraph.
error-libretro-load-core = { -product-name } は libretro コアを読み込めませんでした。{ $detail }
# Context: Error dialog when a hosted libretro core rejected a ROM file; $detail is the technical error text. Room: a paragraph.
error-libretro-load-game = libretro コアはこのファイルを読み込めませんでした。{ $detail }
# Context: Error dialog when no installed libretro core supports a file's extension; $extension is without leading dot. Room: a paragraph.
error-libretro-no-core = .{ $extension } ファイルに対応する libretro コアがありません。設定 → Libretro コアから追加してください。
# Context: Error dialog when a hosted libretro core fails ABI or capability checks; $detail is the technical error text. Room: a paragraph.
error-libretro-core-incompatible = この libretro コアは { -product-name } と互換性がありません。{ $detail }

## Atari 7800 launch and run failures.

# Context: Launch-failure reason: an Atari 7800 game opened without the console BIOS of its TV standard; $slot names it. Room: a paragraph.
error-a7800-bios-missing = { $slot } が見つかりません。設定 → BIOS で選んでください。
# Context: Launch-failure reason: the file chosen for an Atari 7800 firmware slot is not that image; $slot names it. Room: a paragraph.
error-a7800-bios-wrong = { $slot } に選んだファイルは必要なイメージではありません。設定 → BIOS で確認済みのものを選んでください。
# Context: Launch-failure reason: several files could be an Atari 7800 BIOS; $slot names the slot. Room: a paragraph.
error-a7800-bios-ambiguous = BIOS フォルダーに { $slot } の候補が複数あります。設定 → BIOS で選んでください。
# Context: Launch-failure reason: the High Score Cartridge is plugged in and its ROM is missing; $slot names the ROM. Room: a paragraph.
error-a7800-hsc-missing = { $slot } が見つかりません。設定 → BIOS で選ぶか、設定で High Score Cartridge をオフにしてください。
# Context: Launch-failure reason: the file opened as an Atari 7800 game is a BIOS or High Score Cartridge ROM. Room: a paragraph.
error-a7800-firmware-image = このファイルは本体の BIOS か High Score Cartridge の ROM で、ゲームではありません。
# Context: Launch-failure reason: an Atari 7800 cartridge header is damaged or names unknown hardware. Room: a paragraph.
error-a7800-header = カートリッジのヘッダーが壊れているか、{ -product-name } が知らないハードウェアを指定しています。
# Context: Launch-failure reason: an Atari 7800 cartridge uses hardware that is not emulated yet. Room: a paragraph.
error-a7800-unsupported = このカートリッジは { -product-name } がまだ対応していないハードウェアを使っています。
# Context: Launch-failure reason: an Atari 7800 file has a size no supported cartridge board can hold. Room: a paragraph.
error-a7800-no-layout = このサイズのファイルに合う対応カートリッジ基板はありません。
# Context: Launch-failure reason: an Atari 7800 file's header and the cartridge database name different boards. Room: a paragraph.
error-a7800-conflict = ファイルのヘッダーとカートリッジデータベースで基板が一致しません。ゲーム設定のカートリッジ欄で選んでください。
# Context: Error shown when the Atari 7800's own BIOS rejects the cartridge and locks Atari 2600 mode. Room: a paragraph.
error-a7800-signature-refused = 本体の BIOS がこのカートリッジを拒否して Atari 2600 モードに切り替えたため、ゲームは動きません。ファイルが壊れているか、署名がない可能性があります。署名を確認するのは NTSC の BIOS だけです。
# Context: Error shown when a running Atari 7800 game switches the console to Atari 2600 video. Room: a paragraph.
error-a7800-2600-video = ゲームが本体を Atari 2600 の映像に切り替えたため、Atari 7800 のゲームとして続行できません。
# Context: Message when foreign code changed the floating-point mode and the session refused to go on. Room: a paragraph.
error-float-mode = ほかのプログラムまたはドライバーがこのアプリの計算方法を変更したため、問題が起きる前にゲームを停止しました。巻き戻すか、ステートをロードしてください。再び発生する場合は { -product-name } を再起動してください。

## PC Engine CD.

# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-japan-only = このCD構成は日本版PCエンジン専用です。本体を「PC Engine」か「自動」にしてください。
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-super-japan-only = Super CD-ROM²は日本版PCエンジン専用です。TurboGrafx-16ではCDドライブを「Duo」か「TurboGrafx-CD」にしてください。
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-lt-japan-only = PC Engine LTは日本版の本体です。本体を「PC Engine」か「自動」にしてください。
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-duo-supergrafx = SuperGrafxのハードウェアを持つDuoはありません。別のCDドライブか本体を選んでください。
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-duo-needs-super-cd = Arcade Card DuoにはSuper CD-ROM²かDuoが必要です。CDドライブを変更するか、Arcade Card Proを使ってください。
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-turbografx = Games ExpressのカードはTurboGrafx-CDでは動きません。Super CD-ROM²かDuoを使ってください。
# Context: Launch-failure reason: the needed PC Engine CD boot card has no file; $card names it. Room: a paragraph.
pce-cd-card-missing = BIOSファイルに { $card } がありません。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the chosen boot card file cannot be used; $card names the card, $reason says what is wrong. Room: a paragraph.
pce-cd-card-invalid = { $card } に指定したファイルは使えません。{ $reason }
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-slot-occupied = Arcade Cardが使うカードスロットは、すでに使われています。
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-start-failed = この構成ではPCエンジンのCDを起動できませんでした。
# Context: Launch-failure reason: a Games Express card was chosen for a disc of another publisher. Room: a paragraph.
pce-cd-gex-other-disc = このディスクはGames Expressのディスクではありません。CDのシステムカードを「自動」にしてください。
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-conflicting-disc = このディスクにはGames Expressと公式の両方の起動データがあるため、Games Expressのカードは選べません。
# Context: Note in the hardware summary of a started PC Engine CD when the Tennokoe 2 setting is ignored. Room: one line.
pce-cd-tennokoe-unplugged = CDユニットが端子を使うため、天の声2は外されています。
# Context: Short notice after a PC Engine save memory was written to a file.
pce-save-exported = セーブメモリを書き出しました
# Context: Short notice after a PC Engine save memory was replaced by a file.
pce-save-imported = セーブメモリを読み込みました
# Context: Error when a PC Engine save memory cannot take an imported file. Room: a paragraph.
pce-save-import-refused = セーブメモリは置き換えられませんでした。ステートをロードした後や、別のプログラムがセーブファイルを変更した場合は、先にゲームを起動し直してください。
# Context: Error when a save memory import is refused because Hardcore or integrity mode is on.
pce-save-import-integrity = ハードコアモードではセーブメモリを読み込めません。
# Context: Error when a save memory is exported over the file the running game writes.
pce-save-export-live = そのファイルは実行中のゲームの保存先です。別の名前かフォルダーを選んでください。
# Context: Error when an imported save file has the wrong length; $expected and $actual are byte counts.
pce-save-wrong-size = ファイルは { $actual } バイトですが、このセーブメモリは { $expected } バイトです。
# Context: Short notice after card strips were sent to the e-Reader; $count is the number of strips.
ereader-card-queued = { $count ->
   *[other] ドットコード { $count } 本を用意しました。e-Reader で順にスキャンしてください。
    }
# Context: Error when the chosen file is not an e-Reader card image.
ereader-card-invalid = 使用できるカードファイルではありません。
# Context: Error when the running session does not accept a card.
ereader-card-refused = カードは読み込まれませんでした。ハードコアモード中やムービー再生中はカードを読み込めません。
# Context: Error when the e-Reader has no room for more card strips.
ereader-card-queue-full = e-Reader の待ち行列がいっぱいです。先にいくつかスキャンしてください。

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Launch-failure reason: an Atari 5200 game needs the console's BIOS and none was found; $slot names it. Room: a paragraph.
error-a5200-bios-missing = { $slot } が見つかりません。「設定」→「BIOS」でお持ちのファイルを選んでください。
# Context: Launch-failure reason: the chosen Atari 5200 BIOS file cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-a5200-bios-unusable = { -product-name } は { $slot } を使えませんでした。「設定」→「BIOS」でファイルを確認してください。{ $detail }
# Context: Launch-failure reason: an incomplete Atari 5200 .car file. Room: a paragraph.
error-a5200-cart-truncated = このファイルは不完全です。ゲームの完全なコピーを用意してください。
# Context: Launch-failure reason: the cartridge type saved for this game does not match the file. Auto is the menu choice. Room: a paragraph.
error-a5200-cart-wrong-choice = このゲームに選んだカートリッジの種類はファイルに合いません。ゲームの設定で「カートリッジの種類」を「自動」にしてください。
# Context: Launch-failure reason: the file is not the size of any Atari 5200 cartridge; $bytes is the size in bytes as plain digits. Room: a paragraph.
error-a5200-cart-size = このファイルは { $bytes } バイトで、Atari 5200 のカートリッジの大きさではありません。
# Context: Cartridge page status: the file fits two kinds of cartridge and none is chosen yet. Room: a paragraph.
error-a5200-cart-ambiguous = このファイルは 2 種類のカートリッジに当てはまります。ゲームの設定でカートリッジの種類を選んでください。

## Game Boy Advance BIOS failures.

# Context: Launch failure: the Game Boy Advance BIOS dump was asked for but not found; $slot is the BIOS slot name. Room: two lines.
error-gba-bios-missing = { $slot } が見つかりませんでした。設定 → BIOS で 16 KiB のダンプを選ぶか、BIOS を自動またはオープン BIOS にしてください。
# Context: Launch failure: the BIOS file has the wrong size; $slot is the slot name, $found and $expected are byte counts. Room: two lines.
error-gba-bios-wrong-length = { $slot } に選択されたファイルは { $found } バイトですが、{ $expected } バイトが必要です。設定 → BIOS で正しいイメージを選択してください。
# Context: Launch failure: the BIOS file is not a known dump; $slot is the slot name. Room: two lines.
error-gba-bios-unknown = { $slot } に選択されたファイルは既知の SHA-1 ダイジェストと一致しません。設定 → BIOS で検証済みイメージを選択してください。
# Context: Launch failure: the BIOS file could not be read; $slot is the slot name, $detail the system's error text. Room: two lines.
error-gba-bios-unreadable = { -product-name } は { $slot } を読み込めませんでした。設定 → BIOS でファイルを確認してください。{ $detail }
# Context: Under a GBA cheat in the cheats panel: how many code lines it has.
cheats-gba-lines = { $count ->
   *[other] { $count } 行
    }
# Context: Under a GBA cheat: a line of its code list that does nothing; $note is English text from the decoder.
cheats-gba-note = { $line } 行目: { $note }
# Context: Error when a GBA cheat list cannot be installed; $reason completes the sentence.
cheats-gba-refused = コードは適用されませんでした: { $reason }
# Context: Reason completing cheats-gba-refused.
cheats-gba-too-many = 有効なコードが多すぎます。
# Context: Reason completing cheats-gba-refused.
cheats-gba-session = 現在のセッションはチートを受け付けません (ハードコアモードまたはムービー)。

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Launch-failure reason: no Jaguar boot ROM. Room: a paragraph.
jaguar-need-boot = Jaguar のブートROMが見つかりません。設定 → BIOS で選んでください。
# Context: Launch-failure reason: the chosen boot ROM file does not match the Boot ROM setting. Room: a paragraph.
jaguar-wrong-boot = 設定 → BIOS で Jaguar のブートROMに選んだファイルが「ブートROM」の設定と一致しません。一致する検証済みのイメージを選ぶか、「フォルダーを使う」を押して自動で探してください。
# Context: Launch-failure reason: no Jaguar DSP wave table ROM. Room: a paragraph.
jaguar-need-wave = Jaguar の DSP 波形ROMが見つかりません。設定 → BIOS で選んでください。
# Context: Launch-failure reason: the chosen DSP wave ROM file is another image. Room: a paragraph.
jaguar-wrong-wave = Jaguar の DSP 波形ROMに選んだファイルは、必要なイメージではありません。設定 → BIOS で検証済みのものを選んでください。
# Context: Launch-failure reason: no Jaguar CD BIOS. Room: a paragraph.
jaguar-need-cd-bios = Jaguar CD の BIOS が見つかりません。設定 → BIOS で選んでください。
# Context: Launch-failure reason: the chosen Jaguar CD BIOS file does not match the CD BIOS setting. Room: a paragraph.
jaguar-wrong-cd-bios = Jaguar CD の BIOS に選んだファイルが「CD BIOS」の設定と一致しません。設定 → BIOS で検証済みのイメージを選んでください。
# Context: Launch-failure reason: a developer boot ROM was combined with the retail CD BIOS. Room: a paragraph.
jaguar-need-developer-bios = 選んだブートROMには開発用 CD BIOS が必要です。このゲームの設定で「CD BIOS」を「開発用」にするか、別のブートROMを選んでください。
# Context: Status line naming the running console: console name, TV standard, boot ROM. Room: one line.
jaguar-board-full = { $console } · { $region } · { $boot }
# Context: Launch-failure reason and settings line: the file is not a Jaguar cartridge image. Room: a paragraph.
jaguar-cartridge-invalid = このファイルは Jaguar のカートリッジイメージとして使えません。
# Context: Game settings, cartridge line; $size is a whole number of megabytes. Room: ~32 characters.
jaguar-cartridge-size = { $size } MB カートリッジ
# Context: Error when a file is chosen for a Jaguar BIOS slot it does not fit; $role is the slot name. Room: a paragraph.
jaguar-bios-invalid = このファイルは { $role } として使えません。
# Context: Launch-failure reason: a firmware file could not be read; $role is the slot name. Room: a paragraph.
jaguar-bios-unreadable = { -product-name } は { $role } を読み込めませんでした。設定 → BIOS でファイルを確認してください。
# Context: Error: the chosen path is a folder or a device, not a file. Room: a paragraph.
jaguar-bios-not-a-file = 選んだパスはファイルではありません。
# Context: BIOS settings row, description of the console boot ROM. Room: one line.
jaguar-bios-boot-detail = 本体のブートROM(128 KiB):Series K、Model M、または Stubulator。「ブートROM」が「自動」で、ファイルが選ばれておらず見つからない場合、Hardcore モード以外では、カートリッジは TopEmu のブートROMで起動します。
# Context: BIOS settings row, description of the DSP wave table ROM. Room: one line.
jaguar-bios-wave-detail = DSP の波形テーブルROM(4 KiB)。すべての Jaguar ゲームの起動に必要です。
# Context: BIOS settings row, description of the retail Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-detail = 市販版 CD ユニットの BIOS(256 KiB)。Jaguar CD のゲームに必要です。
# Context: BIOS settings row, description of the developer Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-developer-detail = 開発用 CD ユニットの BIOS(256 KiB)。「CD BIOS」が「開発用」のときに使います。
# Context: BIOS settings row, description of the Memory Track cartridge image. Room: one line.
jaguar-bios-memory-track-detail = セーブ用カートリッジ Memory Track のプログラム。任意で、Jaguar CD が使います。
# Context: BIOS settings row status: an optional file that was not chosen. Room: ~28 characters.
jaguar-bios-optional = 任意 · 未選択
# Context: BIOS settings row status: a required file that was not found. Room: ~28 characters.
jaguar-bios-not-found = 見つかりません
# Context: Launch-failure reason: the disc image lost its session layout. Room: a paragraph.
jaguar-disc-flattened = このディスクイメージには Jaguar CD の2つのセッションが残っていないため、起動できません。フラット化された CHD で起こります。元の CUE/BIN ダンプを使ってください。
# Context: Launch-failure reason: the session layout of the disc image is ambiguous. Room: a paragraph.
jaguar-disc-ambiguous = このディスクイメージのセッション構成は複数の解釈ができます。セッションが記録された CUE/BIN ダンプを使ってください。
# Context: Launch-failure reason: the session layout of the disc image contradicts its tracks. Room: a paragraph.
jaguar-disc-contradictory = このディスクイメージのセッション構成はトラックと矛盾しています。検証済みのダンプを使ってください。
# Context: Appended to the launch failure of a disc that looks like a plain audio CD. Room: a paragraph.
jaguar-disc-flattened-hint = Jaguar CD のゲームの場合は、イメージからセッション構成が失われています(フラット化された CHD)。CUE/BIN ダンプを使ってください。
# Context: System name in launch messages, saved games and the library. A product name.
jaguar-console = Jaguar
# Context: System name for a Jaguar with the CD unit. A product name.
jaguar-cd-console = Jaguar CD
# Context: Name of the console's own controller in the controller settings.
jaguar-standard-pad = Jaguar コントローラー
# Context: Jaguar controller port device list: nothing is plugged in. Room: one line.
jaguar-port-empty = 未接続
# Context: Jaguar controller port device list: four-player adapter. Room: one line.
jaguar-team-tap = Team Tap
# Context: Jaguar controller port device list: spinner controller. Room: one line.
jaguar-rotary = ロータリーコントローラー
# Context: Jaguar controller port device list: spinner controller that games can detect. Room: one line.
jaguar-rotary-identified = ロータリーコントローラー(識別可能)
# Context: Jaguar controller port device list: Atari ST computer mouse with its adapter. Room: one line.
jaguar-mouse-st = Atari ST マウス
# Context: Jaguar controller port device list: Amiga computer mouse with its adapter. Room: one line.
jaguar-mouse-amiga = Amiga マウス
# Context: Jaguar controller port device list: Amiga computer mouse plugged into an Atari ST mouse adapter. Room: one line.
jaguar-mouse-amiga-st-adapter = ST アダプター経由の Amiga マウス
# Context: Command-line usage printed when the Jaguar options are wrong. Keep every option name as it is.
-jaguar-launch-options = topemu --jaguar --console ファイル --wave ファイル [--cart ファイル] [--boot k|m|stub93|stub94|open|topemu] [--cd ファイル] [--cd-eeprom ファイル] [--memory-track atmel|amd] [--cd-boot retail|developer] [--region ntsc|pal] [--cd-speed native|1x|2x] [--clock-scale 1/1|5/4] [--idle-loop-skip off|on] [--sideload ファイル --sideload-ready 0xPC]
# Context: Jaguar cartridge and CD command-line help. Keep the profile keys literal. The exact-only form is for builds without Fastest.
jaguar-launch-usage = { -jaguar-launch-options } [--execution-profile exact|fast]
    .exact-only = { -jaguar-launch-options } [--execution-profile exact]
# Context: Launch error. $role is the file's purpose, $path its location and $error the system's reason.
jaguar-launch-read = { $path } から { $role } を読み込めませんでした。{ $error }
# Context: Launch error when the chosen console and expansion ROMs do not belong together. All three values are names.
jaguar-firmware-pairing = { $profile } では、本体ファームウェア { $console } と拡張の選択 { $expansion } を組み合わせられません。
# Context: First sentence of the two firmware errors below. $role is the ROM's purpose, $image its name, $length its size.
jaguar-firmware-expected = { $profile } には { $role }({ $image }、{ $length } バイト)が必要です
# Context: Launch error when a required ROM was not chosen. $expected is the sentence above.
jaguar-firmware-missing = { $expected }。イメージが指定されていません。
# Context: Launch error when a ROM file is not the expected one. $expected is the sentence above, $hash a SHA-1.
jaguar-firmware-mismatch = { $expected }。指定されたイメージは { $length } バイト、SHA-1 は { $hash } です。
# Context: Launch error for every other reason. $error is a technical text in English.
jaguar-start-failed = Jaguar を起動できませんでした。{ $error }
# Context: Launch error when the CD unit's EEPROM file has the wrong size.
jaguar-cd-eeprom-size = Jaguar CD の EEPROM イメージはちょうど 128 バイトである必要があります。
# Context: Launch error for a fixed CD speed. Names the option CD data speed and its value Guest-controlled.
jaguar-cd-speed-unqualified = CD の固定速度には、検証済みの Jaguar CD ファームウェアが必要です。続けるには「CD データ速度」を「ゲーム制御」にしてください。
# Context: Message when a saved state does not fit the running game, on any system without its own message. $slot is the slot number. Room: a sentence.
state-machine-mismatch = スロット{ $slot }は、現在動作中のこのゲームでは使えません。別のバージョンのゲーム、別のマシン設定、または以前のバージョンの TopEmu で保存されています。
# Context: Message when a saved state belongs to another machine setup. $slot is the slot number.
jaguar-state-machine-mismatch = スロット { $slot } には、保存時と同じ Jaguar の基板、ファームウェア、メディア、マシン設定が必要です。
# Context: Message when a saved state needs other save files. EEPROM and Memory Track are save devices.
jaguar-state-save-mismatch = スロット { $slot } には、元のセッション開始時の EEPROM と Memory Track のイメージが必要です。
# Context: Message when a saved state cannot be read. $slot is the slot number.
jaguar-state-invalid = スロット { $slot } を読み込めませんでした。Jaguar のステートが無効か破損しています。
# Context: Reason why a verified run cannot start: the CD data speed option is changed.
jaguar-claim-cd-speed = 整合性の証明には、CD データ速度がゲーム制御である必要があります。
# Context: Reason why a verified run cannot start: the console clock option is changed.
jaguar-claim-clock-scale = 整合性の証明には、Jaguar 本体の標準クロックが必要です。
# Context: Reason why a verified run cannot start: the idle-loop skip option is on.
jaguar-claim-idle-loop = 整合性の証明には、Jaguar のアイドルループスキップがオフである必要があります。
# Context: Reason why a verified run cannot start with this firmware and game.
jaguar-claim-unqualified = この Jaguar のファームウェアとディスクまたはカートリッジの組み合わせは、整合性の証明についてまだ検証されていません。

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Window and library label of a session running an uploaded homebrew program; $console is the console name. Room: one line.
jaguar-sideload-session = { $console } · 開発用プログラム
# Context: Launch-failure reason: RetroAchievements Hardcore mode is on. "Hardcore" is that service's mode name. Room: a paragraph.
jaguar-sideload-integrity = 開発用プログラムは RetroAchievements の Hardcore モードでは実行できません。使うには Hardcore をオフにしてください。
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-too-large = 実行ファイルが大きすぎます。
# Context: Launch-failure reason. ABS, COFF and JagServer are file format names. Room: a paragraph.
jaguar-sideload-unrecognized = このファイルは ABS、COFF、JagServer のいずれの実行ファイルでもありません。
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-truncated = 実行ファイルがヘッダーに書かれた長さより短くなっています。
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-layout = この実行ファイルの構成には対応していません。
# Context: Launch-failure reason. DRAM is the console's main memory. Room: a paragraph.
jaguar-sideload-range = プログラムが本体の 2 MiB の DRAM にも、ブートヘッダーより後ろのカートリッジ領域にも収まりません。
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-entry = プログラムの開始アドレスが奇数か、読み込んだプログラムの外にあります。
# Context: Launch-failure reason. stub93, stub94 and open are command-line values, never translated. Room: a paragraph.
jaguar-sideload-firmware = 開発用プログラムには開発用のブートROMが必要です:--boot stub93、stub94、または open。
# Context: Launch-failure reason. --sideload-ready is a command-line flag, never translated. Room: a paragraph.
jaguar-sideload-ready-pc = --sideload-ready のアドレスは偶数の 24 ビットアドレスである必要があります。

## Patches and ROM overlays (ADR-0043). A ROM overlay is a pack that changes
## a cartridge image. Names between ` marks are keys of the pack's manifest.

# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not a patch of a known format. Room: one line.
error-patch-format = このパッチの形式には対応していません。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not of the format it was listed as. Room: one line.
error-patch-other-format = パッチが記載された形式と一致しません。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is cut short. Room: one line.
error-patch-incomplete = パッチが不完全です。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: damaged data; $reason is a technical detail in English. Room: two lines.
error-patch-invalid = パッチに無効なデータがあります（{ $reason }）。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: $feature is a technical feature name in English. Room: two lines.
error-patch-unsupported = パッチが未対応の機能を使っています：{ $feature }。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch points outside the ROM. Room: one line.
error-patch-offset = パッチが無効な位置を参照しています。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is over the size limit. Room: one line.
error-patch-too-large = パッチ適用後の ROM が大きすぎます。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: out of memory. Room: one line.
error-patch-memory = このパッチを適用するためのメモリが足りません。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the ROM has another size than the patch expects. Room: one line.
error-patch-size = ROM のサイズがパッチと一致しません。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is damaged; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-patch = パッチの { $algorithm } 検査に失敗しました。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the player's ROM is not the one the patch was made for; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-base = お使いの ROM は、このパッチに必要なものではありません（{ $algorithm } 検査）。
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is wrong; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-result = パッチ適用後の ROM の { $algorithm } 検査に失敗しました。
# Context: ROM overlay failure, after the pack's name and a colon: it is a graphics pack. Room: one line.
error-overlay-graphics = これはグラフィックパックです。ROM は変更しません。
# Context: ROM overlay failure, after the pack's name and a colon: it changes a disc. Room: one line.
error-overlay-needs-disc = このオーバーレイはディスク用で、ROM 用ではありません。
# Context: ROM overlay failure, after the pack's name and a colon: $found is the SHA-1 of the player's ROM, $listed the SHA-1s and titles it accepts, separated by commas. Room: a paragraph.
error-overlay-other-rom = このオーバーレイは別の ROM 用です。お使いの ROM は { $found } です。対応する ROM：{ $listed }。
# Context: ROM overlay failure, after the pack's name and a colon: a change is past the end of the ROM. $path is a file, $line a line of pack.toml, $end and $length hexadecimal positions. Room: a paragraph.
error-overlay-past-end = { $path }（{ $line } 行目）は { $end } で終わり、ROM の終わり（{ $length }）を超えています。ROM を長くするには `[overlay]` に `grow = true` を設定してください。
# Context: ROM overlay failure, after the pack's name and a colon: one patch file of the pack failed. $path is the file, $reason one of the patch failures above. Room: a paragraph.
error-overlay-patch = { $path } を適用できません。{ $reason }
# Context: ROM overlay failure, after the pack's name and a colon: $system is a console's name. Room: two lines.
error-overlay-not-mega-drive = `md-checksum` はMega Drive のカートリッジ用です。この ROM は { $system } として起動します。
# Context: ROM overlay failure, after the pack's name and a colon: the ROM file is in a format of a copier. Room: two lines.
error-overlay-not-plain = `md-checksum` には通常の ROM イメージが必要です。この ROM はインターリーブ形式か、バイトが入れ替わっているか、コピー機のヘッダーがあります。
# Context: ROM overlay failure, after the pack's name and a colon: $length is the size of the result in bytes. Room: two lines.
error-overlay-no-checksum = `md-checksum` には偶数の長さと、カートリッジヘッダーの領域が必要です。結果は { $length } バイトです。
# Context: ROM overlay failure, after the pack's name and a colon: $expected and $found are SHA-1 checksums. Room: a paragraph.
error-overlay-other-result = 結果がこのオーバーレイの想定と異なります。ROM またはパックのファイルが変わっています。想定：{ $expected }、実際：{ $found }。

## Media attached to a game (ADR-0066).

# Context: Launch-failure reason: media attached to this game were not found; $media lists them, each on its own line as error-attached-medium. Buttons: error-action-choose-attached and error-action-start-without. Room: a paragraph and the list.
error-attached-missing =
    このゲームに設定されているメディアがライブラリにありません:
    { $media }
    ファイルを選択するか、なしで起動してください。なしで起動するとスロットは空になります。
# Context: One medium in error-attached-missing; $slot is the slot's name, $size a plain number, $digest hexadecimal, $scheme tells a SHA-256 of the whole file from a fingerprint of a disc. Room: two lines.
error-attached-medium = { $slot }, { $size } バイト, { $scheme ->
        [fingerprint] フィンガープリント
       *[sha256] SHA-256
    } { $digest }
# Context: Launch-failure reason: the stored setting that says what is in this slot cannot be read; $slot is the slot's name. Room: a paragraph.
error-attached-unreadable = 「{ $slot }」の設定を読み取れません。ゲームのページで中身をもう一度選んでください。
# Context: Launch-failure dialog button: open a file dialog for the missing medium. Room: ~20 characters.
error-action-choose-attached = ファイルを選択…
# Context: Launch-failure dialog button: empty the slot and start the game. Room: ~20 characters.
error-action-start-without = なしで起動

## Firmware catalogue (ADR-0091). A family's machine, model, role and revision names are in its own file.

# Context: A console in the firmware messages below: $machine is a brand such as “Pippin”, $model a model such as “Atmark”, $region a place such as “Japan”. Room: ~40 characters.
error-firmware-catalogue-board = { $machine } { $model }（{ $region }）
# Context: Takes the place of $revision in the firmware messages below when no revision was chosen. Room: ~30 characters.
error-firmware-catalogue-any-revision = 既知のリビジョン
# Context: Launch-failure reason: a firmware file is missing; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-missing = { $board } の { $revision } には { $role } が必要です。「設定 → BIOS」で足りないファイルを追加してください。
# Context: Launch-failure reason: the firmware files belong to different revisions; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”, $other the revision of the file that was found. Room: a paragraph.
error-firmware-catalogue-conflict = { $board } の { $revision } には { $role } が必要ですが、見つかったファイルは { $other } のものです。異なるリビジョンのファイルは組み合わせられません。「設定 → BIOS」で正しいファイルを追加してください。
# Context: Launch-failure reason: the file chosen for a part of the firmware is another one; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-mismatch = { $board } では { $role } に選んだファイルを使えません。{ $revision } のファイルではありません。「設定 → BIOS」で正しいファイルを選んでください。
# Context: Launch-failure reason: a file was chosen for a part that this revision does not have; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unknown-role = { $board } の { $revision } には { $role } を入れる場所がありません。「設定 → BIOS」でそのファイルを外してください。
# Context: Launch-failure reason: the console cannot use the chosen firmware; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unsupported = { $board } は { $revision } では起動できません。別のリビジョンを選び、「設定 → BIOS」でそのファイルを確認してください。
# Context: Launch-failure reason: the program's own firmware list is wrong, not the player's files; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-invalid = { -product-name } の { $board }、{ $revision } のファームウェア情報に誤りがあります。「設定 → BIOS」のファイルが原因ではありません。詳細をコピーして、この問題を報告してください。
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-japan = 日本
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-usa = アメリカ
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-europe-canada = ヨーロッパ・カナダ
