# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/tdo.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Disc dialog detail when the 3DO volume label is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-label-unread = このディスクの3DOボリュームラベルを読み取れませんでした。
# Context: Disc dialog detail when the 3DO root directory is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-directory-unread = このディスクの3DOファイル一覧を読み取れませんでした。
# Context: Disc dialog detail when two copies of the 3DO volume label differ; a technical line follows. Room: a paragraph.
tdo-disc-labels-disagree = このディスクの3DOボリュームラベルの複製が一致しません。

# Context: 3DO Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-tdo-interlace = インターレース表示
    .help = Weaveは2つのフィールドを合わせてより鮮明な画像にしますが、動きのある場面では櫛状のノイズが見えます。Bobと単一フィールドは各フィールドを個別に表示します。
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-single = 単一フィールド

# Context: 3DO General tab (advanced), the execution profile. Room: ~24 characters.
option-tdo-execution = 実行プロファイル
    .help = 「最速」は処理時間を短縮しますが、画像が1フィールド早くまたは遅く表示されることがあります。「高精度」はハードウェアのタイミングを一つずつ再現するため大幅に遅くなりますが、デバッガーと整合性の認証に必要です。ステートスロットはプロファイルごとに分かれています。設定はゲームを開いたときに適用されます。
# Context: Execution profile choice, also shown in the board's status detail.
option-tdo-execution-exact = 高精度
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-tdo-execution-play = 最速

# Context: The 3DO debugger needs the reference timing model.
tdo-debugger-requires-exact = 3DO のデバッガーには「高精度」が必要です。ゲーム設定で「高精度」を選び、ゲームを開き直してください。
# Context: An integrity claim is unavailable with batched 3DO device timing.
tdo-claim-requires-exact = 現在のプロファイルはデバイスのイベントをまとめて処理するため、3DO の整合性の認証には「高精度」が必要です。

# Context: 3DO Video tab, higher-internal-resolution CEL edge rendering. Room: ~24 characters.
option-tdo-cel-resolution = CEL内部解像度
    .help = MADAM CELの輪郭をより高い内部解像度で描画します。表示専用で、既定はオフ、整合性の認証中は変更できません。
# Context: CEL internal resolution choice: disabled (native picture). Room: ~16 characters.
option-tdo-cel-resolution-off = オフ
# Context: CEL internal resolution choice: 2x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-2x = 2×
# Context: CEL internal resolution choice: 4x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-4x = 4×
