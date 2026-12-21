# SPDX-License-Identifier: MPL-2.0
BOOT := ../../firmware/a5200-testboot
OUT ?= $(HOME)/.cache/topemu/a5200/fixtures
CA65 ?= ca65
LD65 ?= ld65

.DELETE_ON_ERROR:
.PHONY: all
all: $(OUT)/hello.a52 $(OUT)/reset.bin

$(OUT):
	mkdir -p "$@"

$(OUT)/hello.o: hello.s | $(OUT)
	$(CA65) -o "$@" "$<"

$(OUT)/reset.o: $(BOOT)/reset.s | $(OUT)
	$(CA65) -o "$@" "$<"

$(OUT)/hello.a52: $(OUT)/hello.o cart.cfg
	$(LD65) -C cart.cfg -o "$@" "$<"

$(OUT)/reset.bin: $(OUT)/reset.o $(BOOT)/monitor.cfg
	$(LD65) -C $(BOOT)/monitor.cfg -o "$@" "$<"
