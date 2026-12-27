# Context: Console name in Game → Link consoles.
lynx-link-menu = Atari Lynx

# Context: Atari Lynx General tab, opt-in clean-room HLE boot alternative without a stock boot ROM. Room: ~24 characters.
option-lynx-hle-boot = HLE boot
    .help = Boot cartridges without a stock 512-byte Atari Lynx boot ROM by initializing Mikey and loading the cartridge directory entry directly. Off by default. Known limits: skips the boot ROM screen and RSA loader, so titles with custom boot loaders may require the stock boot ROM. Refused under Hardcore, Ranked and Verify.
