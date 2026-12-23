# SPDX-License-Identifier: MPL-2.0
### Mega Drive family: Mega Drive, Mega CD, 32X, 32X CD and Mega LD.

## Console.

# Context: Mega Drive General tab, the region of the console the game runs on. Room: ~24 characters.
option-md-region = Region
    .help = Die Konsole, auf der das Spiel läuft. Automatisch liest sie aus dem Spiel und bevorzugt USA, dann Japan, dann Europa, wenn das Spiel mehrere erlaubt. Europa läuft mit 50 Hz, die anderen mit 60 Hz.
# Context: Region choice; the game decides. Room: ~32 characters.
option-md-region-auto = Automatisch
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-japan = Automatisch (Japan)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-usa = Automatisch (USA)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-europe = Automatisch (Europa)
# Context: Region choice, a Japanese console. Room: ~32 characters.
option-md-region-japan = Japan
# Context: Region choice, a console of the Americas. Room: ~32 characters.
option-md-region-usa = USA
# Context: Region choice, a European console. Room: ~32 characters.
option-md-region-europe = Europa

# Context: Mega Drive General tab (advanced), which market's console board is emulated. Room: ~24 characters.
option-md-board = Konsolenplatine
    .help = Legt fest, ob Spiele eine japanische oder eine Exportkonsole sehen. Nur für eine Kombination ändern, die Region nicht bietet, etwa eine japanische Konsole mit 50 Hz, die kein Mega CD hat.
# Context: Console board choice; the board follows the Region option. Room: ~32 characters.
option-md-board-region = Wie die Region
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-export = Export
# Context: Console board choice; a console sold in Japan. Room: ~32 characters.
option-md-board-domestic = Japanisch

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = Slot { $slot } wurde auf einer anderen Konsole gespeichert. Wähle die Region und die Konsoleneinstellungen, mit denen er gespeichert wurde, und starte das Spiel neu.
