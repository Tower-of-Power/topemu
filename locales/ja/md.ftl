# SPDX-License-Identifier: MPL-2.0
### Mega Drive family: Mega Drive, Mega CD, 32X, 32X CD and Mega LD.

## Console.

# Context: Mega Drive General tab, the region of the console the game runs on. Room: ~24 characters.
option-md-region = リージョン
    .help = ゲームを動かす本体の地域です。「自動」はゲームから読み取り、複数の地域に対応するゲームでは米国、日本、欧州の順に選びます。欧州は 50 Hz、ほかは 60 Hz で動作します。
# Context: Region choice; the game decides. Room: ~32 characters.
option-md-region-auto = 自動
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-japan = 自動（日本）
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-usa = 自動（米国）
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-europe = 自動（欧州）
# Context: Region choice, a Japanese console. Room: ~32 characters.
option-md-region-japan = 日本
# Context: Region choice, a console of the Americas. Room: ~32 characters.
option-md-region-usa = 米国
# Context: Region choice, a European console. Room: ~32 characters.
option-md-region-europe = 欧州

# Context: Mega Drive General tab (advanced), which market's console board is emulated. Room: ~24 characters.
option-md-board = 本体の基板
    .help = ゲームから日本の本体に見えるか、輸出用の本体に見えるかを決めます。「リージョン」にない組み合わせが必要なときだけ変更してください。たとえば 50 Hz の日本の本体ですが、これには Mega CD がありません。
# Context: Console board choice; the board follows the Region option. Room: ~32 characters.
option-md-board-region = リージョンに合わせる
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-export = 輸出用
# Context: Console board choice; a console sold in Japan. Room: ~32 characters.
option-md-board-domestic = 日本

# Context: Mega Drive General tab, the clock of the main processor (an enhancement). "Strict video" is the option of that name. Room: ~24 characters.
option-md-m68k-clock = 68000 クロック倍率
    .help = Mega Drive のメイン CPU を実機より速く動かします。混み合った場面の処理落ちをなくせることがあります。映像と音の速度は実機のままです。正確ではなく、一部のゲームは正しく動かないことがあります。Mega Drive のカートリッジ専用です。「厳密な映像」の使用時や、Mega CD と 32X のゲームでは効果がありません。
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-100 = 100%（実機）
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-150 = 150%
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-200 = 200%

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = スロット{ $slot }は別の本体で保存されました。保存したときのリージョンと本体設定を選び、ゲームを起動し直してください。

## Mega CD BIOS.

# Context: Game settings, General tab: the BIOS of a Mega CD game on an American console. Room: ~32 characters.
option-mega-cd-usa = Mega CD BIOS · 北米
    .help = このゲームの起動に使うBIOSです。選ぶまでは、全ゲーム共通のMega CD設定のBIOSを使います。
# Context: Game settings, General tab: the BIOS of a Mega CD game on a European console. Room: ~32 characters.
option-mega-cd-europe = Mega CD BIOS · 欧州
    .help = このゲームの起動に使うBIOSです。選ぶまでは、全ゲーム共通のMega CD設定のBIOSを使います。
# Context: Game settings, General tab: the BIOS of a Mega CD game on a Japanese console. Room: ~32 characters.
option-mega-cd-japan = Mega CD BIOS · 日本
    .help = このゲームの起動に使うBIOSです。選ぶまでは、全ゲーム共通のMega CD設定のBIOSを使います。
# Context: BIOS settings, quiet line under the first Mega CD BIOS menu: how the choice Automatic works. Room: two lines.
md-bios-rule = 自動では、リージョンごとにフォルダー内の検証済みBIOSから最適なものを使います。Model 1を優先し、次にModel 2を使います。ほかのモデルと未検証のファイルは、選んだときだけ使います。
# Context: Mega CD BIOS menu, the automatic choice. $image names the BIOS it picks, such as Sega CD (USA) (Rev B) · Model 1. Room: ~48 characters.
md-bios-automatic = 自動（{ $image }）
# Context: Mega CD BIOS menu, the automatic choice when the BIOS folder has no BIOS it can pick. Room: ~48 characters.
md-bios-automatic-none = 自動（見つかりません）
# Context: Mega CD BIOS menu, a file of the right size that TopEmu does not recognise. $file is its name, $hash the start of its SHA-1. Room: ~48 characters.
md-bios-unverified = 未検証 · { $file } · SHA-1 { $hash }
# Context: Mega CD BIOS menu, a game's chosen BIOS that is no longer in the folder. $hash is the start of its SHA-1. Room: ~48 characters.
md-bios-missing = 見つかりません · SHA-1 { $hash }
# Context: Mega CD BIOS menu of a game: the file chosen for all games cannot be used. $file is its name. Room: ~48 characters.
md-bios-unusable = 使用できません · { $file }
# Context: Launch error when the BIOS chosen for one game is gone. $hash is the start of its SHA-1.
md-bios-missing-for-game = このゲーム用に選んだMega CD BIOS（SHA-1 { $hash }）が見つかりません。BIOSフォルダーに戻すか、ゲームの設定で別のBIOSを選んでください。
# Context: BIOS settings row status: files were found, but none that is picked automatically. Room: one line.
md-bios-choose = BIOSを選んでください · 自動で選べるものがありません
# Context: BIOS settings, accessible name of the menu of Mega CD BIOS images. $slot is the row's name. Read by screen readers only.
settings-bios-image-for = { $slot }：バージョン

## Moved Mega CD disc.

# Context: Launch-failure dialog, primary button when the Mega CD disc paired with a 32X cartridge is gone: looks for the disc in the library by its content. Room: ~20 characters.
md-find-disc = 探す
# Context: Dialog title while the library is searched for a moved Mega CD disc.
md-find-disc-title = Mega CD のディスクを探しています
# Context: Progress of the search for a moved Mega CD disc. $title is the game, $image the number of the disc image being read, $images how many there are, $percent how much of this one is read. Room: one line.
md-find-disc-progress = { $title } · ディスクイメージ { $image } / { $images } · { $percent }%
# Context: Notice after a moved Mega CD disc is found. $files are the paths now used.
md-find-disc-found = Mega CD のディスクが見つかりました：{ $files }

## A disc on a Mega CD whose program looks for a 32X.

# Context: Notice, the disc starts again on the 32X CD, or a dialog names the missing firmware. Mega CD, 32X and 32X CD are system names. Room: one line, ~70 characters.
md-disc-x32-detected = このディスクは32Xを探しています。今後は32X CDで起動します。
# Context: Notice well into a game on the Mega CD. The quoted names are library-disc-system and library-disc-use-32x-cd. Room: two lines.
md-disc-x32-late = このディスクは32Xも探しています。32Xで遊ぶには、ゲーム詳細の「ディスクのシステム」で「32X CD を使う」を選んでください。

## Mega EverDrive PRO.

# Context: Game settings, disc-first 32X CD. Label for a shared battery slot.
md-pro-battery = 共有バッテリー（16 MiB）
# Context: Why the battery is shared and what write protection covers.
md-pro-battery-help = 同じスロットを使うゲームはセーブデータを共有します。書き込みを禁止すると、このゲームからデータを変更できなくなります。
# Context: Game settings, heading above the virtual card folder.
md-pro-sd = Mega EverDrive PRO 仮想 SD カード
# Context: Button to open the system folder picker.
md-pro-sd-choose = フォルダーを選択…
# Context: Button to remove this game’s override without deleting files.
md-pro-sd-clear = フォルダーの選択を解除
# Context: TOP_PRO_SD is the literal name of an environment variable.
md-pro-sd-fallback = ゲームのフォルダーを選択していない場合は、TOP_PRO_SD が設定されていればそのフォルダーを使います。
# Context: Virtual card limits and saved state compatibility.
md-pro-sd-help = ファイル数が 64 個以下、合計サイズが 16 MiB 以下のフォルダーを選択してください。ステートの読み込みには、保存時と同じファイル名と内容が必要です。
# Context: Dialog title above the path and technical error.
md-pro-sd-error = 仮想 SD カードのフォルダーを設定できませんでした
# Context: Saved state refused. $slot is the saved state slot number.
md-pro-state-mismatch = スロット { $slot } には保存時と同じ Mega EverDrive PRO 仮想 SD カードが必要です。フォルダーの内容を元に戻し、ゲーム設定でフォルダーを確認してからゲームを再起動してください。
# Context: An invalid battery slot in the game settings file. Also shown in the slot menu.
md-pro-slot-invalid = バッテリースロットが無効です。1 ～ 9 から選択してください。

# Context: Notice when opening the 32X CD debugger with a lighter profile.
md-32xcd-debugger-profile = 32X CD のデバッガーには「高精度」が必要です。ゲーム設定で「高精度」を選び、ディスクを開き直してください。
# Context: Detail explaining the 32X CD launch refusal.
md-32xcd-strict-profile = 「厳密な映像」には「高精度」プロファイルが必要です。
# Context: Launch refusal detail for a CartFX-HUR board that needs the Fastest schedule.
md-cartfx-requires-play = CartFX-HUR には「最速」に対応したバージョンが必要です。対応版では「厳密な映像」をオフにしてください。
# Context: Launch refusal for a Mega EverDrive PRO graphics accelerator.
md-pro-requires-play = PRO グラフィックアクセラレーターには「最速」に対応したバージョンが必要です。対応版では「厳密な映像」をオフにしてください。
# Context: Launch refusal for the live Irem M92 board on 32X.
md-m92-requires-play = Irem M92 のリアルタイム実行には 32X の「最速」に対応したバージョンが必要です。対応版では「厳密な映像」をオフにしてください。

# Context: Mega Drive Audio tab, the on/off switch for the console output filter. Room: ~24 characters.
option-md-board-filter = 基板フィルター
    .help = 選択した本体で実測したローパスフィルターを使います。オフにするとフィルターを通さずに再生します。
# Context: Mega Drive Audio tab, console model used by the Custom mix. Room: ~24 characters.
option-md-custom-board = フィルターの機種
    .help = カスタムでは直前のミックスプロファイルのフィルターを引き継ぎます。機種を変更しても音量設定は変わりません。
