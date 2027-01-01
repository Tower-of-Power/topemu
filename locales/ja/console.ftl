# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/console.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the separate window that lists what the program does, like a terminal. Room: a window title.
console-title = { -product-name } コンソール
# Context: Console window, button that stops the list from moving while new lines are still collected. Room: ~12 characters.
console-pause = 一時停止
# Context: Console window, the same button while the list is stopped: the list moves again. Room: ~12 characters.
console-resume = 再開
# Context: Console window, label of the list that chooses how important a line must be to be shown. Room: ~12 characters.
console-level = レベル
# Context: Console window, Level: every line is shown. Room: ~20 characters.
console-level-all = すべて
# Context: Console window, Level: everything but the details. Room: ~20 characters.
console-level-info = 情報以上
# Context: Console window, Level: only warnings and errors. Room: ~20 characters.
console-level-warn = 警告とエラー
# Context: Console window, Level: only errors. Room: ~20 characters.
console-level-error = エラーのみ
# Context: Console window, label of the list that chooses a part of the program, such as audio or firmware. Room: ~12 characters.
console-area = 分野
# Context: Console window, Area: lines of every part of the program. Room: ~12 characters.
console-area-all = すべて
# Context: Console window, label of the field that shows only the lines with a text. Room: ~12 characters.
console-search = 検索
# Context: Console window, button that copies the lines shown to the clipboard. Room: ~12 characters.
console-copy = コピー
# Context: Console window, button that saves the lines shown to a file. Room: ~12 characters.
console-save = 保存…
# Context: Console window, button that removes every line. Room: ~12 characters.
console-clear = 消去
# Context: Console window, before the first line arrives. Room: one line.
console-empty = 最初の行を待っています。
# Context: Console window, when level, area and search leave no line to show. Room: one line.
console-no-match = 条件に一致する行はありません。
# Context: Console window, while the list is stopped. $count is how many lines came since then. Room: one line.
console-paused = { $count ->
   *[other] 一時停止中。新しい行: { $count }
    }
# Context: Console window, when lines are missing because they came faster than the window reads. $count is how many. Room: one line.
console-dropped = { $count ->
   *[other] { $count } 行が省略されました。
    }
# Context: Console window, after the program ended with an error. $error is the message, in English. Room: two lines.
console-ended-error = { -product-name } はエラーで終了しました: { $error }
# Context: Console window, after the program ended without saying so. Room: two lines.
console-ended-lost = { -product-name } が予期せず終了しました。クラッシュしたか、ほかのプログラムに停止されました。最後の行に、そのとき行っていた処理が表示されています。
# Context: Console window, after saving. $file is the path of the file. Room: one line.
console-saved = { $file } に保存しました
# Context: Console window, when the file could not be saved. $error is the reason from the system. Room: one line.
console-save-failed = ファイルを保存できませんでした。{ $error }
