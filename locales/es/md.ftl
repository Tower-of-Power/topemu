# SPDX-License-Identifier: MPL-2.0
### Mega Drive family: Mega Drive, Mega CD, 32X, 32X CD and Mega LD.

## Console.

# Context: Mega Drive General tab, the region of the console the game runs on. Room: ~24 characters.
option-md-region = Región
    .help = La consola en la que se ejecuta el juego. Automática la lee del juego y prefiere EE. UU., luego Japón y luego Europa cuando el juego admite varias. Europa funciona a 50 Hz; las demás, a 60 Hz.
# Context: Region choice; the game decides. Room: ~32 characters.
option-md-region-auto = Automática
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-japan = Automática (Japón)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-usa = Automática (EE. UU.)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-europe = Automática (Europa)
# Context: Region choice, a Japanese console. Room: ~32 characters.
option-md-region-japan = Japón
# Context: Region choice, a console of the Americas. Room: ~32 characters.
option-md-region-usa = EE. UU.
# Context: Region choice, a European console. Room: ~32 characters.
option-md-region-europe = Europa

# Context: Mega Drive General tab (advanced), which market's console board is emulated. Room: ~24 characters.
option-md-board = Placa de la consola
    .help = Indica si los juegos ven una consola japonesa o de exportación. Cámbiala solo para una combinación que Región no ofrece, como una consola japonesa a 50 Hz, que no tiene Mega CD.
# Context: Console board choice; the board follows the Region option. Room: ~32 characters.
option-md-board-region = Según la región
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-export = Exportación
# Context: Console board choice; a console sold in Japan. Room: ~32 characters.
option-md-board-domestic = Japonesa

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = La ranura { $slot } se guardó en otra consola. Elige la Región y los ajustes de consola con los que se guardó y vuelve a iniciar el juego.
