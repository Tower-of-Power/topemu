# SPDX-License-Identifier: MPL-2.0
### Neo Geo family.

# Context: Neo Geo Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-neo-fault-start = Prüfungen starten
# Context: Neo Geo Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-neo-fault-stop = Prüfungen stoppen
# Context: Neo Geo Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-neo-fault-clear = Meldungen löschen
# Context: Neo Geo Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-neo-fault-hint = Starte die Prüfungen und führe das Spiel dann normal oder schrittweise aus, um Hardwarefehler zu finden.
# Context: Neo Geo Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-neo-fault-coverage = Jede Regel behält eine Meldung und zählt Wiederholungen. Beim Stoppen werden die Meldungen verworfen.
# Context: Neo Geo Guest faults panel: how many times the detectors lost sight of the game, for example after loading a state. Room: one line.
debug-neo-fault-gaps = Lücken in der Beobachtung: { $count }
# Context: Neo Geo Guest faults panel: empty state while the detectors run. Room: one line.
debug-neo-fault-empty = Noch keine Meldungen.
# Context: Neo Geo Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-neo-fault-copy = Prompt kopieren
# Context: Neo Geo Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-neo-fault-pc = 68000-Befehl { $pc }
# Context: Neo Geo Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-neo-fault-count = Vorkommen: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-neo-fault-prompt = Hilf mir, die Ursache für diese Meldung beim Neo Geo zu finden, und schlage bei Bedarf eine Änderung vor.
# Context: Neo Geo Guest faults panel, title: the game used the video memory ports too quickly. Room: ~48 characters.
debug-neo-fault-vram-spacing = VRAM-Zugriffe zu dicht hintereinander
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): all three values are CPU cycle counts; $bound is the minimum SNK documents. Register and chip names stay as written. Room: a paragraph.
debug-neo-fault-vram-spacing-text = Der 68000 griff nach { $measured } CPU-Takten erneut auf die Videospeicher-Ports des LSPC zu. SNK dokumentiert mindestens { $bound }. Kürzester gemessener Abstand: { $worst }. Echte Hardware kann den Zugriff verlieren.
# Context: Neo Geo Guest faults panel, title: the reset timer that the game must keep restarting nearly ran out. Room: ~48 characters.
debug-neo-fault-watchdog = Watchdog kurz vor dem Reset
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): both values are percentages of the timer period. Room: a paragraph.
debug-neo-fault-watchdog-text = Das Spiel ließ den Watchdog { $percent }% seiner Laufzeit ohne Rücksetzen laufen. Längste gemessene Wartezeit: { $worst }%. Schreibe häufiger nach $300001, sonst startet die Konsole neu.
# Context: Neo Geo Guest faults panel, title: too many sprites on one line of the picture. Room: ~48 characters.
debug-neo-fault-sprites = Zu viele Sprites in einer Zeile
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $worst is the highest number of sprites, $line the picture line, $bound the hardware limit. Room: a paragraph.
debug-neo-fault-sprites-text = Bis zu { $worst } Sprites lagen auf Bildzeile { $line }. Die Hardware zeichnet die ersten { $bound } und lässt den Rest weg.
# Context: Neo Geo Guest faults panel, title: a sound command may not have been noticed. Room: ~48 characters.
debug-neo-fault-command = Soundbefehl bei gesperrtem NMI gesendet
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $value is the command byte in hex. NMI is the name of a CPU signal. Room: a paragraph.
debug-neo-fault-command-text = Der 68000 sendete den Soundbefehl { $value }, während der NMI des Z80 gesperrt war. Der Befehl unterbrach das Soundprogramm deshalb nicht. Prüfe vorher, ob das Soundprogramm bereit ist.
# Context: Neo Geo Guest faults panel, title: a write to a video chip register had no effect. LSPC is the chip name. Room: ~48 characters.
debug-neo-fault-low-byte = Byte-Zugriff auf ein halbes LSPC-Register
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is the hex address of the ignored write. Room: a paragraph.
debug-neo-fault-low-byte-text = Der 68000 schrieb ein Byte nach { $address }, in die untere Hälfte eines LSPC-Registers. Der Chip ignoriert diesen Zugriff. Schreibe das ganze Register als 16-Bit-Wort.
# Context: Neo Geo Guest faults panel, title: the game changed or read colours while the picture was drawn. Room: ~48 characters.
debug-neo-fault-palette = Palettenzugriff während des Bildaufbaus
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address, $line the picture line. Room: a paragraph.
debug-neo-fault-palette-text = Der 68000 griff in Bildzeile { $line } auf das Paletten-RAM bei { $address } zu. Auf der Konsole kann die Farbe kurz auf dem Bildschirm aufblitzen. Aktualisiere die Palette in der vertikalen Austastlücke.
# Context: Neo Geo Guest faults panel, title: the game read an address where no hardware answers. Room: ~48 characters.
debug-neo-fault-open = Adresse ohne Antwort gelesen
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address. Room: a paragraph.
debug-neo-fault-open-text = Der 68000 las { $address }, wo kein Baustein antwortet. Emulatoren liefern dafür unterschiedliche Werte, und der Wert einer echten Konsole ist nicht bestätigt. Prüfe den Zeiger oder halte Kopien von Registern, die nur beschreibbar sind, im RAM.
