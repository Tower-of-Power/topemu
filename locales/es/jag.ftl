# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = Este archivo no es de Jaguar. { -product-name } esperaba una imagen de cartucho (.j64, .jag o .rom) o un ejecutable ABS, COFF o JagServer. Si sabes que es un cartucho de Jaguar, elige su sistema de cartucho y vuelve a abrirlo.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Perfil de ejecución
    .help = Jugar es más rápido y es la opción para jugar. Exacto sigue paso a paso la temporización del hardware, es mucho más lento y se requiere para la depuración temporal y las acreditaciones de integridad. Se aplica al abrir el juego.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Exacto
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-play = Jugar

# Context: An integrity claim was attempted while running the Jugar profile.
jaguar-claim-play = Las acreditaciones de integridad requieren el perfil Exacto de Jaguar.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = La ranura { $slot } requiere el perfil Exacto de Jaguar. Selecciona Exacto y vuelve a abrir el juego.
# Context: A savestate needs the Play schedule. The slot is a number.
jaguar-state-requires-play = La ranura { $slot } requiere el perfil Jugar de Jaguar. Selecciona Jugar y vuelve a abrir el juego.

# Context: A timing debugger command was refused in the Play profile.
jaguar-debugger-requires-exact = Jugar agrupa la temporización de Jaguar. Selecciona Exacto y vuelve a abrir el juego para usar la depuración temporal.

# Context: A savestate requires the older Play build that created it. The slot is a number.
jaguar-state-requires-older-play = La ranura { $slot } requiere la versión anterior de Jaguar que la guardó con el perfil Jugar.
