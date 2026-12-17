# SPDX-License-Identifier: MPL-2.0
ASL_DIR := $(HOME)/.cache/topemu/ngp/asl-1.42-bld318
ASL := $(ASL_DIR)/asl
P2BIN := $(ASL_DIR)/p2bin
BUILD_ASL := ../../tools/build-ngp-asl.sh
BOOT := ../../firmware/ngp-testboot
OUT ?= $(HOME)/.cache/topemu/ngp/fixtures
PYTHON ?= python3
RUSTC ?= rustc

.DELETE_ON_ERROR:
.PHONY: all check toolchain
all: $(OUT)/hello.ngc $(OUT)/reset.bin

check: all $(OUT)/coverage.bin $(OUT)/emit-test
	LC_ALL=C $(PYTHON) verify.py "$(OUT)" "$(ASL)"
	"$(OUT)/emit-test"

toolchain:
	"$(BUILD_ASL)"

$(OUT):
	mkdir -p "$@"

$(OUT)/hello.p: hello.asm $(BOOT)/layout.inc $(BOOT)/cart-header.inc $(BUILD_ASL) | toolchain $(OUT)
	"$(ASL)" -q -i "$(BOOT)" -o "$@" "$<"

$(OUT)/reset.p: $(BOOT)/reset.asm $(BOOT)/layout.inc $(BUILD_ASL) | toolchain $(OUT)
	"$(ASL)" -q -i "$(BOOT)" -o "$@" "$<"

$(OUT)/coverage.p: coverage.asm $(BUILD_ASL) | toolchain $(OUT)
	"$(ASL)" -q -o "$@" "$<"

$(OUT)/hello.ngc: $(OUT)/hello.p
	"$(P2BIN)" -q -r '0x200000-0x27ffff' -l 0xff "$<" "$@"

$(OUT)/reset.bin: $(OUT)/reset.p
	"$(P2BIN)" -q -r '0xff0000-0xffffff' -l 0xff "$<" "$@"

$(OUT)/coverage.bin: $(OUT)/coverage.p
	"$(P2BIN)" -q -r '$$-$$' "$<" "$@"

$(OUT)/emit-test: emit.rs | $(OUT)
	"$(RUSTC)" --edition=2024 -D warnings --test "$<" -o "$@"
