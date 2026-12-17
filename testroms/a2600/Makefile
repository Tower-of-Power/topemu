# SPDX-License-Identifier: MPL-2.0
CA65 ?= ca65
LD65 ?= ld65
OUT ?= $(HOME)/.cache/topemu-scratch/371
ROMS := timer mirrors sync cells late eeprom keypad driving
IMAGES := $(addprefix $(OUT)/,$(addsuffix .a26,$(ROMS)))

.PHONY: all
all: $(IMAGES)

$(OUT):
	mkdir -p "$@"

$(OUT)/%.o: %.s | $(OUT)
	$(CA65) -o "$@" "$<"

$(OUT)/mirrors.a26: $(OUT)/mirrors.o rom2k.cfg
	$(LD65) -C rom2k.cfg -o "$@" "$<"

$(OUT)/%.a26: $(OUT)/%.o rom4k.cfg
	$(LD65) -C rom4k.cfg -o "$@" "$<"
