# SPDX-License-Identifier: MPL-2.0
### Master System.

# Context: Master System General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-sms-tv = Videonorm
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-pal = PAL
# Context: Master System Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-sms-fault-start = Prüfungen starten
# Context: Master System Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-sms-fault-stop = Prüfungen stoppen
# Context: Master System Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-sms-fault-clear = Meldungen löschen
# Context: Master System Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-sms-fault-hint = Starte die Prüfungen und führe das Spiel dann normal oder schrittweise aus, um Hardwarefehler zu finden.
# Context: Master System Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-sms-fault-coverage = Jede Regel behält eine Meldung und zählt Wiederholungen. Beim Stoppen werden die Meldungen verworfen.
# Context: Master System Guest faults panel: empty state while the detectors run. Room: one line.
debug-sms-fault-empty = Noch keine Meldungen.
# Context: Master System Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-sms-fault-copy = Prompt kopieren
# Context: Master System Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-sms-fault-pc = Z80-Befehl { $pc }
# Context: Master System Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-sms-fault-count = Vorkommen: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. The panel also serves the Game Gear. Room: a paragraph.
debug-sms-fault-prompt = Hilf mir, die Ursache für diese Meldung beim Master System oder Game Gear zu finden, und schlage bei Bedarf eine Änderung vor.
# Context: Master System Guest faults panel, title: the game sent data to the video chip too quickly. Room: ~48 characters.
debug-sms-fault-spacing = Daten zu schnell an den VDP gesendet
# Context: Master System Guest faults panel, description (also in the copied prompt): $line is a picture line; the other values are CPU cycle counts, with $bound the minimum Sega documents. VDP is the video chip. Room: a paragraph.
debug-sms-fault-spacing-text = In Bildzeile { $line } griff der Z80 nach { $measured } Takten erneut auf den Datenport des VDP zu. Sega dokumentiert mindestens { $bound }, solange das Bild gezeichnet wird. Kürzester gemessener Abstand: { $worst }. Echte Hardware kann die Daten verlieren. Übertrage sie in der vertikalen Austastlücke oder verlangsame die Schleife.
# Context: Master System Guest faults panel, title: the game changed colours while the picture was drawn. Room: ~48 characters.
debug-sms-fault-palette = Palette im sichtbaren Bild geändert
# Context: Master System Guest faults panel, description (also in the copied prompt): $line and $column are the position in the picture. Room: a paragraph.
debug-sms-fault-palette-text = In Bildzeile { $line }, etwa bei Pixel { $column }, schrieb der Z80 in den Farbspeicher. Laut Segas Handbuch zum Game Gear flackert das Bild, wenn die Palette beim Zeichnen beschrieben wird. Die Farbe wird gespeichert. Beschreibe die Palette in der vertikalen oder horizontalen Austastlücke.
# Context: Master System Guest faults panel, title: the game read an I/O port that no device on this console answers. Room: ~48 characters.
debug-sms-fault-port = Port ohne Antwort gelesen
# Context: Master System Guest faults panel, description (also in the copied prompt): $port is a hexadecimal port number such as $DE. $DC and $DD are port numbers, keep them. Room: a paragraph.
debug-sms-fault-port-text = Der Z80 las den E/A-Port { $port }, auf den in dieser Konsole kein Baustein antwortet. Der Wert hängt vom Konsolenmodell ab, das Spiel kann sich auf echter Hardware also anders verhalten. Lies die Controller über $DC und $DD.

# Context: Input for the SG-1000 Graphic Board, shown after its name in the cartridge menu. Room: ~26 characters.
control-sg-tablet-pen = Stift (Maus oder Touch)
