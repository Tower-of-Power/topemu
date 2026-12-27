# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/tdo.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Disc dialog detail when the 3DO volume label is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-label-unread = No se pudo leer la etiqueta de volumen 3DO de este disco.
# Context: Disc dialog detail when the 3DO root directory is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-directory-unread = No se pudo leer la lista de archivos 3DO de este disco.
# Context: Disc dialog detail when two copies of the 3DO volume label differ; a technical line follows. Room: a paragraph.
tdo-disc-labels-disagree = Las copias de la etiqueta de volumen 3DO de este disco no coinciden.

# Context: 3DO Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-tdo-interlace = Presentación entrelazada
    .help = Weave une dos campos en una imagen más nítida y muestra efecto peine en movimiento. Bob y Campo único muestran cada campo por separado.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-single = Campo único

# Context: 3DO General tab (advanced), the execution profile. Room: ~24 characters.
option-tdo-execution = Perfil de ejecución
    .help = El perfil Más rápido requiere menos tiempo de procesamiento, pero una imagen puede aparecer un campo antes o después. Preciso sigue paso a paso la temporización del hardware, es mucho más lento y se requiere para el depurador y las acreditaciones de integridad. Cada perfil tiene sus propias ranuras de estado. Se aplica al abrir el juego.
# Context: Execution profile choice, also shown in the board's status detail.
option-tdo-execution-exact = Preciso
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-tdo-execution-play = Más rápido

# Context: The 3DO debugger needs the reference timing model.
tdo-debugger-requires-exact = El depurador de 3DO requiere el perfil Preciso. Elige Preciso en los ajustes del juego y vuelve a abrirlo.
# Context: An integrity claim is unavailable with batched 3DO device timing.
tdo-claim-requires-exact = Las acreditaciones de integridad de 3DO requieren el perfil Preciso porque el perfil actual agrupa los eventos de los dispositivos.

# Context: 3DO Video tab, higher-internal-resolution CEL edge rendering. Room: ~24 characters.
option-tdo-cel-resolution = Resolución interna CEL
    .help = Dibuja los bordes CEL de MADAM con mayor resolución interna. Solo presentación; desactivada por defecto y bloqueada con una acreditación de integridad.
# Context: CEL internal resolution choice: disabled (native picture). Room: ~16 characters.
option-tdo-cel-resolution-off = No
# Context: CEL internal resolution choice: 2x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-2x = 2×
# Context: CEL internal resolution choice: 4x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-4x = 4×
