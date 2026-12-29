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

# Context: Mega Drive General tab, the clock of the main processor (an enhancement). "Strict video" is the option of that name. Room: ~24 characters.
option-md-m68k-clock = Multiplicador del 68000
    .help = Hace funcionar el procesador principal de la Mega Drive más rápido que el hardware real. Puede eliminar ralentizaciones en escenas cargadas. El vídeo y el sonido mantienen su velocidad real. No es preciso; algunos juegos pueden fallar. Solo para cartuchos de Mega Drive: no tiene efecto con «Vídeo estricto» ni en juegos de Mega CD y 32X.
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-100 = 100% (hardware)
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-150 = 150%
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-200 = 200%

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = La ranura { $slot } se guardó en otra consola. Elige la Región y los ajustes de consola con los que se guardó y vuelve a iniciar el juego.

## Mega CD BIOS.

# Context: Game settings, General tab: the BIOS of a Mega CD game on an American console. Room: ~32 characters.
option-mega-cd-usa = BIOS de Mega CD · EE. UU.
    .help = La BIOS con la que arranca este juego. Mientras no elijas una, se usa la de los ajustes de Mega CD para todos los juegos.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a European console. Room: ~32 characters.
option-mega-cd-europe = BIOS de Mega CD · Europa
    .help = La BIOS con la que arranca este juego. Mientras no elijas una, se usa la de los ajustes de Mega CD para todos los juegos.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a Japanese console. Room: ~32 characters.
option-mega-cd-japan = BIOS de Mega CD · Japón
    .help = La BIOS con la que arranca este juego. Mientras no elijas una, se usa la de los ajustes de Mega CD para todos los juegos.
# Context: BIOS settings, quiet line under the first Mega CD BIOS menu: how the choice Automatic works. Room: two lines.
md-bios-rule = Automática usa la mejor BIOS verificada de la carpeta para cada región: primero Model 1, después Model 2. Los demás modelos y los archivos sin verificar solo se usan si se eligen.
# Context: Mega CD BIOS menu, the automatic choice. $image names the BIOS it picks, such as Sega CD (USA) (Rev B) · Model 1. Room: ~48 characters.
md-bios-automatic = Automática ({ $image })
# Context: Mega CD BIOS menu, the automatic choice when the BIOS folder has no BIOS it can pick. Room: ~48 characters.
md-bios-automatic-none = Automática (no hay ninguna)
# Context: Mega CD BIOS menu, a file of the right size that TopEmu does not recognise. $file is its name, $hash the start of its SHA-1. Room: ~48 characters.
md-bios-unverified = Sin verificar · { $file } · SHA-1 { $hash }
# Context: Mega CD BIOS menu, a game's chosen BIOS that is no longer in the folder. $hash is the start of its SHA-1. Room: ~48 characters.
md-bios-missing = Falta · SHA-1 { $hash }
# Context: Mega CD BIOS menu of a game: the file chosen for all games cannot be used. $file is its name. Room: ~48 characters.
md-bios-unusable = No disponible · { $file }
# Context: Launch error when the BIOS chosen for one game is gone. $hash is the start of its SHA-1.
md-bios-missing-for-game = No se encontró la BIOS de Mega CD elegida para este juego (SHA-1 { $hash }). Vuelve a ponerla en la carpeta de BIOS o elige otra en los ajustes del juego.
# Context: BIOS settings row status: files were found, but none that is picked automatically. Room: one line.
md-bios-choose = Elige una BIOS · Ninguna se puede elegir automáticamente
# Context: BIOS settings, accessible name of the menu of Mega CD BIOS images. $slot is the row's name. Read by screen readers only.
settings-bios-image-for = { $slot }: versión

## Moved Mega CD disc.

# Context: Launch-failure dialog, primary button when the Mega CD disc paired with a 32X cartridge is gone: looks for the disc in the library by its content. Room: ~20 characters.
md-find-disc = Buscarlo
# Context: Dialog title while the library is searched for a moved Mega CD disc.
md-find-disc-title = Buscando el disco de Mega CD
# Context: Progress of the search for a moved Mega CD disc. $title is the game, $image the number of the disc image being read, $images how many there are, $percent how much of this one is read. Room: one line.
md-find-disc-progress = { $title } · Imagen de disco { $image } de { $images } · { $percent } %
# Context: Notice after a moved Mega CD disc is found. $files are the paths now used.
md-find-disc-found = Disco de Mega CD encontrado: { $files }

## A disc on a Mega CD whose program looks for a 32X.

# Context: Notice, the disc starts again on the 32X CD, or a dialog names the missing firmware. Mega CD, 32X and 32X CD are system names. Room: one line, ~70 characters.
md-disc-x32-detected = Este disco busca un 32X. A partir de ahora se inicia en el 32X CD.
# Context: Notice well into a game on the Mega CD. The quoted names are library-disc-system and library-disc-use-32x-cd. Room: two lines.
md-disc-x32-late = Este disco también busca un 32X. Para jugar con él, elige “Usar 32X CD” en “Sistema del disco”, en los detalles del juego.

## Mega EverDrive PRO.

# Context: Game settings, disc-first 32X CD. Label for a shared battery slot.
md-pro-battery = Batería compartida (16 MiB)
# Context: Why the battery is shared and what write protection covers.
md-pro-battery-help = Los juegos de la misma ranura comparten partidas. La protección impide que este juego las modifique.
# Context: Game settings, heading above the virtual card folder.
md-pro-sd = Tarjeta SD virtual de Mega EverDrive PRO
# Context: Button to open the system folder picker.
md-pro-sd-choose = Elegir carpeta…
# Context: Button to remove this game’s override without deleting files.
md-pro-sd-clear = Quitar selección
# Context: TOP_PRO_SD is the literal name of an environment variable.
md-pro-sd-fallback = Si el juego no tiene una carpeta asignada, se usará TOP_PRO_SD si está definida.
# Context: Virtual card limits and saved state compatibility.
md-pro-sd-help = Elige una carpeta con un máximo de 64 archivos y 16 MiB en total. Los estados guardados requieren que los nombres y el contenido de los archivos sean los mismos.
# Context: Dialog title above the path and technical error.
md-pro-sd-error = No se pudo asignar la carpeta de la SD virtual
# Context: Saved state refused. $slot is the saved state slot number.
md-pro-state-mismatch = La ranura { $slot } requiere la misma tarjeta SD virtual de Mega EverDrive PRO. Restaura el contenido original de la carpeta, comprueba la carpeta en los ajustes del juego y vuelve a iniciar el juego.
# Context: An invalid battery slot in the game settings file. Also shown in the slot menu.
md-pro-slot-invalid = Ranura de batería no válida. Elige una del 1 al 9.

# Context: Notice when opening the 32X CD debugger with a lighter profile.
md-32xcd-debugger-profile = El depurador de 32X CD requiere el perfil Preciso. Selecciona Preciso en los ajustes del juego y vuelve a abrir el disco.
# Context: Detail explaining the 32X CD launch refusal.
md-32xcd-strict-profile = Vídeo estricto requiere el perfil Preciso.
# Context: Launch refusal detail for a CartFX-HUR board that needs the Fastest schedule.
md-cartfx-requires-play = CartFX-HUR requiere una versión compatible con el perfil Más rápido y con Vídeo estricto desactivado.
# Context: Launch refusal for a Mega EverDrive PRO graphics accelerator.
md-pro-requires-play = El acelerador gráfico PRO requiere una versión compatible con el perfil Más rápido y con Vídeo estricto desactivado.
# Context: Launch refusal for the live Irem M92 board on 32X.
md-m92-requires-play = Irem M92 en tiempo real requiere una versión compatible con el perfil Más rápido de 32X y con Vídeo estricto desactivado.

# Context: Mega Drive Audio tab, the on/off switch for the console output filter. Room: ~24 characters.
option-md-board-filter = Filtro de la placa
    .help = Usa el filtro de paso bajo medido en la consola elegida. Desactívalo para escuchar la mezcla sin filtrar.
# Context: Mega Drive Audio tab, console model used by the Custom mix. Room: ~24 characters.
option-md-custom-board = Modelo de filtro
    .help = El perfil personalizado conserva el filtro del perfil de mezcla anterior. Al cambiar de modelo se mantienen los ajustes de volumen.
