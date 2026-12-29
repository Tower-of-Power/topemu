# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/psx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Japan. Room: ~40 characters.
settings-bios-slot-psx-bios-japan = プレイステーション BIOS · 日本
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in North America. Room: ~40 characters.
settings-bios-slot-psx-bios-usa = プレイステーション BIOS · 北米
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Europe. Room: ~40 characters.
settings-bios-slot-psx-bios-europe = プレイステーション BIOS · 欧州
# Context: Launch-failure reason: the system ROM of the console's region was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-psx-firmware-missing = このディスクには本体の BIOS が必要ですが、見つかりません: { $slot }、{ $size } バイト、SHA-1 は次のいずれか: { $sha1 }。「設定 → BIOS」で追加してください。
# Context: Launch-failure reason: the file chosen for the PlayStation system ROM cannot be used; $slot, $size and $sha1 as in error-psx-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-psx-firmware-unusable = { $slot } に選んだファイルは使えません。{ $size } バイトで、SHA-1 が次のいずれかである必要があります: { $sha1 }。「設定 → BIOS」で正しいファイルを選んでください。{ $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-psx-no-disc = プレイステーションはディスクから起動します。ディスクイメージを開いてください。
# Context: Launch-failure reason: a numbered set or a playlist of PlayStation discs has a disc of another console. Room: a paragraph.
error-psx-disc-foreign = このセットには別のシステムのディスクが含まれています。
# Context: PlayStation setting: the sales region of the console. Room: ~28 characters.
option-psx-region = 本体の地域
    .help = 本体の地域です。本体は同じ地域のディスクだけを再生します。地域ごとに専用の BIOS が必要です。次にゲームを起動したときに変わります。
# Context: PlayStation console region choice: the region that the disc names. Room: ~28 characters.
option-psx-region-auto = 自動
# Context: PlayStation console region choice. Room: ~28 characters.
option-psx-region-japan = 日本
# Context: PlayStation console region choice: the United States and Canada. Room: ~28 characters.
option-psx-region-usa = 北米
# Context: PlayStation console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-psx-region-europe = 欧州
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-1 = メモリーカード差込口1
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-2 = メモリーカード差込口2
# Context: PlayStation Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-psx-interlace = インターレース表示
    .help = Weaveは2つのフィールドを合わせてより鮮明な画像にしますが、動きのある場面では櫛状のノイズが見えます。Bobと単一フィールドは各フィールドを個別に表示します。
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-single = 単一フィールド

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-psx = PlayStation
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-psx-retail = 市販モデル
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-north-america = 北米
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-europe = ヨーロッパ
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-japan = システム BIOS
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-usa = システム BIOS
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-europe = システム BIOS
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-0 = バージョン 1.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-1 = バージョン 1.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-0 = バージョン 2.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-1 = バージョン 2.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-2 = バージョン 2.2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-3-0 = バージョン 3.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-0 = バージョン 4.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-1 = バージョン 4.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-3 = バージョン 4.3
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-4 = バージョン 4.4
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-5 = バージョン 4.5
