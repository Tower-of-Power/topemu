# SPDX-License-Identifier: MPL-2.0
# Synthetic Neo Geo cartridge. `make` builds it, `make check` also compares the
# result with expected.manifest. Generated files stay under $(OUT).
PIN := 5479fbf10bfb
TOOLCHAIN ?= $(HOME)/.cache/topemu/ngdevkit/ngdevkit-toolchain-$(PIN)
BUILD_TOOLCHAIN := ../../tools/build-ngdevkit-toolchain.sh
OUT ?= $(HOME)/.cache/topemu/neogeo/fixtures
PYTHON ?= python3
CARGO ?= cargo
RECIPE := synthetic-oracle1-v1

M68K := $(TOOLCHAIN)/bin/m68k-neogeo-elf-
SDAS := $(TOOLCHAIN)/bin/z80-neogeo-ihx-sdasz80
SDLD := $(TOOLCHAIN)/bin/z80-neogeo-ihx-sdld
PACK = $(CARGO) run -q -p top-content --example neogeo_pack --
REGIONS := P S M1 VA VB C

.DELETE_ON_ERROR:
.PHONY: all check toolchain
all: $(OUT)/synthetic.tpi

# The image and its manifest are the identity of the fixture. `check` fails
# when a rebuild differs from the committed manifest.
check: all
	diff -u expected.manifest "$(OUT)/synthetic.manifest"

toolchain:
	"$(BUILD_TOOLCHAIN)"

$(OUT):
	mkdir -p "$@"

$(OUT)/cart.o: cart.s mailbox.inc | toolchain $(OUT)
	"$(M68K)as" -m68000 --register-prefix-optional -I . -o "$@" "$<"

$(OUT)/cart.elf: $(OUT)/cart.o
	"$(M68K)ld" -Ttext=0 -e start -o "$@" "$<"

$(OUT)/p.raw: $(OUT)/cart.elf
	"$(M68K)objcopy" -O binary -j .text "$<" "$@"

# sdas writes its listing and objects next to the source, so assemble a copy.
$(OUT)/sound.rel: sound.s | toolchain $(OUT)
	cp "$<" "$(OUT)/sound.s"
	cd "$(OUT)" && "$(SDAS)" -los sound.s

$(OUT)/sound.ihx: $(OUT)/sound.rel
	cd "$(OUT)" && "$(SDLD)" -i sound.ihx sound.rel

$(OUT)/m1.raw: $(OUT)/sound.ihx
	"$(M68K)objcopy" -I ihex -O binary "$<" "$@"

$(REGIONS:%=$(OUT)/regions/%.bin) &: $(OUT)/p.raw $(OUT)/m1.raw mkregions.py
	$(PYTHON) mkregions.py "$(OUT)/p.raw" "$(OUT)/m1.raw" "$(OUT)/regions"

$(OUT)/synthetic.tpi: $(REGIONS:%=$(OUT)/regions/%.bin)
	$(PACK) pack "$@" $(RECIPE) 0 $(foreach r,$(REGIONS),$(r)="$(OUT)/regions/$(r).bin")
	$(PACK) manifest "$@" > "$(OUT)/synthetic.manifest"
