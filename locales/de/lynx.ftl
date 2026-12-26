# Context: Console name in Game → Link consoles.
lynx-link-menu = Atari Lynx

# Context: Atari Lynx General tab, opt-in clean-room HLE boot alternative without a stock boot ROM. Room: ~24 characters.
option-lynx-hle-boot = HLE-Start
    .help = Startet Module ohne das originale 512-Byte-Atari-Lynx-Boot-ROM, indem Mikey initialisiert und der Verzeichniseintrag des Moduls direkt geladen wird. Standardmäßig aus. Bekannte Grenzen: überspringt den Boot-ROM-Bildschirm und den RSA-Loader, sodass Titel mit eigenem Loader das originale Boot-ROM benötigen können. Unter Hardcore, Ranked und Verify abgelehnt.
