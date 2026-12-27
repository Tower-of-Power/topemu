# Context: Console name in Game → Link consoles.
lynx-link-menu = Atari Lynx

# Context: Atari Lynx General tab, opt-in clean-room HLE boot alternative without a stock boot ROM. Room: ~24 characters.
option-lynx-hle-boot = Boot HLE
    .help = Inicializa cartuchos sem a ROM de boot original de 512 bytes do Atari Lynx, configurando o Mikey e carregando diretamente a entrada do diretório do cartucho. Desativada por padrão. Limites conhecidos: ignora a tela da ROM de boot e o carregador RSA, então títulos com carregadores personalizados podem exigir a ROM original. Recusada em Hardcore, Ranked e Verify.
