# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = このファイルは Jaguar 用ではありません。{ -product-name } が開けるのは、カートリッジイメージ（.j64、.jag、.rom）か、ABS、COFF、JagServer 形式の実行ファイルです。Jaguar のカートリッジだとわかっている場合は、カートリッジのシステムを選んでもう一度開いてください。
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = { $size } MB カートリッジ（ヘッダーなし）
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = { $format } 実行ファイル
# Context: Launch-failure reason: an executable or headerless image without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = このファイルは Jaguar の開発用ブートROMでしか起動できませんが、見つかりませんでした。{ $newer } または { $older } を BIOS フォルダー（{ $folder }）に入れてください。通常の本体のブートROMでは起動できません。

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = 実行プロファイル
    .help = プレイは高速で、普段のプレイに適しています。正確はハードウェアのタイミングを一つずつ再現するため大幅に遅くなりますが、タイミングデバッガーと整合性の認証に必要です。設定はゲームを開いたときに適用されます。
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = 正確
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-play = プレイ

# Context: An integrity claim was attempted while running the プレイ profile.
jaguar-claim-play = 整合性の認証には Jaguar の 正確 プロファイルが必要です。
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = スロット { $slot } には Jaguar の 正確 プロファイルが必要です。正確 を選んでゲームを開き直してください。
# Context: A savestate needs the Play schedule. The slot is a number.
jaguar-state-requires-play = スロット { $slot } には Jaguar の プレイ プロファイルが必要です。プレイ を選んでゲームを開き直してください。

# Context: A timing debugger command was refused in the Play profile.
jaguar-debugger-requires-exact = Jaguar のプレイではタイミングをまとめて処理します。タイミング操作を使うには、正確を選んでゲームを開き直してください。

# Context: A savestate requires the older Play build that created it. The slot is a number.
jaguar-state-requires-older-play = スロット { $slot } を開くには、保存時にプレイを使用した以前のバージョンが必要です。
