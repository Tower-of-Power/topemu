# Why TopEmu exists

## The problem

People are writing software for old consoles again: ports, homebrew and demos
that use the hardware in ways no game of the period did. Emulators do not keep
up with them. On the 32X, the Saturn and the Nintendo 64 there are very good
emulators, and still a game often has to be tried in three or four of them to
find one that runs it.

Each console has its own history. The 32X has about forty games, so emulating
it meant making those forty run. The Saturn is hard to emulate, and much of its
library also came out on the PlayStation. The Nintendo 64 was held back by the
belief that an accurate emulation would be too slow, which stopped being true
years ago.

The cause is the same in the three. An emulator tuned against the commercial
library, one game at a time, records what each game needed. Software written
today is in nobody's list.

## What we do about it

1. **One place for what is known.** The knowledge is spread over emulators,
   documents, test programs and reverse engineering. We gather it and write it
   down as hardware behaviour, in our own words, with its sources
   ([knowledge policy](process/CLEAN-ROOM.md)).
2. **A hack is a question.** When an emulator needs a special case to run a
   game, there is a hardware mechanism behind it that nobody has modelled yet.
   We look for that mechanism, so that the special case is no longer needed.
   Until it is found, the hack is debt with an owner
   ([hack policy](process/HACKS.md)), and what we do not know is recorded as an
   [unknown](unknowns/README.md), never guessed.
3. **Model first, fast second.** The exact model of the hardware is the
   reference. Whatever makes the emulator fast is derived from that model and
   checked against it ([fast paths](process/FAST-PATHS.md)).
4. **What we know about a game buys speed, never correctness.** A game does not
   have to be named to run correctly. Knowledge about a game may only tell the
   emulator where it can go faster.
5. **Playable.** Accuracy that cannot be played serves nobody. A system is done
   when it is accurate and runs at full speed on an ordinary computer, not only
   on a fast one.

## What follows from it

- A program we have never seen runs correctly and perhaps slowly. It does not
  run fast and perhaps wrong.
- Wrong or missing knowledge about a game costs speed. It never causes a fault
  in the game.
- Accuracy and speed are not two products. Where they seem to conflict, we look
  for the design that keeps both before we give one up.
- The exact model is there for the people who write software for these
  consoles: it is what they can trust when the console is not on the desk.
