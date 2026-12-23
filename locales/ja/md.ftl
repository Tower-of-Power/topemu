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

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = スロット{ $slot }は別の本体で保存されました。保存したときのリージョンと本体設定を選び、ゲームを起動し直してください。
