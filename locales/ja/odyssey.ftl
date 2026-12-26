# SPDX-License-Identifier: MPL-2.0

# Context: Magnavox Odyssey debugger, signal view, heading. $line is the line in the field, from 0. The console draws four white shapes: two players, a ball and a wall. Room: ~40 characters.
debug-odyssey-line = ライン { $line } の信号
# Context: Magnavox Odyssey debugger, signal view, shown instead of the signals. The game card is the power switch. Room: a line.
debug-odyssey-no-power = カードがないため、本体に電源が入っていません。
# Context: Magnavox Odyssey debugger, signal view, column heading over the names of the four shapes. Room: ~12 characters.
debug-odyssey-shape = 図形
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from left to right. Room: ~12 characters.
debug-odyssey-across = 横
# Context: Magnavox Odyssey debugger, signal view, column heading, the voltage that places the shape from top to bottom. Room: ~12 characters.
debug-odyssey-down = 縦
# Context: Magnavox Odyssey debugger, signal view, column heading, where the shape starts and ends on the line, in microseconds. Room: ~16 characters.
debug-odyssey-place = ライン上の位置
# Context: Magnavox Odyssey debugger, signal view, column heading, the first and last line of the shape. Room: ~12 characters.
debug-odyssey-lines = ライン
# Context: Magnavox Odyssey debugger, signal view, column heading, width in microseconds and height in lines. Room: ~12 characters.
debug-odyssey-size = サイズ
# Context: Magnavox Odyssey debugger, signal view, column heading over On, Dark and Not on this card. Room: ~12 characters.
debug-odyssey-state = 状態
# Context: Magnavox Odyssey debugger, signal view, name of a shape; $number is 1 or 2. Room: ~12 characters.
debug-odyssey-player = プレイヤー{ $number }
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-ball = ボール
# Context: Magnavox Odyssey debugger, signal view, name of a shape. Room: ~12 characters.
debug-odyssey-wall = 壁
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the console draws. Room: ~12 characters.
debug-odyssey-on = 点灯
# Context: Magnavox Odyssey debugger, signal view, state of a shape that a game event or RESET put out. Room: ~12 characters.
debug-odyssey-dark = 消灯
# Context: Magnavox Odyssey debugger, signal view, state of a shape that the inserted card does not use. Room: ~24 characters.
debug-odyssey-not-on-card = このカードでは未使用
# Context: Magnavox Odyssey debugger, signal view, heading over a drawing of the video signal along one line. Room: ~24 characters.
debug-odyssey-output = 映像出力
# Context: Magnavox Odyssey debugger, signal view, explains the drawing: the top bar is the signal, the four bars below are the shapes in the order of the table. Room: a line.
debug-odyssey-output-help = 一番上のバーは信号です。その下は、表の順に各図形のバーです。
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-high = ハイ
# Context: Magnavox Odyssey debugger, signal view, level of a flip-flop output. Room: ~8 characters.
debug-odyssey-low = ロー
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. English is the printed name of the knob that curves the ball: low is the knob of player 1, high that of player 2. Room: a line.
debug-odyssey-english = English フリップフロップ: { $level }
# Context: Magnavox Odyssey debugger, signal view, $level is high or low. This flip-flop turns the ball at the wall. Room: a line.
debug-odyssey-bounce = ボールのフリップフロップ: { $level }
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is active. Room: a line.
debug-odyssey-crowbar-on = クローバー回路: RESET まで図形を消灯中
# Context: Magnavox Odyssey debugger, signal view, the crowbar is the part that puts shapes out until RESET. Here it is not active. Room: a line.
debug-odyssey-crowbar-off = クローバー回路: 解除
# Context: Magnavox Odyssey debugger, signal view, two shapes overlap on this line. $first and $second are names of shapes. Room: a line.
debug-odyssey-contact = 接触: { $first } と { $second }
# Context: Magnavox Odyssey debugger, signal view, no two shapes overlap on this line. Room: a line.
debug-odyssey-no-contact = このラインでは図形は接触していません
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-1 = カード01: Table Tennis
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-1 =
    Table Tennis：ほかに必要なものはありません。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-2 = カード02: Ski, Simon Says, Fun Zoo, Percepts
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-2 =
    Ski：画面用シート。
    Simon Says：画面用シートとカード28枚。
    Fun Zoo：画面用シートとカード28枚。
    Percepts：画面用シートと15枚組のカード2組。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-3 = カード03: Tennis, Hockey, Football, Baseball, Soccer, Analogic, Brain Wave
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-3 =
    Tennis、Hockey、Analogic：それぞれの画面用シート。
    Football：画面用シート、フィールド盤、得点板、コマ、プレーカード。ランプレーにはカード04を使います。
    Baseball：画面用シート、ゲーム盤、得点板、打順カード26枚、Powerカード10枚、Big Breakカード10枚、走者のコマ12個、サイコロ。
    Brain Wave：画面用シート、ゲーム盤、タイル96枚、メモリーバンク2つ、マーカー、サイコロ。
    Soccer：画面用シート。カード05も使います。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-4 = カード04: Cat and Mouse, Haunted House, Football, Invasion, Win
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-4 =
    Cat and Mouse：画面用シート。
    Haunted House：画面用シート、手がかりカード30枚、秘密のメッセージカード13枚。
    Football：ランプレー用です。ほかの内容はカード03にあります。
    Invasion：画面用シート、ゲーム盤、財宝カード40枚、軍隊のコマ300個、チップ、サイコロ。カード05と06も使います。
    Win：画面用シート、カード45枚、石板4枚、クレヨン。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-5 = カード05: Submarine, Wipeout, Soccer, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-5 =
    Submarine：画面用シート。
    Wipeout：画面用シート、ゲーム盤、ピットストップカード25枚、車4台。
    SoccerとInvasionは途中でこのカードに替えます。カード03と04を見てください。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-6 = カード06: Roulette, States, Invasion
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-6 =
    Roulette：画面用シート、賭け盤、チップ、おもちゃの紙幣。
    States：画面用シート、カード50枚、学習用の地図、解答集。
    Invasionは途中でこのカードに替えます。カード04を見てください。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-7 = カード07: Volleyball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-7 =
    Volleyball：画面用シート。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-8 = カード08: Handball, Basketball
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-8 =
    Handball：画面用シート。
    Basketball：画面用シートと得点板。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-9 = カード09: Shootout, Dogfight, Prehistoric Safari
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-9 =
    Shootout、Dogfight、Prehistoric Safari：光線銃とそれぞれの画面用シート。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-10 = カード10: Shooting Gallery
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-10 =
    Shooting Gallery：光線銃と画面用シート。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the card was planned and never sold. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-11 = カード11: 未発売
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-11 =
    Basketball用に計画されましたが、実際にはカード08で発売されました。
# Context: Library, title of a Magnavox Odyssey game card (a small board, not a playing card); the games that use the card. Their names are printed on the boxes: keep them. Two digits, so that the list sorts. Room: ~60 characters, cut at the end if longer.
game-odyssey-card-12 = カード12: Interplanetary Voyage
# Context: Library, details of a Magnavox Odyssey game card, under the heading In the box: what each game that uses the card had in its box. One line for each game. Keep the names of the games; a card is a small board with two digits in its title, and the paper cards are playing cards. The screen sheet is a plastic picture taped to the television. Room: a paragraph.
game-odyssey-notes-12 =
    Interplanetary Voyage：画面用シート、ゲーム盤、任務カード40枚、知識カード72枚、宇宙船4機、メッセージチップ。
# Context: Magnavox Odyssey setting: which version of the console's circuit board is used. Room: ~28 characters.
option-odyssey-run = 基板
    .help = 本体の種類です。ボールの速さと大きさが変わります。次にゲームを起動したときに反映されます。
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-2 = BLAK 後期(1973年)
# Context: Magnavox Odyssey circuit board choice. BLAK is the name printed on the board; run is a production run. Room: ~28 characters.
option-odyssey-run-blak-1 = BLAK 初期(1972年)
# Context: Magnavox Odyssey circuit board choice. BK12 is the name printed on the board. Room: ~28 characters.
option-odyssey-run-bk12 = BK12(1974年)
# Context: Magnavox Odyssey setting: whether the picture stays still from top to bottom. Vertical hold is the name of this knob on old televisions. Room: ~28 characters.
option-odyssey-vertical = 垂直同期
    .help = 安定した画面か、初期の本体のようにゆっくり流れることのある画面を選びます。次にゲームを起動したときに反映されます。
# Context: Magnavox Odyssey vertical hold choice: the picture does not move. Room: ~28 characters.
option-odyssey-vertical-locked = 安定
# Context: Magnavox Odyssey vertical hold choice: the picture may drift slowly. Room: ~28 characters.
option-odyssey-vertical-free = フリーラン

# Context: Controls, Odyssey player knob that positions the player from left to right. Room: ~20 characters.
control-odyssey-control-horizontal = 左右位置
# Context: Controls, Odyssey player knob that positions the player from top to bottom. Room: ~20 characters.
control-odyssey-control-vertical = 上下位置
# Context: Controls, Odyssey knob marked ENGLISH, which sets ball height. Keep the printed name. Room: ~20 characters.
control-odyssey-control-english = English
# Context: Controls, RESET on the Odyssey player unit serves the ball. Room: ~16 characters.
control-odyssey-control-reset = リセット
# Context: Controls and Console controls, Odyssey ball speed knob. Room: ~20 characters.
control-odyssey-console-speed = 速度
# Context: Controls and Console controls, Odyssey knob that positions the wall. Room: ~20 characters.
control-odyssey-console-center = 中央位置
# Context: Controls, trigger on the Odyssey light rifle. Room: ~18 characters.
control-odyssey-rifle-trigger = 引き金
# Context: Controls, pump action on the Odyssey light rifle to bring back the target. Room: ~18 characters.
control-odyssey-rifle-pump = 再装填
# Context: Controls, light seen by the Odyssey rifle at the mouse pointer. Room: ~18 characters.
control-odyssey-rifle-light = 光量
# Context: Controls, heading for the Odyssey jack that takes the rifle. Room: ~24 characters.
settings-odyssey-accessory = アクセサリー端子
# Context: Odyssey Controls page, default gamepad layout and the purpose of the ENGLISH knob and RESET button. Room: three lines.
settings-odyssey-controls = 各プレイヤーはゲームパッドを1台ずつ使えます。初期設定では左スティックで自分の位置を、右スティックでボールの高さ（English）を調整します。リセットを押すとサーブします。
# Context: Odyssey status bar, after the name of the console board. The game card is part of the build. Room: ~18 characters.
shell-board-source-odyssey = 内蔵カード
# Context: Odyssey status bar tooltip, how to use a personal image of a screen sheet. Use the Screen overlay menu name. Room: two lines.
shell-board-source-odyssey-description = 「画面オーバーレイ」で自分の画像をゲーム画面に重ねられます。
# Context: Odyssey status bar tooltip for a card that powers the light rifle. Pump is the name of the control. Room: two lines.
shell-odyssey-rifle = 光線銃が接続されています。マウスで狙って撃ち、命中したら「再装填」で標的を元に戻します。
