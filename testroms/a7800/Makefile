# SPDX-License-Identifier: MPL-2.0
CA65 ?= ca65
LD65 ?= ld65
PYTHON ?= python3
OUT ?= $(HOME)/.cache/topemu-scratch/a7800-testroms
REPO := $(realpath ../..)
SIGNER := ../../tools/a7800_sign.py

.DELETE_ON_ERROR:
.PHONY: all valid invalid check-out

# The signed fixture needs the user's BIOS and key; without them it is skipped.
all: invalid
	@if [ -n "$$TOP_A7800_BIOS" ] && [ -n "$$TOP_A7800_SIGNING_KEY" ]; then \
		$(MAKE) valid OUT="$(OUT)"; \
	else \
		echo "skipping the signed fixture: set TOP_A7800_BIOS and TOP_A7800_SIGNING_KEY"; \
	fi

valid: $(OUT)/mailbox-valid.bin
invalid: $(OUT)/mailbox-invalid.bin

check-out:
	@out=$$($(PYTHON) -c 'import os, sys; print(os.path.realpath(sys.argv[1]))' "$(OUT)") \
		&& [ -n "$$out" ] || { echo "cannot resolve OUT with PYTHON" >&2; exit 1; }; \
	case "$$out/" in \
		"$(REPO)/"*) echo "OUT must be outside the repository" >&2; exit 1 ;; \
	esac

$(OUT): | check-out
	mkdir -p "$@"

$(OUT)/mailbox.o: mailbox.s | check-out $(OUT)
	$(CA65) -o "$@" "$<"

$(OUT)/mailbox-unsigned.bin: $(OUT)/mailbox.o cart16k.cfg | check-out
	$(LD65) -C cart16k.cfg -o "$@" "$<"

$(OUT)/mailbox-valid.bin: $(OUT)/mailbox-unsigned.bin $(SIGNER) | check-out
	$(PYTHON) $(SIGNER) sign "$<" "$@"

$(OUT)/mailbox-invalid.bin: $(OUT)/mailbox-unsigned.bin $(SIGNER) | check-out
	$(PYTHON) $(SIGNER) invalidate "$<" "$@"

.PHONY: maria-timing
maria-timing: $(OUT)/maria-timing.bin

$(OUT)/maria-timing.o: maria-timing.s | check-out $(OUT)
	$(CA65) -o "$@" "$<"

$(OUT)/maria-timing.bin: $(OUT)/maria-timing.o maria16k.cfg | check-out $(OUT)
	$(LD65) -C maria16k.cfg -o "$@" "$<"
