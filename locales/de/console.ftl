# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/console.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the separate window that lists what the program does, like a terminal. Room: a window title.
console-title = { -product-name }-Konsole
# Context: Console window, button that stops the list from moving while new lines are still collected. Room: ~12 characters.
console-pause = Pause
# Context: Console window, the same button while the list is stopped: the list moves again. Room: ~12 characters.
console-resume = Fortsetzen
# Context: Console window, label of the list that chooses how important a line must be to be shown. Room: ~12 characters.
console-level = Stufe
# Context: Console window, Level: every line is shown. Room: ~20 characters.
console-level-all = Alles
# Context: Console window, Level: everything but the details. Room: ~20 characters.
console-level-info = Infos und höher
# Context: Console window, Level: only warnings and errors. Room: ~20 characters.
console-level-warn = Warnungen und Fehler
# Context: Console window, Level: only errors. Room: ~20 characters.
console-level-error = Nur Fehler
# Context: Console window, label of the list that chooses a part of the program, such as audio or firmware. Room: ~12 characters.
console-area = Bereich
# Context: Console window, Area: lines of every part of the program. Room: ~12 characters.
console-area-all = Alle
# Context: Console window, label of the field that shows only the lines with a text. Room: ~12 characters.
console-search = Suchen
# Context: Console window, button that copies the lines shown to the clipboard. Room: ~12 characters.
console-copy = Kopieren
# Context: Console window, button that saves the lines shown to a file. Room: ~12 characters.
console-save = Speichern…
# Context: Console window, button that removes every line. Room: ~12 characters.
console-clear = Leeren
# Context: Console window, before the first line arrives. Room: one line.
console-empty = Warten auf die erste Zeile.
# Context: Console window, when level, area and search leave no line to show. Room: one line.
console-no-match = Keine Zeile passt zum Filter.
# Context: Console window, while the list is stopped. $count is how many lines came since then. Room: one line.
console-paused = { $count ->
    [one] Angehalten. { $count } neue Zeile.
   *[other] Angehalten. { $count } neue Zeilen.
    }
# Context: Console window, when lines are missing because they came faster than the window reads. $count is how many. Room: one line.
console-dropped = { $count ->
    [one] { $count } Zeile wurde ausgelassen.
   *[other] { $count } Zeilen wurden ausgelassen.
    }
# Context: Console window, after the program ended with an error. $error is the message, in English. Room: two lines.
console-ended-error = { -product-name } wurde mit einem Fehler beendet: { $error }
# Context: Console window, after the program ended without saying so. Room: two lines.
console-ended-lost = { -product-name } wurde unerwartet beendet. Es ist abgestürzt oder ein anderes Programm hat es gestoppt. Die letzten Zeilen zeigen, was es gerade tat.
# Context: Console window, after saving. $file is the path of the file. Room: one line.
console-saved = Gespeichert unter { $file }
# Context: Console window, when the file could not be saved. $error is the reason from the system. Room: one line.
console-save-failed = Die Datei konnte nicht gespeichert werden. { $error }
