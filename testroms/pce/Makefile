# SPDX-License-Identifier: MPL-2.0
TOP_PCE_CC65 ?= $(if $(TOP_LYNX_CC65),$(TOP_LYNX_CC65),$(HOME)/.local/opt/top-cc65-5552824)
OUT ?= $(HOME)/.cache/topemu-scratch/pce-fixtures
PYTHON ?= python3

CA65 := $(TOP_PCE_CC65)/bin/ca65
LD65 := $(TOP_PCE_CC65)/bin/ld65
PIN := 555282497c3ecf8b313d87d5973093af19c35bd5
REPO := $(realpath ../..)

.DELETE_ON_ERROR:
.PHONY: all check check-tools oracle
all: $(OUT)/mailbox.pce $(OUT)/mailbox.pce.dbg $(OUT)/cd-boot.bin $(OUT)/cd-boot.bin.dbg
oracle: $(OUT)/mailbox.pce $(OUT)/cpu-oracle.pce $(OUT)/irq-oracle.pce

check: all
	"$(PYTHON)" verify.py "$(OUT)"

check-tools:
	@out=$$("$(PYTHON)" -c 'import os, sys; print(os.path.realpath(sys.argv[1]))' "$(OUT)") \
		&& [ -n "$$out" ] || { echo "cannot resolve OUT with PYTHON" >&2; exit 1; }; \
	case "$$out/" in \
		"$(REPO)/"*) echo "OUT must be outside the repository" >&2; exit 1 ;; \
	esac
	@test "$$(cat "$(TOP_PCE_CC65)/share/doc/cc65/PIN" 2>/dev/null)" = "$(PIN)" \
		&& test -x "$(CA65)" && test -x "$(LD65)" \
		|| { echo "Install the pinned tools with tools/build-cc65.sh first" >&2; exit 1; }

$(OUT): | check-tools
	mkdir -p "$@"

$(OUT)/%.o: %.s mailbox.inc | check-tools $(OUT)
	"$(CA65)" -t pce --cpu huc6280 -g -o "$@" "$<"

$(OUT)/%.pce $(OUT)/%.pce.dbg &: $(OUT)/%.o hucard.cfg | check-tools
	"$(LD65)" -C hucard.cfg --dbgfile "$(OUT)/$*.pce.dbg" -o "$(OUT)/$*.pce" "$<"

$(OUT)/cd-boot.bin $(OUT)/cd-boot.bin.dbg &: $(OUT)/cd-boot.o cd.cfg | check-tools
	"$(LD65)" -C cd.cfg --dbgfile "$(OUT)/cd-boot.bin.dbg" -o "$(OUT)/cd-boot.bin" "$<"
