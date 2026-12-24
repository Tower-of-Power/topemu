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
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-2 = Karte 02: Ski, Simon Says, Fun Zoo, Percepts
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-3 = Karte 03: Tennis, Hockey, Football, Baseball, Soccer, Analogic, Brain Wave
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-4 = Karte 04: Cat and Mouse, Haunted House, Football, Invasion, Win
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-5 = Karte 05: Submarine, Wipeout, Soccer, Invasion
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-6 = Karte 06: Roulette, States, Invasion
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-7 = Karte 07: Volleyball
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-8 = Karte 08: Handball, Basketball
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-9 = Karte 09: Shootout, Dogfight, Prehistoric Safari
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-10 = Karte 10: Shooting Gallery
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the card was planned and never sold. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-11 = Karte 11: nie verkauft
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-12 = Karte 12: Interplanetary Voyage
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
