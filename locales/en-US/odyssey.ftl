# SPDX-License-Identifier: MPL-2.0

# Context: Magnavox Odyssey debugger, signal view, heading. $line is the line in the field, from 0. The console draws four white shapes: two players, a ball and a wall. Room: ~40 characters.
debug-odyssey-line = Signals on line { $line }
# Context: Magnavox Odyssey debugger, signal view, shown instead of the signals. The game card is the power switch. Room: a line.
debug-odyssey-no-power = There is no card, so the console has no power.
# Context: Magnavox Odyssey debugger, signal view, column heading over the names of the four shapes. Room: ~12 characters.
debug-odyssey-shape = Shape
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from left to right. Room: ~12 characters.
debug-odyssey-across = Across
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from top to bottom. Room: ~12 characters.
debug-odyssey-down = Down
# Context: Magnavox Odyssey debugger, signal view, column heading, where the shape starts and ends on the line, in microseconds. Room: ~16 characters.
debug-odyssey-place = On the line
# Context: Magnavox Odyssey debugger, signal view, column heading, the first and last line of the shape. Room: ~12 characters.
debug-odyssey-lines = Lines
# Context: Magnavox Odyssey debugger, signal view, column heading, width in microseconds and height in lines. Room: ~12 characters.
debug-odyssey-size = Size
# Context: Magnavox Odyssey debugger, signal view, column heading over On, Dark and Not on this card. Room: ~12 characters.
debug-odyssey-state = State
# Context: Magnavox Odyssey debugger, signal view, name of a shape; $number is 1 or 2. Room: ~12 characters.
debug-odyssey-player = Player { $number }
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-ball = Ball
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-wall = Wall
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the console draws. Room: ~12 characters.
debug-odyssey-on = On
# Context: Magnavox Odyssey debugger, signal view, state of a shape that a game event or RESET put out. Room: ~12 characters.
debug-odyssey-dark = Dark
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the inserted card does not use. Room: ~24 characters.
debug-odyssey-not-on-card = Not on this card
# Context: Magnavox Odyssey debugger, signal view, heading over a drawing of the video signal along one line. Room: ~24 characters.
debug-odyssey-output = Video output
# Context: Magnavox Odyssey debugger, signal view, explains the drawing: the top bar is the signal, the four bars below are the shapes in the order of the table. Room: a line.
debug-odyssey-output-help = Top bar: the signal. Below it, one bar for each shape in the order of the table.
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-high = high
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-low = low
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. English is the printed name of the knob that curves the ball: low is the knob of player 1, high that of player 2. Room: a line.
debug-odyssey-english = English flip-flop: { $level }
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. This flip-flop turns the ball at the wall. Room: a line.
debug-odyssey-bounce = Ball flip-flop: { $level }
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is active. Room: a line.
debug-odyssey-crowbar-on = Crowbar: holds its shapes dark until RESET
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is not active. Room: a line.
debug-odyssey-crowbar-off = Crowbar: released
# Context: Magnavox Odyssey debugger, signal view, two shapes overlap on this line. $first and $second are names of shapes. Room: a line.
debug-odyssey-contact = { $first } touches { $second }
# Context: Magnavox Odyssey debugger, signal view, no two shapes overlap on this line. Room: a line.
debug-odyssey-no-contact = No shapes touch on this line
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-1 = Card 01: Table Tennis
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-1 =
    Table Tennis: nothing else.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-2 = Card 02: Ski, Simon Says, Fun Zoo, Percepts
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-2 =
    Ski: a screen sheet.
    Simon Says: a screen sheet and 28 cards.
    Fun Zoo: a screen sheet and 28 cards.
    Percepts: a screen sheet and two decks of 15 cards.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-3 = Card 03: Tennis, Hockey, Football, Baseball, Soccer, Analogic, Brain Wave
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-3 =
    Tennis, Hockey and Analogic: a screen sheet for each.
    Football: a screen sheet, a field board, a scoreboard, tokens and play cards. Card 04 is for running plays.
    Baseball: a screen sheet, a board, a scoreboard, 26 line-up cards, 10 Power cards, 10 Big Break cards, 12 runner tokens and dice.
    Brain Wave: a screen sheet, a board, 96 tiles, two memory banks, markers and dice.
    Soccer: a screen sheet. It also uses card 05.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-4 = Card 04: Cat and Mouse, Haunted House, Football, Invasion, Win
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-4 =
    Cat and Mouse: a screen sheet.
    Haunted House: a screen sheet, 30 clue cards and 13 secret message cards.
    Football: used for running plays. The rest is under card 03.
    Invasion: a screen sheet, a board, 40 loot cards, 300 army tokens, chips and dice. It also uses cards 05 and 06.
    Win: a screen sheet, 45 cards, four slates and crayons.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-5 = Card 05: Submarine, Wipeout, Soccer, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-5 =
    Submarine: a screen sheet.
    Wipeout: a screen sheet, a board, 25 pit stop cards and four cars.
    Soccer and Invasion change to this card during play. See cards 03 and 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-6 = Card 06: Roulette, States, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-6 =
    Roulette: a screen sheet, a betting board, chips and play money.
    States: a screen sheet, 50 cards, a study map and an answer folder.
    Invasion changes to this card during play. See card 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-7 = Card 07: Volleyball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-7 =
    Volleyball: a screen sheet.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-8 = Card 08: Handball, Basketball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-8 =
    Handball: a screen sheet.
    Basketball: a screen sheet and a scoreboard.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-9 = Card 09: Shootout, Dogfight, Prehistoric Safari
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-9 =
    Shootout, Dogfight and Prehistoric Safari: the light rifle and a screen sheet for each.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-10 = Card 10: Shooting Gallery
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-10 =
    Shooting Gallery: the light rifle and a screen sheet.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the card was planned and never sold. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-11 = Card 11: never sold
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-11 =
    Planned for Basketball, which was sold with card 08 instead.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-12 = Card 12: Interplanetary Voyage
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-12 =
    Interplanetary Voyage: a screen sheet, a board, 40 mission cards, 72 knowledge cards, four spaceships and message chips.
# Context: Magnavox Odyssey setting: which version of the console's circuit board is used. Room: ~28 characters.
option-odyssey-run = Circuit board
    .help = The version of the console. It changes the speed and size of the ball, and starts with the next game.
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-2 = BLAK, second run (1973)
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-1 = BLAK, first run (1972)
# Context: Magnavox Odyssey circuit board choice. BK12 is the name printed on the board. Room: ~28 characters.
option-odyssey-run-bk12 = BK12 (1974)
# Context: Magnavox Odyssey setting: whether the picture stays still from top to bottom. Vertical hold is the name of this knob on old televisions. Room: ~28 characters.
option-odyssey-vertical = Vertical hold
    .help = A steady picture, or one that may drift slowly as on the first consoles. It starts with the next game.
# Context: Magnavox Odyssey vertical hold choice: the picture does not move. Room: ~28 characters.
option-odyssey-vertical-locked = Steady
# Context: Magnavox Odyssey vertical hold choice: the picture may drift slowly. Room: ~28 characters.
option-odyssey-vertical-free = Free-running

# Context: Controls, Odyssey player knob that positions the player from left to right. Room: ~20 characters.
control-odyssey-control-horizontal = Horizontal
# Context: Controls, Odyssey player knob that positions the player from top to bottom. Room: ~20 characters.
control-odyssey-control-vertical = Vertical
# Context: Controls, Odyssey knob marked ENGLISH, which sets ball height. Keep the printed name. Room: ~20 characters.
control-odyssey-control-english = English
# Context: Controls, RESET on the Odyssey player unit serves the ball. Room: ~16 characters.
control-odyssey-control-reset = Reset
# Context: Controls and Console controls, Odyssey ball speed knob. Room: ~20 characters.
control-odyssey-console-speed = Speed
# Context: Controls and Console controls, Odyssey knob that positions the wall. Room: ~20 characters.
control-odyssey-console-center = Center
# Context: Controls, trigger on the Odyssey light rifle. Room: ~18 characters.
control-odyssey-rifle-trigger = Trigger
# Context: Controls, pump action on the Odyssey light rifle to bring back the target. Room: ~18 characters.
control-odyssey-rifle-pump = Pump
# Context: Controls, light seen by the Odyssey rifle at the mouse pointer. Room: ~18 characters.
control-odyssey-rifle-light = Light
# Context: Controls, heading for the Odyssey jack that takes the rifle. Room: ~24 characters.
settings-odyssey-accessory = Accessory jack
# Context: Odyssey Controls page, default gamepad layout and the purpose of the ENGLISH knob and RESET button. Room: three lines.
settings-odyssey-controls = Each player can use a gamepad. By default, the left stick moves your player and the right stick adjusts ball height (English). Press Reset to serve.
# Context: Odyssey status bar, after the name of the console board. The game card is part of the build. Room: ~18 characters.
shell-board-source-odyssey = Built-in card
# Context: Odyssey status bar tooltip, how to use a personal image of a screen sheet. Use the Screen overlay menu name. Room: two lines.
shell-board-source-odyssey-description = Use Screen overlay to place your own image over the picture.
# Context: Odyssey status bar tooltip for a card that powers the light rifle. Pump is the name of the control. Room: two lines.
shell-odyssey-rifle = The rifle is connected. Aim and fire with the mouse. Use Pump after a hit to bring the target back.
