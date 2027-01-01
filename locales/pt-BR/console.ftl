# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/console.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the separate window that lists what the program does, like a terminal. Room: a window title.
console-title = Console do { -product-name }
# Context: Console window, button that stops the list from moving while new lines are still collected. Room: ~12 characters.
console-pause = Pausar
# Context: Console window, the same button while the list is stopped: the list moves again. Room: ~12 characters.
console-resume = Continuar
# Context: Console window, label of the list that chooses how important a line must be to be shown. Room: ~12 characters.
console-level = Nível
# Context: Console window, Level: every line is shown. Room: ~20 characters.
console-level-all = Tudo
# Context: Console window, Level: everything but the details. Room: ~20 characters.
console-level-info = Informações e acima
# Context: Console window, Level: only warnings and errors. Room: ~20 characters.
console-level-warn = Avisos e erros
# Context: Console window, Level: only errors. Room: ~20 characters.
console-level-error = Só erros
# Context: Console window, label of the list that chooses a part of the program, such as audio or firmware. Room: ~12 characters.
console-area = Área
# Context: Console window, Area: lines of every part of the program. Room: ~12 characters.
console-area-all = Todas
# Context: Console window, label of the field that shows only the lines with a text. Room: ~12 characters.
console-search = Buscar
# Context: Console window, button that copies the lines shown to the clipboard. Room: ~12 characters.
console-copy = Copiar
# Context: Console window, button that saves the lines shown to a file. Room: ~12 characters.
console-save = Salvar…
# Context: Console window, button that removes every line. Room: ~12 characters.
console-clear = Limpar
# Context: Console window, before the first line arrives. Room: one line.
console-empty = Aguardando a primeira linha.
# Context: Console window, when level, area and search leave no line to show. Room: one line.
console-no-match = Nenhuma linha corresponde ao filtro.
# Context: Console window, while the list is stopped. $count is how many lines came since then. Room: one line.
console-paused = { $count ->
    [one] Pausado. { $count } linha nova.
   *[other] Pausado. { $count } linhas novas.
    }
# Context: Console window, when lines are missing because they came faster than the window reads. $count is how many. Room: one line.
console-dropped = { $count ->
    [one] { $count } linha ficou de fora.
   *[other] { $count } linhas ficaram de fora.
    }
# Context: Console window, after the program ended with an error. $error is the message, in English. Room: two lines.
console-ended-error = O { -product-name } terminou com um erro: { $error }
# Context: Console window, after the program ended without saying so. Room: two lines.
console-ended-lost = O { -product-name } terminou inesperadamente. Ele travou ou outro programa o encerrou. As últimas linhas mostram o que ele estava fazendo.
# Context: Console window, after saving. $file is the path of the file. Room: one line.
console-saved = Salvo em { $file }
# Context: Console window, when the file could not be saved. $error is the reason from the system. Room: one line.
console-save-failed = Não foi possível salvar o arquivo. { $error }
