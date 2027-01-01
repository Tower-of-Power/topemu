# SPDX-License-Identifier: MPL-2.0
### Console: the separate window that lists what the program does. The lines
### themselves are always English and are not in the catalogue.

# Context: Title of the separate window that lists what the program does, like a terminal. Room: a window title.
console-title = { -product-name } console
# Context: Console window, button that stops the list from moving while new lines are still collected. Room: ~12 characters.
console-pause = Pause
# Context: Console window, the same button while the list is stopped: the list moves again. Room: ~12 characters.
console-resume = Resume
# Context: Console window, label of the list that chooses how important a line must be to be shown. Room: ~12 characters.
console-level = Level
# Context: Console window, Level: every line is shown. Room: ~20 characters.
console-level-all = Everything
# Context: Console window, Level: everything but the details. Room: ~20 characters.
console-level-info = Info and above
# Context: Console window, Level: only warnings and errors. Room: ~20 characters.
console-level-warn = Warnings and errors
# Context: Console window, Level: only errors. Room: ~20 characters.
console-level-error = Errors only
# Context: Console window, label of the list that chooses a part of the program, such as audio or firmware. Room: ~12 characters.
console-area = Area
# Context: Console window, Area: lines of every part of the program. Room: ~12 characters.
console-area-all = All
# Context: Console window, label of the field that shows only the lines with a text. Room: ~12 characters.
console-search = Search
# Context: Console window, button that copies the lines shown to the clipboard. Room: ~12 characters.
console-copy = Copy
# Context: Console window, button that saves the lines shown to a file. Room: ~12 characters.
console-save = Save…
# Context: Console window, button that removes every line. Room: ~12 characters.
console-clear = Clear
# Context: Console window, before the first line arrives. Room: one line.
console-empty = Waiting for the first line.
# Context: Console window, when level, area and search leave no line to show. Room: one line.
console-no-match = No line matches the filter.
# Context: Console window, while the list is stopped. $count is how many lines came since then. Room: one line.
console-paused = { $count ->
    [one] Paused. { $count } new line.
   *[other] Paused. { $count } new lines.
    }
# Context: Console window, when lines are missing because they came faster than the window reads. $count is how many. Room: one line.
console-dropped = { $count ->
    [one] { $count } line was left out.
   *[other] { $count } lines were left out.
    }
# Context: Console window, after the program ended with an error. $error is the message, in English. Room: two lines.
console-ended-error = { -product-name } ended with an error: { $error }
# Context: Console window, after the program ended without saying so. Room: two lines.
console-ended-lost = { -product-name } ended unexpectedly. It crashed or another program stopped it. The last lines show what it was doing.
# Context: Console window, after saving. $file is the path of the file. Room: one line.
console-saved = Saved to { $file }
# Context: Console window, when the file could not be saved. $error is the reason from the system. Room: one line.
console-save-failed = Could not save the file. { $error }
