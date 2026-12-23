# SPDX-License-Identifier: MPL-2.0

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = 実行プロファイル
    .help = 正確 ではタイミングデバッガーが使えます。プレイ では実行ステップをまとめて処理します。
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
