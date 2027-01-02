# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/console.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the separate window that lists what the program does, like a terminal. Room: a window title.
console-title = Consola de { -product-name }
# Context: Console window, button that stops the list from moving while new lines are still collected. Room: ~12 characters.
console-pause = Pausar
# Context: Console window, the same button while the list is stopped: the list moves again. Room: ~12 characters.
console-resume = Reanudar
# Context: Console window, label of the list that chooses how important a line must be to be shown. Room: ~12 characters.
console-level = Nivel
# Context: Console window, Level: every line is shown. Room: ~20 characters.
console-level-all = Todo
# Context: Console window, Level: everything but the details. Room: ~20 characters.
console-level-info = Información y superior
# Context: Console window, Level: only warnings and errors. Room: ~20 characters.
console-level-warn = Avisos y errores
# Context: Console window, Level: only errors. Room: ~20 characters.
console-level-error = Solo errores
# Context: Console window, label of the list that chooses a part of the program, such as audio or firmware. Room: ~12 characters.
console-area = Área
# Context: Console window, Area: lines of every part of the program. Room: ~12 characters.
console-area-all = Todas
# Context: Console window, label of the field that shows only the lines with a text. Room: ~12 characters.
console-search = Buscar
# Context: Console window, button that copies the lines shown to the clipboard. Room: ~12 characters.
console-copy = Copiar
# Context: Console window, button that saves the lines shown to a file. Room: ~12 characters.
console-save = Guardar…
# Context: Console window, button that removes every line. Room: ~12 characters.
console-clear = Borrar
# Context: Console window, before the first line arrives. Room: one line.
console-empty = Esperando la primera línea.
# Context: Console window, when level, area and search leave no line to show. Room: one line.
console-no-match = Ninguna línea coincide con el filtro.
# Context: Console window, while the list is stopped. $count is how many lines came since then. Room: one line.
console-paused = { $count ->
    [one] En pausa. { $count } línea nueva.
   *[other] En pausa. { $count } líneas nuevas.
    }
# Context: Console window, when lines are missing because they came faster than the window reads. $count is how many. Room: one line.
console-dropped = { $count ->
    [one] Se omitió { $count } línea.
   *[other] Se omitieron { $count } líneas.
    }
# Context: Console window, after the program ended with an error. $error is the message, in English. Room: two lines.
console-ended-error = { -product-name } terminó con un error: { $error }
# Context: Console window, after the program ended without saying so. Room: two lines.
console-ended-lost = { -product-name } terminó de forma inesperada. Falló u otro programa lo detuvo. Las últimas líneas muestran lo que estaba haciendo.
# Context: Console window, after saving. $file is the path of the file. Room: one line.
console-saved = Guardado en { $file }
# Context: Console window, when the file could not be saved. $error is the reason from the system. Room: one line.
console-save-failed = No se pudo guardar el archivo. { $error }
