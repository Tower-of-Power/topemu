# SPDX-License-Identifier: MPL-2.0

# Context: Magnavox Odyssey debugger, signal view, heading. $line is the line in the field, from 0. The console draws four white shapes: two players, a ball and a wall. Room: ~40 characters.
debug-odyssey-line = Signale in Zeile { $line }
# Context: Magnavox Odyssey debugger, signal view, shown instead of the signals. The game card is the power switch. Room: a line.
debug-odyssey-no-power = Es steckt keine Karte, daher hat die Konsole keinen Strom.
# Context: Magnavox Odyssey debugger, signal view, column heading over the names of the four shapes. Room: ~12 characters.
debug-odyssey-shape = Form
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from left to right. Room: ~12 characters.
debug-odyssey-across = Waagerecht
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from top to bottom. Room: ~12 characters.
debug-odyssey-down = Senkrecht
# Context: Magnavox Odyssey debugger, signal view, column heading, where the shape starts and ends on the line, in microseconds. Room: ~16 characters.
debug-odyssey-place = In der Zeile
# Context: Magnavox Odyssey debugger, signal view, column heading, the first and last line of the shape. Room: ~12 characters.
debug-odyssey-lines = Zeilen
# Context: Magnavox Odyssey debugger, signal view, column heading, width in microseconds and height in lines. Room: ~12 characters.
debug-odyssey-size = Größe
# Context: Magnavox Odyssey debugger, signal view, column heading over On, Dark and Not on this card. Room: ~12 characters.
debug-odyssey-state = Zustand
# Context: Magnavox Odyssey debugger, signal view, name of a shape; $number is 1 or 2. Room: ~12 characters.
debug-odyssey-player = Spieler { $number }
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-ball = Ball
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-wall = Wand
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the console draws. Room: ~12 characters.
debug-odyssey-on = An
# Context: Magnavox Odyssey debugger, signal view, state of a shape that a game event or RESET put out. Room: ~12 characters.
debug-odyssey-dark = Dunkel
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the inserted card does not use. Room: ~24 characters.
debug-odyssey-not-on-card = Nicht auf dieser Karte
# Context: Magnavox Odyssey debugger, signal view, heading over a drawing of the video signal along one line. Room: ~24 characters.
debug-odyssey-output = Videoausgang
# Context: Magnavox Odyssey debugger, signal view, explains the drawing: the top bar is the signal, the four bars below are the shapes in the order of the table. Room: a line.
debug-odyssey-output-help = Oberster Balken: das Signal. Darunter ein Balken je Form in der Reihenfolge der Tabelle.
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-high = hoch
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-low = niedrig
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. English is the printed name of the knob that curves the ball: low is the knob of player 1, high that of player 2. Room: a line.
debug-odyssey-english = Flipflop für English: { $level }
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. This flip-flop turns the ball at the wall. Room: a line.
debug-odyssey-bounce = Flipflop des Balls: { $level }
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is active. Room: a line.
debug-odyssey-crowbar-on = Crowbar: hält ihre Formen bis RESET dunkel
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is not active. Room: a line.
debug-odyssey-crowbar-off = Crowbar: gelöst
# Context: Magnavox Odyssey debugger, signal view, two shapes overlap on this line. $first and $second are names of shapes. Room: a line.
debug-odyssey-contact = Kontakt: { $first } und { $second }
# Context: Magnavox Odyssey debugger, signal view, no two shapes overlap on this line. Room: a line.
debug-odyssey-no-contact = In dieser Zeile berühren sich keine Formen
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-1 = Karte 01: Table Tennis
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-1 =
    Table Tennis: nichts weiter.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-2 = Karte 02: Ski, Simon Says, Fun Zoo, Percepts
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-2 =
    Ski: eine Bildschirmfolie.
    Simon Says: eine Bildschirmfolie und 28 Karten.
    Fun Zoo: eine Bildschirmfolie und 28 Karten.
    Percepts: eine Bildschirmfolie und zwei Stapel mit je 15 Karten.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-3 = Karte 03: Tennis, Hockey, Football, Baseball, Soccer, Analogic, Brain Wave
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-3 =
    Tennis, Hockey und Analogic: je eine Bildschirmfolie.
    Football: eine Bildschirmfolie, ein Spielfeld, eine Anzeigetafel, Marker und Spielzugkarten. Für Laufspielzüge dient Karte 04.
    Baseball: eine Bildschirmfolie, ein Spielbrett, eine Anzeigetafel, 26 Aufstellungskarten, 10 Power-Karten, 10 Big-Break-Karten, 12 Läufermarker und Würfel.
    Brain Wave: eine Bildschirmfolie, ein Spielbrett, 96 Plättchen, zwei Speicherleisten, Marker und Würfel.
    Soccer: eine Bildschirmfolie. Verwendet auch Karte 05.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-4 = Karte 04: Cat and Mouse, Haunted House, Football, Invasion, Win
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-4 =
    Cat and Mouse: eine Bildschirmfolie.
    Haunted House: eine Bildschirmfolie, 30 Hinweiskarten und 13 Karten mit geheimen Botschaften.
    Football: für Laufspielzüge. Der Rest steht bei Karte 03.
    Invasion: eine Bildschirmfolie, ein Spielbrett, 40 Beutekarten, 300 Armeemarker, Chips und Würfel. Verwendet auch die Karten 05 und 06.
    Win: eine Bildschirmfolie, 45 Karten, vier Tafeln und Wachsstifte.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-5 = Karte 05: Submarine, Wipeout, Soccer, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-5 =
    Submarine: eine Bildschirmfolie.
    Wipeout: eine Bildschirmfolie, ein Spielbrett, 25 Boxenstoppkarten und vier Autos.
    Soccer und Invasion wechseln im Spiel zu dieser Karte. Siehe Karten 03 und 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-6 = Karte 06: Roulette, States, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-6 =
    Roulette: eine Bildschirmfolie, ein Wettbrett, Chips und Spielgeld.
    States: eine Bildschirmfolie, 50 Karten, eine Lernkarte und ein Antwortheft.
    Invasion wechselt im Spiel zu dieser Karte. Siehe Karte 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-7 = Karte 07: Volleyball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-7 =
    Volleyball: eine Bildschirmfolie.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-8 = Karte 08: Handball, Basketball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-8 =
    Handball: eine Bildschirmfolie.
    Basketball: eine Bildschirmfolie und eine Anzeigetafel.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-9 = Karte 09: Shootout, Dogfight, Prehistoric Safari
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-9 =
    Shootout, Dogfight und Prehistoric Safari: das Lichtgewehr und je eine Bildschirmfolie.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-10 = Karte 10: Shooting Gallery
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-10 =
    Shooting Gallery: das Lichtgewehr und eine Bildschirmfolie.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the card was planned and never sold. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-11 = Karte 11: nie verkauft
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-11 =
    Für Basketball geplant, das dann mit Karte 08 verkauft wurde.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-12 = Karte 12: Interplanetary Voyage
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-12 =
    Interplanetary Voyage: eine Bildschirmfolie, ein Spielbrett, 40 Missionskarten, 72 Wissenskarten, vier Raumschiffe und Botschaftschips.
# Context: Magnavox Odyssey setting: which version of the console's circuit board is used. Room: ~28 characters.
option-odyssey-run = Platine
    .help = Die Version der Konsole. Sie ändert Tempo und Größe des Balls und gilt ab dem nächsten Spielstart.
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-2 = BLAK, zweite Serie (1973)
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-1 = BLAK, erste Serie (1972)
# Context: Magnavox Odyssey circuit board choice. BK12 is the name printed on the board. Room: ~28 characters.
option-odyssey-run-bk12 = BK12 (1974)
# Context: Magnavox Odyssey setting: whether the picture stays still from top to bottom. Vertical hold is the name of this knob on old televisions. Room: ~28 characters.
option-odyssey-vertical = Bildfang
    .help = Ein ruhiges Bild oder eines, das wie bei den ersten Konsolen langsam wandern kann. Gilt ab dem nächsten Spielstart.
# Context: Magnavox Odyssey vertical hold choice: the picture does not move. Room: ~28 characters.
option-odyssey-vertical-locked = Ruhig
# Context: Magnavox Odyssey vertical hold choice: the picture may drift slowly. Room: ~28 characters.
option-odyssey-vertical-free = Freilaufend

# Context: Controls, Odyssey player knob that positions the player from left to right. Room: ~20 characters.
control-odyssey-control-horizontal = Waagerecht
# Context: Controls, Odyssey player knob that positions the player from top to bottom. Room: ~20 characters.
control-odyssey-control-vertical = Senkrecht
# Context: Controls, Odyssey knob marked ENGLISH, which sets ball height. Keep the printed name. Room: ~20 characters.
control-odyssey-control-english = English
# Context: Controls, RESET on the Odyssey player unit serves the ball. Room: ~16 characters.
control-odyssey-control-reset = Reset
# Context: Controls and Console controls, Odyssey ball speed knob. Room: ~20 characters.
control-odyssey-console-speed = Geschwindigkeit
# Context: Controls and Console controls, Odyssey knob that positions the wall. Room: ~20 characters.
control-odyssey-console-center = Mitte
# Context: Controls, trigger on the Odyssey light rifle. Room: ~18 characters.
control-odyssey-rifle-trigger = Abzug
# Context: Controls, pump action on the Odyssey light rifle to bring back the target. Room: ~18 characters.
control-odyssey-rifle-pump = Nachladen
# Context: Controls, light seen by the Odyssey rifle at the mouse pointer. Room: ~18 characters.
control-odyssey-rifle-light = Licht
# Context: Controls, heading for the Odyssey jack that takes the rifle. Room: ~24 characters.
settings-odyssey-accessory = Zubehöranschluss
# Context: Odyssey Controls page, default gamepad layout and the purpose of the ENGLISH knob and RESET button. Room: three lines.
settings-odyssey-controls = Jeder Spieler kann ein Gamepad verwenden. Standardmäßig bewegst du deine Figur mit dem linken Stick und steuerst die Ballhöhe (English) mit dem rechten. Drücke zum Aufschlag Reset.
# Context: Odyssey status bar, after the name of the console board. The game card is part of the build. Room: ~18 characters.
shell-board-source-odyssey = Integrierte Karte
# Context: Odyssey status bar tooltip, how to use a personal image of a screen sheet. Use the Screen overlay menu name. Room: two lines.
shell-board-source-odyssey-description = Mit Bildschirmfolie kannst du ein eigenes Bild über das Spiel legen.
# Context: Odyssey status bar tooltip for a card that powers the light rifle. Pump is the name of the control. Room: two lines.
shell-odyssey-rifle = Das Lichtgewehr ist angeschlossen. Ziele und schieße mit der Maus. Nach einem Treffer holst du das Ziel mit Nachladen zurück.
