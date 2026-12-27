# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/tdo.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Disc dialog detail when the 3DO volume label is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-label-unread = Die 3DO-Datenträgerkennung dieser Disc ist nicht lesbar.
# Context: Disc dialog detail when the 3DO root directory is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-directory-unread = Die 3DO-Dateiliste dieser Disc ist nicht lesbar.
# Context: Disc dialog detail when two copies of the 3DO volume label differ; a technical line follows. Room: a paragraph.
tdo-disc-labels-disagree = Die Kopien der 3DO-Datenträgerkennung dieser Disc sind verschieden.

# Context: 3DO Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-tdo-interlace = Interlace-Darstellung
    .help = Weave setzt zwei Halbbilder zu einem schärferen Bild zusammen und zeigt bei Bewegung Kammeffekte. Bob und Einzelnes Halbbild zeigen jedes Halbbild für sich.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-single = Einzelnes Halbbild

# Context: 3DO General tab (advanced), the execution profile. Room: ~24 characters.
option-tdo-execution = Ausführungsprofil
    .help = Spielen ist schneller und fürs Spielen gedacht, aber ein Bild kann ein Halbbild früher oder später erscheinen. Exakt folgt dem Hardware-Timing Schritt für Schritt, ist deutlich langsamer und für den Debugger und Integritätsnachweise erforderlich. Jedes Profil hat eigene Zustands-Slots. Gilt beim Öffnen des Spiels.
# Context: Execution profile choice, also shown in the board's status detail.
option-tdo-execution-exact = Exakt
# Context: Execution profile choice, also shown in the board's status detail.
option-tdo-execution-play = Spielen

# Context: 3DO Video tab, higher-internal-resolution CEL edge rendering. Room: ~24 characters.
option-tdo-cel-resolution = Interne CEL-Auflösung
    .help = Zeichnet MADAM-CEL-Kanten in höherer interner Auflösung. Nur Darstellung; standardmäßig aus und bei aktivem Integritätsnachweis gesperrt.
# Context: CEL internal resolution choice: disabled (native picture). Room: ~16 characters.
option-tdo-cel-resolution-off = Aus
# Context: CEL internal resolution choice: 2x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-2x = 2×
# Context: CEL internal resolution choice: 4x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-4x = 4×
