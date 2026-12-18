# SPDX-License-Identifier: MPL-2.0
CA65 ?= ca65
LD65 ?= ld65
OUT ?= $(HOME)/.cache/topemu-scratch/371
ROMS := timer mirrors sync cells late eeprom keypad driving audio pointer mindlink compumate beam
TIER2 := ef df bf f0 sb x07 mdm fc 3e 3eplus 4in1 8in1 cm fa2 wd 4a50 dpc
# Guest-fault fixtures (issue #409), one image per rule. Variants 5 and 10 are
# F8 cartridges: two copies of the same 4 KiB bank.
FAULTS := 0 1 2 3 4 6 7 8 9 11
F8FAULTS := 5 10
IMAGES := $(addprefix $(OUT)/,$(addsuffix .a26,$(ROMS) $(TIER2)))
IMAGES += $(foreach n,$(FAULTS) $(F8FAULTS),$(OUT)/faults$(n).a26)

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

# Tier-2 bank walkers (cartridge spec; issue #390). Each image concatenates one
# assembled copy per bank. NAME:BANKS:T1,T2,T3 for the linear 4 KiB boards.
define walker
$(OUT)/$(1).a26: bank4k.s $(or $(7),rom4k.cfg) | $(OUT)
	set -e; : > "$$@"; \
	for b in $$$$(seq 0 $$$$(($(2) - 1))); do \
	  $(CA65) -D SCHEME_$(3) -D BANKID=$$$$b -D T1=$(4) -D T2=$(5) -D T3=$(6) \
	    -o "$(OUT)/$(1)_$$$$b.o" bank4k.s; \
	  $(LD65) -C $(or $(7),rom4k.cfg) -o "$(OUT)/$(1)_$$$$b.bin" "$(OUT)/$(1)_$$$$b.o"; \
	  cat "$(OUT)/$(1)_$$$$b.bin" >> "$$@"; \
	  rm -f "$(OUT)/$(1)_$$$$b.o" "$(OUT)/$(1)_$$$$b.bin"; \
	done
endef
$(eval $(call walker,ef,16,EF,7,15,0))
$(eval $(call walker,df,32,DF,20,31,0))
$(eval $(call walker,bf,64,BF,33,63,0))
$(eval $(call walker,f0,16,F0,0,0,0))
$(eval $(call walker,sb,32,SB,3,17,0))
$(eval $(call walker,x07,16,X07,5,14,2))
$(eval $(call walker,mdm,8,MDM,2,5,7))
$(eval $(call walker,fc,8,FC,3,6,1))
$(eval $(call walker,cm,4,CM,1,2,0))
$(eval $(call walker,fa2,7,FA2,3,6,1,rom4k_fa.cfg))

# 3E: five 2 KiB banks, the last one holds the code. 3E+: eight 1 KiB banks,
# bank 0 holds the code (segment 3 at power-on).
$(OUT)/3e.a26: bank3e.s rom3e.cfg plain.s plain.cfg | $(OUT)
	set -e; : > "$@"; \
	for b in 0 1 2 3; do \
	  $(CA65) -D BANKID=$$b -o "$(OUT)/3e_p.o" plain.s; \
	  $(LD65) -C plain.cfg -D BANKSIZE=2048 -o "$(OUT)/3e_p.bin" "$(OUT)/3e_p.o"; \
	  cat "$(OUT)/3e_p.bin" >> "$@"; \
	done; \
	$(CA65) -D SCHEME_3E -o "$(OUT)/3e_c.o" bank3e.s; \
	$(LD65) -C rom3e.cfg -o "$(OUT)/3e_c.bin" "$(OUT)/3e_c.o"; \
	cat "$(OUT)/3e_c.bin" >> "$@"; \
	rm -f "$(OUT)"/3e_p.* "$(OUT)"/3e_c.*

$(OUT)/3eplus.a26: bank3e.s rom3eplus.cfg plain.s plain.cfg | $(OUT)
	set -e; \
	$(CA65) -D SCHEME_3EPLUS -o "$(OUT)/3p_c.o" bank3e.s; \
	$(LD65) -C rom3eplus.cfg -o "$@" "$(OUT)/3p_c.o"; \
	for b in 1 2 3 4 5 6 7; do \
	  $(CA65) -D BANKID=$$b -o "$(OUT)/3p_p.o" plain.s; \
	  $(LD65) -C plain.cfg -D BANKSIZE=1024 -o "$(OUT)/3p_p.bin" "$(OUT)/3p_p.o"; \
	  cat "$(OUT)/3p_p.bin" >> "$@"; \
	done; \
	rm -f "$(OUT)"/3p_*

# Multicarts: n 2 KiB slices, each recording its own number.
define multi
$(OUT)/$(1)in1.a26: multi2k.s rom2k.cfg | $(OUT)
	set -e; : > "$$@"; \
	for g in $$$$(seq 0 $$$$(($(1) - 1))); do \
	  $(CA65) -D GAME=$$$$g -o "$(OUT)/$(1)in1_$$$$g.o" multi2k.s; \
	  $(LD65) -C rom2k.cfg -o "$(OUT)/$(1)in1_$$$$g.bin" "$(OUT)/$(1)in1_$$$$g.o"; \
	  cat "$(OUT)/$(1)in1_$$$$g.bin" >> "$$@"; \
	  rm -f "$(OUT)/$(1)in1_$$$$g.o" "$(OUT)/$(1)in1_$$$$g.bin"; \
	done
endef
$(eval $(call multi,4))
$(eval $(call multi,8))

# WD: eight 1 KiB banks, bank 3 holds the code (window 3 in layouts 0, 1 and 3).
$(OUT)/wd.a26: wd.s wdbank.s romwd.cfg plain.cfg | $(OUT)
	set -e; : > "$@"; \
	for b in 0 1 2 4 5 6 7; do \
	  $(CA65) -D BANKID=$$b -o "$(OUT)/wd_p$$b.o" wdbank.s; \
	  $(LD65) -C plain.cfg -D BANKSIZE=1024 -o "$(OUT)/wd_p$$b.bin" "$(OUT)/wd_p$$b.o"; \
	done; \
	$(CA65) -o "$(OUT)/wd_c.o" wd.s; \
	$(LD65) -C romwd.cfg -o "$(OUT)/wd_c.bin" "$(OUT)/wd_c.o"; \
	cat "$(OUT)/wd_p0.bin" "$(OUT)/wd_p1.bin" "$(OUT)/wd_p2.bin" "$(OUT)/wd_c.bin" \
	  "$(OUT)/wd_p4.bin" "$(OUT)/wd_p5.bin" "$(OUT)/wd_p6.bin" "$(OUT)/wd_p7.bin" > "$@"; \
	rm -f "$(OUT)"/wd_*

# 4A50: 128 KiB, page p of L holds p and page p of H holds 255 - p.
$(OUT)/4a50.a26: fourafty.s rom4a50.cfg | $(OUT)
	set -e; \
	$(CA65) -o "$(OUT)/4a_c.o" fourafty.s; \
	$(LD65) -C rom4a50.cfg -o "$@" "$(OUT)/4a_c.o"; \
	rm -f "$(OUT)"/4a_*

# DPC: bank 0 is filler, bank 1 holds the code, then a zero 2 KiB display ROM.
$(OUT)/dpc.a26: dpc.s rom4k_dpc.cfg | $(OUT)
	set -e; \
	$(CA65) -o "$(OUT)/dpc_c.o" dpc.s; \
	$(LD65) -C rom4k_dpc.cfg -o "$(OUT)/dpc_c.bin" "$(OUT)/dpc_c.o"; \
	{ head -c 4096 /dev/zero | tr '\0' '\352'; cat "$(OUT)/dpc_c.bin"; \
	  head -c 2048 /dev/zero; } > "$@"; \
	rm -f "$(OUT)"/dpc_c.*

# Guest-fault fixtures: faults.s assembled with -D FAULT=n.
define fault
$(OUT)/faults$(1).a26: faults.s rom4k.cfg | $(OUT)
	set -e; $(CA65) -D FAULT=$(1) -o "$(OUT)/faults$(1).o" faults.s; \
	$(LD65) -C rom4k.cfg -o "$$@" "$(OUT)/faults$(1).o"; \
	rm -f "$(OUT)/faults$(1).o"
endef
$(foreach n,$(FAULTS),$(eval $(call fault,$(n))))

define f8fault
$(OUT)/faults$(1).a26: faults.s rom4k_hot.cfg | $(OUT)
	set -e; $(CA65) -D FAULT=$(1) -o "$(OUT)/faults$(1).o" faults.s; \
	$(LD65) -C rom4k_hot.cfg -o "$(OUT)/faults$(1).bin" "$(OUT)/faults$(1).o"; \
	cat "$(OUT)/faults$(1).bin" "$(OUT)/faults$(1).bin" > "$$@"; \
	rm -f "$(OUT)/faults$(1).o" "$(OUT)/faults$(1).bin"
endef
$(foreach n,$(F8FAULTS),$(eval $(call f8fault,$(n))))
