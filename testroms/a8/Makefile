# SPDX-License-Identifier: MPL-2.0
OUT ?= $(HOME)/.cache/topemu/a8/fixtures
CA65 ?= ca65
LD65 ?= ld65

.DELETE_ON_ERROR:
.PHONY: all
all: $(OUT)/smoke.xex

$(OUT):
	mkdir -p "$@"

$(OUT)/%.o: %.s | $(OUT)
	$(CA65) -o "$@" "$<"

$(OUT)/%.xex: $(OUT)/%.o xex.cfg
	$(LD65) -C xex.cfg -o "$@" "$<"
