# SPDX-License-Identifier: MPL-2.0
OUT ?= $(HOME)/.cache/topemu/a8/fixtures
CA65 ?= ca65
LD65 ?= ld65

# Rule declarations need escaped spaces. Automatic variables contain the raw paths.
empty :=
space := $(empty) $(empty)
out_path := $(subst $(space),\$(space),$(OUT))

.DELETE_ON_ERROR:
.PHONY: all
all: $(out_path)/smoke.xex

$(out_path):
	mkdir -p "$@"

$(out_path)/%.o: %.s | $(out_path)
	$(CA65) -o "$@" "$<"

$(out_path)/%.xex: $(out_path)/%.o xex.cfg
	$(LD65) -C xex.cfg -o "$@" "$<"
