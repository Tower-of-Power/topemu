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
