# The examples of KIT_A2G_TC334_LITE: those of KIT_A2G_TC375_LITE and can, from the same sources, with the
# board description of this kit. NAME_TC334 is the example NAME. Included by mk/examples.mk.
#
# The TC334 has one CPU, so there are none to put to sleep, and Multicore_Blink blinks with one.
#
# Requirements: None
# Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
# Plans: 34@plans/20270101_181748_examples-per-board-build.md

KIT_TC334 := KIT_A2G_TC334_LITE
KIT_TC334.device := TC33A
KIT_TC334.config := $(KIT_TC334)/board
# For Signal.h. Its Ifx_Cfg.h is that of the TC375, and the one above is found first.
KIT_TC334.defines := -idirafter can/common
CONFIGURATIONS += KIT_TC334

TC334_SHARED := $(KIT_EXAMPLES) $(HEARTBEATS)
$(foreach e,$(TC334_SHARED),\
    $(eval $(e)_TC334.library := KIT_TC334)\
    $(eval $(e)_TC334.folders := $(filter-out $(KIT)/board $(KIT)/common/idle,$($(e).folders)) $(KIT_TC334)/board)\
    $(eval $(e)_TC334.dbc := $($(e).dbc))\
    $(eval $(e)_TC334.a2l := $($(e).a2l))\
    $(eval $(e)_TC334.xcp_test := $($(e).xcp_test))\
    $(eval $(e)_TC334.board := KIT_A2G_TC334_LITE))
KIT_EXAMPLES_TC334 := $(TC334_SHARED:%=%_TC334)
