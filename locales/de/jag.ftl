# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = Diese Datei ist nicht für den Jaguar. { -product-name } hat ein Modulabbild (.j64, .jag oder .rom) oder ein ausführbares Programm im Format ABS, COFF oder JagServer erwartet. Wenn du weißt, dass es ein Jaguar-Modul ist, wähle sein Modulsystem und öffne es erneut.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Ausführungsprofil
    .help = Spielen ist schneller und fürs Spielen gedacht. Exakt folgt dem Hardware-Timing Schritt für Schritt, ist deutlich langsamer und für Timing-Debugger und Integritätsnachweise erforderlich. Gilt beim Öffnen des Spiels.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Exakt
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-play = Spielen

# Context: An integrity claim was attempted while running the Spielen profile.
jaguar-claim-play = Für Integritätsnachweise ist das Jaguar-Profil Exakt erforderlich.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = Speicherplatz { $slot } benötigt das Jaguar-Profil Exakt. Wähle Exakt und öffne das Spiel erneut.
# Context: A savestate needs the Play schedule. The slot is a number.
jaguar-state-requires-play = Speicherplatz { $slot } benötigt das Jaguar-Profil Spielen. Wähle Spielen und öffne das Spiel erneut.

# Context: A timing debugger command was refused in the Play profile.
jaguar-debugger-requires-exact = Jaguar bündelt das Timing im Profil Spielen. Wähle Exakt und öffne das Spiel erneut, um die Timing-Werkzeuge zu nutzen.

# Context: A savestate requires the older Play build that created it. The slot is a number.
jaguar-state-requires-older-play = Speicherplatz { $slot } braucht die frühere Jaguar-Version mit dem Profil Spielen.
