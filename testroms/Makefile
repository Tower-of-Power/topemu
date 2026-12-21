# SPDX-License-Identifier: MPL-2.0
CROSS ?= m68k-elf-
PYTHON ?= python3
OUT ?= build
ROMS := refresh z80-bank vdp-blank frontend

.PHONY: all
all: $(ROMS:%=$(OUT)/%.bin)

$(OUT):
	mkdir -p "$@"

$(OUT)/%.o: %.s common.inc save-results.inc font.inc | $(OUT)
	$(CROSS)as -m68000 --register-prefix-optional -o "$@" "$<"

$(OUT)/%.elf: $(OUT)/%.o
	$(CROSS)ld -Ttext=0 -e reset -o "$@" "$<"

$(OUT)/%.bin: $(OUT)/%.elf fix_checksum.py
	$(CROSS)objcopy -O binary -j .text "$<" "$@"
	$(PYTHON) fix_checksum.py "$@"

$(OUT)/frontend-sweep.o: frontend.s | $(OUT)
	$(CROSS)as -m68000 --register-prefix-optional --defsym COMPAT_SWEEP=1 -o "$@" "$<"

.PHONY: full-machine
full-machine: $(OUT)/full-machine.bin

$(OUT)/full-machine.bin: $(OUT)/full-machine.elf
	$(CROSS)objcopy -O binary -j .text "$<" "$@"


.PHONY: ordinary
ordinary: $(OUT)/ordinary.bin

$(OUT)/ordinary.o: full-machine.s | $(OUT)
	$(CROSS)as -m68000 --register-prefix-optional --defsym ORDINARY=1 -o "$@" "$<"

$(OUT)/ordinary.bin: $(OUT)/ordinary.elf
	$(CROSS)objcopy -O binary -j .text "$<" "$@"

# Mars ships SjASM alongside m68k-elf-as. Override SJASM for a split install.
SJASM ?= $(dir $(shell command -v $(CROSS)as))sjasm
GAME_ROMS := game dma game-h32 game-pal
.PHONY: game-workloads
game-workloads: $(GAME_ROMS:%=$(OUT)/%.bin) $(OUT)/game-nosram/game.bin

# Give the profiler's header-only control its own ROM directory so the same
# md-bench executable and guest program can measure both configurations.
$(OUT)/game-nosram/game.bin: $(OUT)/game.bin
	mkdir -p "$(@D)"
	$(PYTHON) -c 'from pathlib import Path; import sys; rom = Path(sys.argv[1]).read_bytes(); Path(sys.argv[2]).write_bytes(rom[:0x1b0] + bytes(12) + rom[0x1bc:])' "$<" "$@"

$(OUT)/game-sound.bin: game-sound.z80 | $(OUT)
	$(SJASM) -q "$<" "$@"

$(OUT)/dma.o: GAME_FLAGS := --defsym DMA=1
$(OUT)/game-h32.o: GAME_FLAGS := --defsym H32=1
$(OUT)/game-pal.o: GAME_FLAGS := --defsym PAL=1
$(GAME_ROMS:%=$(OUT)/%.o): game-like.s save-results.inc $(OUT)/game-sound.bin
	$(CROSS)as -m68000 --register-prefix-optional -I "$(OUT)" $(GAME_FLAGS) -o "$@" "$<"

# Keep this opt-in so the Mega Drive default does not install AS.
.PHONY: ngp
ngp:
	$(MAKE) -C ngp $(if $(filter command,$(origin OUT)),OUT="$(abspath $(OUT))/ngp")

# Keep this opt-in so the Mega Drive default does not require ca65 or wla-spc700.
.PHONY: snes
snes:
	$(MAKE) -C snes $(if $(filter command,$(origin OUT)),OUT="$(abspath $(OUT))/snes")

# Keep this opt-in so the Mega Drive default does not require ca65.
.PHONY: a7800
a7800:
	$(MAKE) -C a7800 $(if $(filter command,$(origin OUT)),OUT="$(abspath $(OUT))/a7800")
