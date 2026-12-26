# Magnavox Odyssey (1972) compatibility

[Compatibility index and legend](README.md)

Automated sweep: **does not apply**. The console runs no program, so there is
no game file to test.

**The desktop starts all twelve cards.** The hardware model is tested against
the service manual's schematics, not against a real console. This page
describes the console as the model has it.

## What starts

- **Library.** The **Odyssey** (`ODY`) sidebar row lists the twelve cards. They
  are part of TopEmu: no file, no BIOS and no library folder is needed.
  Without a library folder, All Games asks for one; choose the Odyssey row.
- **In the box.** The details of a card list its games and what each one had in
  its box: screen sheets, boards, dice and playing cards.
- **Saved states** work, one set for each card.
- **SPEED and CENTER** are in the **Console controls** window, over the running
  game. The Controls page can give them a key, a button or a stick as well.
- **Settings.** The circuit board and the vertical hold, for all cards or for
  one card. Both are read when the card starts.
- **Cards 9 and 10** start with the rifle plugged in. Aim and fire with the
  mouse: a shot counts when the picture is bright enough under the pointer.

## How the console works

- **Game cards.** A card holds no program. It connects pins of the console and
  switches it on. Twelve cards exist, and one of them was never sold with a
  game. Several games share a card.
- **The picture.** It has at most four white shapes on dark grey: two players,
  a ball and a wall. There is no sound and no score.
- **The rest of the game** is on the table: a plastic sheet on the screen,
  dice, chips and printed cards. TopEmu includes none of them.
- **Your own sheet.** To lay an image of a sheet over the picture, start the
  game and open **View > Screen overlay**, or the same row in the command
  palette. Choose a PNG file, then set its place, its opacity and the room
  light, which is how much the sheet shows where the picture is dark. Each game
  has eight slots. Which part of the picture a real sheet covered is not known,
  so an image starts on the whole picture.

## Controls

Each player can use a gamepad. Move the left stick to position your player,
move the right stick up or down for ENGLISH, and press the B button on the
RetroPad layout for RESET. The Controls page also lists the rifle under
**Accessory jack**. Its bindings are separate from the two player assignments.

| Control | What it does |
| --- | --- |
| HORIZONTAL and VERTICAL, one pair per player | Place the player. The knobs stay where you leave them. |
| ENGLISH, one per player | Sets the height of the ball while that player steers it. The player who touched the ball or served last steers it. |
| RESET, one per player | Serves the ball, and brings back a shape that went dark. The shape returns when you let the button go. |
| SPEED, on the console | Speed of the ball. |
| CENTER, on the console | Left and right position of the wall. |
| Rifle | Fires when it sees enough light. It does not know where it points, so a lamp counts as a hit. Slide the pump after a hit. |

A ball that nobody returns leaves the picture and waits there. Press RESET to
serve it again.

## What each card shows

| Card | Shapes | What goes dark |
| --- | --- | --- |
| 1 | Both players, ball, full wall | Nothing |
| 2 | Both players | Nothing |
| 3 | Both players, ball | Nothing |
| 4 | Both players | Player 2, when the players touch |
| 5 | Both players, ball | Ball and player 2, when they touch |
| 6 | Player 2, which glides | Nothing |
| 7 | Both players, ball, short wall | Ball, when it touches the wall |
| 8 | Both players, ball, full wall on the left | Nothing. The ball bounces off the wall |
| 9 | Player 2 | Player 2, on a rifle hit |
| 10 | Both players, ball | Ball, on a rifle hit |
| 11 | As card 8 | Nothing |
| 12 | Both players; player 2 glides | Player 2, when the players touch |

## Console versions

| Version | State |
| --- | --- |
| First run, 1972 | Modelled |
| Second run, 1973 | Modelled. The default |
| BK12, 1974 | Modelled. The ball is faster, and it is larger with a rifle card |
| 50 Hz units | Not available: no schematic was found ([U-4249](../unknowns/U-4249-odyssey-50hz-and-run-differences.md)) |

## Known differences from a real console

- **Sizes.** The factory set the size of each shape by hand and printed no
  value. The model puts every adjustment in the middle
  ([U-4242](../unknowns/U-4242-odyssey-spot-delay-curve-and-size.md)).
- **Reach of the knobs.** They span the picture. On a console they probably
  reach past it (U-4242).
- **Picture stability.** The default picture is steady at 262 lines. The first
  two versions probably drift slightly, which is an option of the model
  ([U-4243](../unknowns/U-4243-odyssey-vertical-lock.md)).
- **Ball speed.** It comes from the values of the parts and was not timed on a
  console ([U-4244](../unknowns/U-4244-odyssey-ball-time-constants.md)).
- **Batteries.** The model always has full batteries.
- **Without a card** the real ball position fades slowly. The model keeps it.
- **Rifle.** A second shot soon after the first is weaker on a real rifle. The
  model treats every shot alike
  ([U-4248](../unknowns/U-4248-odyssey-rifle-window.md)).

Owner-verified results: none recorded yet.
