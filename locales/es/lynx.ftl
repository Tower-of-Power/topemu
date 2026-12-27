# Context: Console name in Game → Link consoles.
lynx-link-menu = Atari Lynx

# Context: Atari Lynx General tab, opt-in clean-room HLE boot alternative without a stock boot ROM. Room: ~24 characters.
option-lynx-hle-boot = Inicio HLE
    .help = Arranca cartuchos sin la ROM de arranque original de 512 bytes de Atari Lynx, inicializando Mikey y cargando directamente la entrada del directorio del cartucho. Desactivado por defecto. Límites conocidos: omite la pantalla de la ROM de arranque y el cargador RSA, por lo que títulos con cargadores propios pueden requerir la ROM original. Rechazado en Hardcore, Ranked y Verify.
