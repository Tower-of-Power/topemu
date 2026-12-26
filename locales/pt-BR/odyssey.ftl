# SPDX-License-Identifier: MPL-2.0

# Context: Magnavox Odyssey debugger, signal view, heading. $line is the line in the field, from 0. The console draws four white shapes: two players, a ball and a wall. Room: ~40 characters.
debug-odyssey-line = Sinais na linha { $line }
# Context: Magnavox Odyssey debugger, signal view, shown instead of the signals. The game card is the power switch. Room: a line.
debug-odyssey-no-power = Não há cartão, por isso o console está sem energia.
# Context: Magnavox Odyssey debugger, signal view, column heading over the names of the four shapes. Room: ~12 characters.
debug-odyssey-shape = Forma
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from left to right. Room: ~12 characters.
debug-odyssey-across = Horizontal
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from top to bottom. Room: ~12 characters.
debug-odyssey-down = Vertical
# Context: Magnavox Odyssey debugger, signal view, column heading, where the shape starts and ends on the line, in microseconds. Room: ~16 characters.
debug-odyssey-place = Na linha
# Context: Magnavox Odyssey debugger, signal view, column heading, the first and last line of the shape. Room: ~12 characters.
debug-odyssey-lines = Linhas
# Context: Magnavox Odyssey debugger, signal view, column heading, width in microseconds and height in lines. Room: ~12 characters.
debug-odyssey-size = Tamanho
# Context: Magnavox Odyssey debugger, signal view, column heading over On, Dark and Not on this card. Room: ~12 characters.
debug-odyssey-state = Estado
# Context: Magnavox Odyssey debugger, signal view, name of a shape; $number is 1 or 2. Room: ~12 characters.
debug-odyssey-player = Jogador { $number }
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-ball = Bola
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-wall = Parede
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the console draws. Room: ~12 characters.
debug-odyssey-on = Acesa
# Context: Magnavox Odyssey debugger, signal view, state of a shape that a game event or RESET put out. Room: ~12 characters.
debug-odyssey-dark = Apagada
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the inserted card does not use. Room: ~24 characters.
debug-odyssey-not-on-card = Não está neste cartão
# Context: Magnavox Odyssey debugger, signal view, heading over a drawing of the video signal along one line. Room: ~24 characters.
debug-odyssey-output = Saída de vídeo
# Context: Magnavox Odyssey debugger, signal view, explains the drawing: the top bar is the signal, the four bars below are the shapes in the order of the table. Room: a line.
debug-odyssey-output-help = Barra de cima: o sinal. Abaixo, uma barra para cada forma, na ordem da tabela.
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-high = alto
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-low = baixo
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. English is the printed name of the knob that curves the ball: low is the knob of player 1, high that of player 2. Room: a line.
debug-odyssey-english = Flip-flop do English: { $level }
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. This flip-flop turns the ball at the wall. Room: a line.
debug-odyssey-bounce = Flip-flop da bola: { $level }
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is active. Room: a line.
debug-odyssey-crowbar-on = Crowbar: mantém suas formas apagadas até o RESET
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is not active. Room: a line.
debug-odyssey-crowbar-off = Crowbar: liberado
# Context: Magnavox Odyssey debugger, signal view, two shapes overlap on this line. $first and $second are names of shapes. Room: a line.
debug-odyssey-contact = Contato: { $first } e { $second }
# Context: Magnavox Odyssey debugger, signal view, no two shapes overlap on this line. Room: a line.
debug-odyssey-no-contact = Nenhuma forma se toca nesta linha
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-1 = Cartão 01: Table Tennis
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-1 =
    Table Tennis: nada mais.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-2 = Cartão 02: Ski, Simon Says, Fun Zoo, Percepts
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-2 =
    Ski: uma película de tela.
    Simon Says: uma película de tela e 28 cartas.
    Fun Zoo: uma película de tela e 28 cartas.
    Percepts: uma película de tela e dois baralhos de 15 cartas.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-3 = Cartão 03: Tennis, Hockey, Football, Baseball, Soccer, Analogic, Brain Wave
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-3 =
    Tennis, Hockey e Analogic: uma película de tela para cada um.
    Football: uma película de tela, um tabuleiro de campo, um placar, fichas e cartas de jogadas. O cartão 04 serve para as corridas.
    Baseball: uma película de tela, um tabuleiro, um placar, 26 cartas de escalação, 10 cartas Power, 10 cartas Big Break, 12 fichas de corredores e dados.
    Brain Wave: uma película de tela, um tabuleiro, 96 peças, dois bancos de memória, marcadores e dados.
    Soccer: uma película de tela. Também usa o cartão 05.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-4 = Cartão 04: Cat and Mouse, Haunted House, Football, Invasion, Win
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-4 =
    Cat and Mouse: uma película de tela.
    Haunted House: uma película de tela, 30 cartas de pistas e 13 de mensagens secretas.
    Football: para as corridas. O resto está no cartão 03.
    Invasion: uma película de tela, um tabuleiro, 40 cartas de tesouro, 300 fichas de exército, fichas e dados. Também usa os cartões 05 e 06.
    Win: uma película de tela, 45 cartas, quatro lousas e giz de cera.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-5 = Cartão 05: Submarine, Wipeout, Soccer, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-5 =
    Submarine: uma película de tela.
    Wipeout: uma película de tela, um tabuleiro, 25 cartas de pit stop e quatro carros.
    Soccer e Invasion mudam para este cartão durante a partida. Veja os cartões 03 e 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-6 = Cartão 06: Roulette, States, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-6 =
    Roulette: uma película de tela, um tabuleiro de apostas, fichas e dinheiro de brinquedo.
    States: uma película de tela, 50 cartas, um mapa de estudo e um caderno de respostas.
    Invasion muda para este cartão durante a partida. Veja o cartão 04.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-7 = Cartão 07: Volleyball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-7 =
    Volleyball: uma película de tela.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-8 = Cartão 08: Handball, Basketball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-8 =
    Handball: uma película de tela.
    Basketball: uma película de tela e um placar.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-9 = Cartão 09: Shootout, Dogfight, Prehistoric Safari
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-9 =
    Shootout, Dogfight e Prehistoric Safari: o rifle de luz e uma película de tela para cada um.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-10 = Cartão 10: Shooting Gallery
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-10 =
    Shooting Gallery: o rifle de luz e uma película de tela.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the card was planned and never sold. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-11 = Cartão 11: nunca vendido
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-11 =
    Planejado para Basketball, que acabou vendido com o cartão 08.
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-12 = Cartão 12: Interplanetary Voyage
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-12 =
    Interplanetary Voyage: uma película de tela, um tabuleiro, 40 cartas de missão, 72 de conhecimento, quatro naves e fichas de mensagem.
# Context: Magnavox Odyssey setting: which version of the console's circuit board is used. Room: ~28 characters.
option-odyssey-run = Placa
    .help = A versão do console. Muda a velocidade e o tamanho da bola e vale na próxima vez que o jogo começar.
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-2 = BLAK, segunda série (1973)
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-1 = BLAK, primeira série (1972)
# Context: Magnavox Odyssey circuit board choice. BK12 is the name printed on the board. Room: ~28 characters.
option-odyssey-run-bk12 = BK12 (1974)
# Context: Magnavox Odyssey setting: whether the picture stays still from top to bottom. Vertical hold is the name of this knob on old televisions. Room: ~28 characters.
option-odyssey-vertical = Ajuste vertical
    .help = Uma imagem firme, ou uma que pode deslizar devagar como nos primeiros consoles. Vale na próxima vez que o jogo começar.
# Context: Magnavox Odyssey vertical hold choice: the picture does not move. Room: ~28 characters.
option-odyssey-vertical-locked = Firme
# Context: Magnavox Odyssey vertical hold choice: the picture may drift slowly. Room: ~28 characters.
option-odyssey-vertical-free = Livre

# Context: Controls, Odyssey player knob that positions the player from left to right. Room: ~20 characters.
control-odyssey-control-horizontal = Horizontal
# Context: Controls, Odyssey player knob that positions the player from top to bottom. Room: ~20 characters.
control-odyssey-control-vertical = Vertical
# Context: Controls, Odyssey knob marked ENGLISH, which sets ball height. Keep the printed name. Room: ~20 characters.
control-odyssey-control-english = English
# Context: Controls, RESET on the Odyssey player unit serves the ball. Room: ~16 characters.
control-odyssey-control-reset = Reset
# Context: Controls and Console controls, Odyssey ball speed knob. Room: ~20 characters.
control-odyssey-console-speed = Velocidade
# Context: Controls and Console controls, Odyssey knob that positions the wall. Room: ~20 characters.
control-odyssey-console-center = Centro
# Context: Controls, trigger on the Odyssey light rifle. Room: ~18 characters.
control-odyssey-rifle-trigger = Gatilho
# Context: Controls, pump action on the Odyssey light rifle to bring back the target. Room: ~18 characters.
control-odyssey-rifle-pump = Recarregar
# Context: Controls, light seen by the Odyssey rifle at the mouse pointer. Room: ~18 characters.
control-odyssey-rifle-light = Luz
# Context: Controls, heading for the Odyssey jack that takes the rifle. Room: ~24 characters.
settings-odyssey-accessory = Porta de acessórios
# Context: Odyssey Controls page, default gamepad layout and the purpose of the ENGLISH knob and RESET button. Room: three lines.
settings-odyssey-controls = Cada jogador pode usar um controle. Por padrão, o analógico esquerdo move o jogador e o direito ajusta a altura da bola (English). Pressione Reset para sacar.
# Context: Odyssey status bar, after the name of the console board. The game card is part of the build. Room: ~18 characters.
shell-board-source-odyssey = Cartão integrado
# Context: Odyssey status bar tooltip, how to use a personal image of a screen sheet. Use the Screen overlay menu name. Room: two lines.
shell-board-source-odyssey-description = Use Película de tela para sobrepor uma imagem sua à do jogo.
# Context: Odyssey status bar tooltip for a card that powers the light rifle. Pump is the name of the control. Room: two lines.
shell-odyssey-rifle = O rifle está conectado. Mire e dispare com o mouse. Após acertar, use Recarregar para fazer o alvo reaparecer.
