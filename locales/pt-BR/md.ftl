# SPDX-License-Identifier: MPL-2.0
### Mega Drive family: Mega Drive, Mega CD, 32X, 32X CD and Mega LD.

## Console.

# Context: Mega Drive General tab, the region of the console the game runs on. Room: ~24 characters.
option-md-region = Região
    .help = O console em que o jogo roda. Automática lê a região do jogo e prefere EUA, depois Japão, depois Europa quando o jogo aceita várias. Europa roda a 50 Hz; as outras, a 60 Hz.
# Context: Region choice; the game decides. Room: ~32 characters.
option-md-region-auto = Automática
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-japan = Automática (Japão)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-usa = Automática (EUA)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-europe = Automática (Europa)
# Context: Region choice, a Japanese console. Room: ~32 characters.
option-md-region-japan = Japão
# Context: Region choice, a console of the Americas. Room: ~32 characters.
option-md-region-usa = EUA
# Context: Region choice, a European console. Room: ~32 characters.
option-md-region-europe = Europa

# Context: Mega Drive General tab (advanced), which market's console board is emulated. Room: ~24 characters.
option-md-board = Placa do console
    .help = Define se os jogos veem um console japonês ou de exportação. Mude só para uma combinação que Região não oferece, como um console japonês a 50 Hz, que não tem Mega CD.
# Context: Console board choice; the board follows the Region option. Room: ~32 characters.
option-md-board-region = Acompanhar a região
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-export = Exportação
# Context: Console board choice; a console sold in Japan. Room: ~32 characters.
option-md-board-domestic = Japonesa

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = O slot { $slot } foi salvo em outro console. Escolha a Região e as configurações do console usadas quando ele foi salvo e inicie o jogo de novo.
