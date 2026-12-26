# SPDX-License-Identifier: MPL-2.0

# Context: Magnavox Odyssey debugger, signal view, heading. $line is the line in the field, from 0. The console draws four white shapes: two players, a ball and a wall. Room: ~40 characters.
debug-odyssey-line = Señales en la línea { $line }
# Context: Magnavox Odyssey debugger, signal view, shown instead of the signals. The game card is the power switch. Room: a line.
debug-odyssey-no-power = No hay tarjeta, así que la consola no tiene corriente.
# Context: Magnavox Odyssey debugger, signal view, column heading over the names of the four shapes. Room: ~12 characters.
debug-odyssey-shape = Figura
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from left to right. Room: ~12 characters.
debug-odyssey-across = Horizontal
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from top to bottom. Room: ~12 characters.
debug-odyssey-down = Vertical
# Context: Magnavox Odyssey debugger, signal view, column heading, where the shape starts and ends on the line, in microseconds. Room: ~16 characters.
debug-odyssey-place = En la línea
# Context: Magnavox Odyssey debugger, signal view, column heading, the first and last line of the shape. Room: ~12 characters.
debug-odyssey-lines = Líneas
# Context: Magnavox Odyssey debugger, signal view, column heading, width in microseconds and height in lines. Room: ~12 characters.
debug-odyssey-size = Tamaño
# Context: Magnavox Odyssey debugger, signal view, column heading over On, Dark and Not on this card. Room: ~12 characters.
debug-odyssey-state = Estado
# Context: Magnavox Odyssey debugger, signal view, name of a shape; $number is 1 or 2. Room: ~12 characters.
debug-odyssey-player = Jugador { $number }
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-ball = Pelota
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-wall = Pared
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the console draws. Room: ~12 characters.
debug-odyssey-on = Encendida
# Context: Magnavox Odyssey debugger, signal view, state of a shape that a game event or RESET put out. Room: ~12 characters.
debug-odyssey-dark = Apagada
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the inserted card does not use. Room: ~24 characters.
debug-odyssey-not-on-card = No está en esta tarjeta
# Context: Magnavox Odyssey debugger, signal view, heading over a drawing of the video signal along one line. Room: ~24 characters.
debug-odyssey-output = Salida de vídeo
# Context: Magnavox Odyssey debugger, signal view, explains the drawing: the top bar is the signal, the four bars below are the shapes in the order of the table. Room: a line.
debug-odyssey-output-help = Barra superior: la señal. Debajo, una barra por figura en el orden de la tabla.
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-high = alto
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-low = bajo
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. English is the printed name of the knob that curves the ball: low is the knob of player 1, high that of player 2. Room: a line.
debug-odyssey-english = Biestable de English: { $level }
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. This flip-flop turns the ball at the wall. Room: a line.
debug-odyssey-bounce = Biestable de la pelota: { $level }
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is active. Room: a line.
debug-odyssey-crowbar-on = Crowbar: mantiene apagadas sus figuras hasta RESET
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is not active. Room: a line.
debug-odyssey-crowbar-off = Crowbar: liberado
# Context: Magnavox Odyssey debugger, signal view, two shapes overlap on this line. $first and $second are names of shapes. Room: a line.
debug-odyssey-contact = Contacto: { $first } y { $second }
# Context: Magnavox Odyssey debugger, signal view, no two shapes overlap on this line. Room: a line.
debug-odyssey-no-contact = Ninguna figura se toca en esta línea
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-1 = Tarjeta 01: Table Tennis
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-1 =
    Table Tennis: nada más.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-2 = Tarjeta 02: Ski, Simon Says, Fun Zoo, Percepts
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-2 =
    Ski: una lámina para la pantalla.
    Simon Says: una lámina para la pantalla y 28 cartas.
    Fun Zoo: una lámina para la pantalla y 28 cartas.
    Percepts: una lámina para la pantalla y dos mazos de 15 cartas.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-3 = Tarjeta 03: Tennis, Hockey, Football, Baseball, Soccer, Analogic, Brain Wave
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-3 =
    Tennis, Hockey y Analogic: una lámina para la pantalla cada uno.
    Football: una lámina para la pantalla, un tablero de campo, un marcador, fichas y cartas de jugadas. La tarjeta 04 sirve para las carreras.
    Baseball: una lámina para la pantalla, un tablero, un marcador, 26 cartas de alineación, 10 cartas Power, 10 cartas Big Break, 12 fichas de corredores y dados.
    Brain Wave: una lámina para la pantalla, un tablero, 96 piezas, dos bancos de memoria, marcadores y dados.
    Soccer: una lámina para la pantalla. También usa la tarjeta 05.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-4 = Tarjeta 04: Cat and Mouse, Haunted House, Football, Invasion, Win
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-4 =
    Cat and Mouse: una lámina para la pantalla.
    Haunted House: una lámina para la pantalla, 30 cartas de pistas y 13 de mensajes secretos.
    Football: para las carreras. El resto está en la tarjeta 03.
    Invasion: una lámina para la pantalla, un tablero, 40 cartas de botín, 300 fichas de ejército, fichas y dados. También usa las tarjetas 05 y 06.
    Win: una lámina para la pantalla, 45 cartas, cuatro pizarras y ceras de colores.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-5 = Tarjeta 05: Submarine, Wipeout, Soccer, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-5 =
    Submarine: una lámina para la pantalla.
    Wipeout: una lámina para la pantalla, un tablero, 25 cartas de boxes y cuatro coches.
    Soccer e Invasion cambian a esta tarjeta durante la partida. Consulta las tarjetas 03 y 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-6 = Tarjeta 06: Roulette, States, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-6 =
    Roulette: una lámina para la pantalla, un tablero de apuestas, fichas y dinero de juguete.
    States: una lámina para la pantalla, 50 cartas, un mapa de estudio y un cuaderno de respuestas.
    Invasion cambia a esta tarjeta durante la partida. Consulta la tarjeta 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-7 = Tarjeta 07: Volleyball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-7 =
    Volleyball: una lámina para la pantalla.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-8 = Tarjeta 08: Handball, Basketball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-8 =
    Handball: una lámina para la pantalla.
    Basketball: una lámina para la pantalla y un marcador.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-9 = Tarjeta 09: Shootout, Dogfight, Prehistoric Safari
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-9 =
    Shootout, Dogfight y Prehistoric Safari: el rifle de luz y una lámina para la pantalla cada uno.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-10 = Tarjeta 10: Shooting Gallery
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-10 =
    Shooting Gallery: el rifle de luz y una lámina para la pantalla.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the card was planned and never sold. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-11 = Tarjeta 11: nunca se vendió
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-11 =
    Prevista para Basketball, que al final se vendió con la tarjeta 08.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-12 = Tarjeta 12: Interplanetary Voyage
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-12 =
    Interplanetary Voyage: una lámina para la pantalla, un tablero, 40 cartas de misión, 72 de conocimientos, cuatro naves y fichas de mensajes.
# Context: Magnavox Odyssey setting: which version of the console's circuit board is used. Room: ~28 characters.
option-odyssey-run = Placa
    .help = La versión de la consola. Cambia la velocidad y el tamaño de la pelota, y se aplica la próxima vez que empiece el juego.
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-2 = BLAK, segunda serie (1973)
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-1 = BLAK, primera serie (1972)
# Context: Magnavox Odyssey circuit board choice. BK12 is the name printed on the board. Room: ~28 characters.
option-odyssey-run-bk12 = BK12 (1974)
# Context: Magnavox Odyssey setting: whether the picture stays still from top to bottom. Vertical hold is the name of this knob on old televisions. Room: ~28 characters.
option-odyssey-vertical = Ajuste vertical
    .help = Una imagen fija, o una que puede desplazarse despacio como en las primeras consolas. Se aplica la próxima vez que empiece el juego.
# Context: Magnavox Odyssey vertical hold choice: the picture does not move. Room: ~28 characters.
option-odyssey-vertical-locked = Fija
# Context: Magnavox Odyssey vertical hold choice: the picture may drift slowly. Room: ~28 characters.
option-odyssey-vertical-free = Libre

# Context: Controls, Odyssey player knob that positions the player from left to right. Room: ~20 characters.
control-odyssey-control-horizontal = Horizontal
# Context: Controls, Odyssey player knob that positions the player from top to bottom. Room: ~20 characters.
control-odyssey-control-vertical = Vertical
# Context: Controls, Odyssey knob marked ENGLISH, which sets ball height. Keep the printed name. Room: ~20 characters.
control-odyssey-control-english = English
# Context: Controls, RESET on the Odyssey player unit serves the ball. Room: ~16 characters.
control-odyssey-control-reset = Reset
# Context: Controls and Console controls, Odyssey ball speed knob. Room: ~20 characters.
control-odyssey-console-speed = Velocidad
# Context: Controls and Console controls, Odyssey knob that positions the wall. Room: ~20 characters.
control-odyssey-console-center = Centro
# Context: Controls, trigger on the Odyssey light rifle. Room: ~18 characters.
control-odyssey-rifle-trigger = Gatillo
# Context: Controls, pump action on the Odyssey light rifle to bring back the target. Room: ~18 characters.
control-odyssey-rifle-pump = Recargar
# Context: Controls, light seen by the Odyssey rifle at the mouse pointer. Room: ~18 characters.
control-odyssey-rifle-light = Luz
# Context: Controls, heading for the Odyssey jack that takes the rifle. Room: ~24 characters.
settings-odyssey-accessory = Toma de accesorios
# Context: Odyssey Controls page, default gamepad layout and the purpose of the ENGLISH knob and RESET button. Room: three lines.
settings-odyssey-controls = Cada jugador puede usar un mando. De forma predeterminada, el stick izquierdo mueve al jugador y el derecho ajusta la altura de la pelota (English). Pulsa Reset para sacar.
# Context: Odyssey status bar, after the name of the console board. The game card is part of the build. Room: ~18 characters.
shell-board-source-odyssey = Tarjeta integrada
# Context: Odyssey status bar tooltip, how to use a personal image of a screen sheet. Use the Screen overlay menu name. Room: two lines.
shell-board-source-odyssey-description = Usa Lámina de pantalla para superponer tu propia imagen a la del juego.
# Context: Odyssey status bar tooltip for a card that powers the light rifle. Pump is the name of the control. Room: two lines.
shell-odyssey-rifle = El rifle está conectado. Apunta y dispara con el ratón. Tras acertar, usa Recargar para que el blanco vuelva a aparecer.
