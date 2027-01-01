# The examples, and the configurations of iLLD that they are built with.
#
# A configuration is one library of all iLLD modules, compiled with one
# Ifx_Cfg.h:
#   NAME.device   device, as in illd.mk
#   NAME.config   folder of Ifx_Cfg.h
#   NAME.defines  what this Ifx_Cfg.h leaves out
#
# An example is one ELF file:
#   NAME.library  its configuration
#   NAME.folders  folders of its own sources. All C files in them are built.
#   NAME.dbc      database of its CAN frames. The build makes a header from it.
#   NAME.a2l      its values for an XCP master. The build makes a copy with the
#                 addresses of the ELF file.
#   NAME.xcp_test script that tests it over XCP, for make test
#   NAME.board    board of this test. Default: KIT_A2G_TC375_LITE
#   NAME.stem     path of its ELF, A2L and DBC file without the suffix
#   NAME.obj      folder of its objects, of its map file and of the header
# What an example leaves out comes from the base framework of its device: a file
# of the example replaces the file of the same name there.

CONFIGURATIONS := $(DEVICES) BlinkyLed_TC39x can

$(foreach d,$(DEVICES),\
    $(eval $(d).device := $(d))\
    $(eval $(d).config := $(call framework,$(d))/0_Src/AppSw/CpuGeneric/Config))

BLINKY := $(FRAMEWORKS)/_Examples_TC3xx/BlinkyLed_TC39x/0_Src/AppSw
BlinkyLed_TC39x.device := TC39B
BlinkyLed_TC39x.config := $(BLINKY)/CpuGeneric/Config
# The README of iLLD asks for these two.
BlinkyLed_TC39x.defines := -DDEVICE_TC39XB=1 -DIFX_PIN_PACKAGE_516=1

can.device := TC37A
can.config := can/common

include KIT_A2G_TC375_LITE/examples.mk

$(foreach d,$(DEVICES),\
    $(eval BaseFramework_$(d).library := $(d))\
    $(eval BaseFramework_$(d).folders := $(call framework,$(d))/0_Src/AppSw))

BlinkyLed_TC39x.library := BlinkyLed_TC39x
BlinkyLed_TC39x.folders := $(BLINKY)

# Both heartbeats also speak XCP, with the server of the kit examples.
HEARTBEATS := heartbeat heartbeat_fd
$(foreach e,$(HEARTBEATS),\
    $(eval $(e).library := can)\
    $(eval $(e).folders := can/$(e) can/common $(KIT)/common/xcp $(KIT)/board)\
    $(eval $(e).dbc := can/$(e)/$(e).dbc)\
    $(eval $(e).a2l := can/$(e)/$(e).a2l)\
    $(eval $(e).xcp_test := can/$(e)/sil_test.py))

include KIT_A2G_TC334_LITE/examples.mk

ILLD_EXAMPLES := $(DEVICES:%=BaseFramework_%) BlinkyLed_TC39x
$(foreach e,$(ILLD_EXAMPLES),\
    $(eval $(e).stem := $(OUT)/$(e))\
    $(eval $(e).obj := $(OUT)/obj/$(e)))

# The examples of this project are built in their own folders, for each board. NAME is the program for
# the TC375, and NAME_TC334 that for the TC334. The ELF files are NAME_TC375.elf and NAME_TC334.elf.
# Requirements: None
# Plans: 35@plans/20270101_181748_examples-per-board-build.md
BOARDS := tc334 tc375
EXAMPLES_tc334 := $(KIT_EXAMPLES_TC334)
EXAMPLES_tc375 := $(KIT_EXAMPLES) $(HEARTBEATS)
$(foreach b,$(BOARDS),$(foreach e,$(EXAMPLES_$(b)),\
    $(eval $(e).folder := $(firstword $($(e).folders)))\
    $(eval $(e).build := $($(e).folder)/build_$(b))\
    $(eval $(e).stem := $($(e).folder)/$(notdir $($(e).folder))$(b:tc%=_TC%))\
    $(eval $(e).obj := $($(e).build)/$(TOOLCHAIN))))

EXAMPLES := $(ILLD_EXAMPLES) $(foreach b,$(BOARDS),$(EXAMPLES_$(b)))
