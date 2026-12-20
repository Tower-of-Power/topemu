# SPDX-License-Identifier: MPL-2.0
RGBDS ?= $(HOME)/.local/opt/top-rgbds-1.0.4/bin
RGBASM := $(RGBDS)/rgbasm
RGBLINK := $(RGBDS)/rgblink
OUT ?= $(HOME)/.cache/topemu-scratch/782

.PHONY: all clean

all: $(OUT)/boot_stub_dmg.bin $(OUT)/boot_stub_mgb.bin

$(OUT):
	mkdir -p $(OUT)

$(OUT)/boot_stub_dmg.o: boot_stub.asm | $(OUT)
	$(RGBASM) -DBOOT_A=1 -o $@ $<

$(OUT)/boot_stub_mgb.o: boot_stub.asm | $(OUT)
	$(RGBASM) -DBOOT_A=255 -o $@ $<

$(OUT)/boot_stub_dmg.bin: $(OUT)/boot_stub_dmg.o
	$(RGBLINK) -x -o $@ $<

$(OUT)/boot_stub_mgb.bin: $(OUT)/boot_stub_mgb.o
	$(RGBLINK) -x -o $@ $<

clean:
	rm -f $(OUT)/boot_stub_dmg.o $(OUT)/boot_stub_mgb.o \
	      $(OUT)/boot_stub_dmg.bin $(OUT)/boot_stub_mgb.bin
