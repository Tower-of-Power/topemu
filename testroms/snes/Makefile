# SPDX-License-Identifier: MPL-2.0
CA65 ?= ca65
LD65 ?= ld65
WLA_DX_PREFIX ?= $(if $(TOP_SNES_WLA_DX),$(TOP_SNES_WLA_DX),$(HOME)/.local/opt/top-wla-dx-a8880e7)
WLA_SPC700 ?= $(if $(wildcard $(WLA_DX_PREFIX)/bin/wla-spc700),$(WLA_DX_PREFIX)/bin/wla-spc700,wla-spc700)
WLALINK ?= $(if $(wildcard $(WLA_DX_PREFIX)/bin/wlalink),$(WLA_DX_PREFIX)/bin/wlalink,wlalink)
PYTHON ?= python3
OUT ?= $(HOME)/.cache/topemu-scratch/snes-fixtures

TEMPLATES := $(OUT)/lorom_template.sfc $(OUT)/hirom_template.sfc

.DELETE_ON_ERROR:
.PHONY: all check-tools clean

all: check-tools $(TEMPLATES)

check-tools:
	@missing=""; \
	for spec in \
		"CA65|$(CA65)|install cc65 V2.19 (see testroms/README.md)" \
		"LD65|$(LD65)|install cc65 V2.19 (see testroms/README.md)" \
		"WLA_SPC700|$(WLA_SPC700)|run tools/build-wla-dx.sh (see testroms/README.md)" \
		"WLALINK|$(WLALINK)|run tools/build-wla-dx.sh (see testroms/README.md)" \
		"PYTHON|$(PYTHON)|install Python 3"; do \
		var=$${spec%%|*}; rest=$${spec#*|}; cmd=$${rest%%|*}; hint=$${rest#*|}; \
		if ! command -v "$$cmd" >/dev/null 2>&1; then \
			printf 'error: missing required SNES fixture tool %s (%s) — %s\n' "$$var" "$$cmd" "$$hint" >&2; \
			missing=1; \
		fi; \
	done; \
	if [ -n "$$missing" ]; then exit 1; fi

$(OUT):
	mkdir -p "$@"

$(OUT)/spc_echo.o: spc_echo.s | check-tools $(OUT)
	"$(WLA_SPC700)" -o "$@" "$<"

$(OUT)/spc_echo.link: $(OUT)/spc_echo.o | $(OUT)
	printf '[objects]\n%s\n' "$<" > "$@"

$(OUT)/spc_echo.bin: $(OUT)/spc_echo.o $(OUT)/spc_echo.link | check-tools $(OUT)
	"$(WLALINK)" -b "$(OUT)/spc_echo.link" "$@"

$(OUT)/lorom_template.o: lorom_template.s snes_common.inc $(OUT)/spc_echo.bin | check-tools $(OUT)
	"$(CA65)" --cpu 65816 --bin-include-dir "$(OUT)" -o "$@" "$<"

$(OUT)/lorom_template.sfc: $(OUT)/lorom_template.o lorom.cfg fix_checksum.py | check-tools $(OUT)
	"$(LD65)" -C lorom.cfg -o "$@" "$<"
	"$(PYTHON)" fix_checksum.py --map lorom "$@"

$(OUT)/hirom_template.o: hirom_template.s snes_common.inc $(OUT)/spc_echo.bin | check-tools $(OUT)
	"$(CA65)" --cpu 65816 --bin-include-dir "$(OUT)" -o "$@" "$<"

$(OUT)/hirom_template.sfc: $(OUT)/hirom_template.o hirom.cfg fix_checksum.py | check-tools $(OUT)
	"$(LD65)" -C hirom.cfg -o "$@" "$<"
	"$(PYTHON)" fix_checksum.py --map hirom "$@"

clean:
	rm -f "$(OUT)/spc_echo.o" "$(OUT)/spc_echo.link" "$(OUT)/spc_echo.bin" \
		"$(OUT)/lorom_template.o" "$(OUT)/lorom_template.sfc" \
		"$(OUT)/hirom_template.o" "$(OUT)/hirom_template.sfc"
