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
# The ADPCM-B variant: same P, S, V-A and C, an M1 whose command 2 plays one
# ADPCM-B block, and a V-B whose first block is a tone (I-NG-OPNB2, #879).
RECIPE_B := synthetic-adpcmb-v1
# The link-window variant: P ROM with NGH 0x0006 that polls $200000/$200001
# (I-NG-LINK1, #1063).
RECIPE_LINK := synthetic-link1-v1

M68K := $(TOOLCHAIN)/bin/m68k-neogeo-elf-
SDAS := $(TOOLCHAIN)/bin/z80-neogeo-ihx-sdasz80
SDLD := $(TOOLCHAIN)/bin/z80-neogeo-ihx-sdld
PACK = $(CARGO) run -q -p top-content --example neogeo_pack --
REGIONS := P S M1 VA VB C

.DELETE_ON_ERROR:
.PHONY: all check check-b check-link link toolchain
all: $(OUT)/synthetic.tpi $(OUT)/synthetic-adpcmb.tpi $(OUT)/synthetic-link.tpi
link: $(OUT)/synthetic-link.tpi

# The image and its manifest are the identity of the fixture. `check` fails
# when a rebuild differs from the committed manifest.
check: all check-b check-link
	diff -u expected.manifest "$(OUT)/synthetic.manifest"

check-b: $(OUT)/synthetic-adpcmb.tpi
	diff -u expected-adpcmb.manifest "$(OUT)/synthetic-adpcmb.manifest"

check-link: $(OUT)/synthetic-link.tpi
	diff -u expected-link.manifest "$(OUT)/synthetic-link.manifest"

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

# The ADPCM-B variant. sound_b.s defines ADPCM_B and includes sound.s.
$(OUT)/b/sound_b.rel: sound_b.s sound.s | toolchain $(OUT)
	mkdir -p "$(OUT)/b"
	cp sound.s sound_b.s "$(OUT)/b/"
	cd "$(OUT)/b" && "$(SDAS)" -los sound_b.s

$(OUT)/b/sound_b.ihx: $(OUT)/b/sound_b.rel
	cd "$(OUT)/b" && "$(SDLD)" -i sound_b.ihx sound_b.rel

$(OUT)/m1_b.raw: $(OUT)/b/sound_b.ihx
	"$(M68K)objcopy" -I ihex -O binary "$<" "$@"

$(REGIONS:%=$(OUT)/regions-b/%.bin) &: $(OUT)/p.raw $(OUT)/m1_b.raw mkregions.py
	$(PYTHON) mkregions.py "$(OUT)/p.raw" "$(OUT)/m1_b.raw" "$(OUT)/regions-b" --adpcm-b

$(OUT)/synthetic-adpcmb.tpi: $(REGIONS:%=$(OUT)/regions-b/%.bin)
	$(PACK) pack "$@" $(RECIPE_B) 0 $(foreach r,$(REGIONS),$(r)="$(OUT)/regions-b/$(r).bin")
	$(PACK) manifest "$@" > "$(OUT)/synthetic-adpcmb.manifest"

# The link-window variant (I-NG-LINK1, #1063): polls $200000/$200001 with NGH 0x0006.
$(OUT)/cart_link.o: cart_link.s mailbox.inc | toolchain $(OUT)
	"$(M68K)as" -m68000 --register-prefix-optional -I . -o "$@" "$<"

$(OUT)/cart_link.elf: $(OUT)/cart_link.o
	"$(M68K)ld" -Ttext=0 -e start -o "$@" "$<"

$(OUT)/p_link.raw: $(OUT)/cart_link.elf
	"$(M68K)objcopy" -O binary -j .text "$<" "$@"

$(REGIONS:%=$(OUT)/regions-link/%.bin) &: $(OUT)/p_link.raw $(OUT)/m1.raw mkregions.py
	$(PYTHON) mkregions.py "$(OUT)/p_link.raw" "$(OUT)/m1.raw" "$(OUT)/regions-link"

$(OUT)/synthetic-link.tpi: $(REGIONS:%=$(OUT)/regions-link/%.bin)
	$(PACK) pack "$@" $(RECIPE_LINK) 0 $(foreach r,$(REGIONS),$(r)="$(OUT)/regions-link/$(r).bin")
	$(PACK) manifest "$@" > "$(OUT)/synthetic-link.manifest"
