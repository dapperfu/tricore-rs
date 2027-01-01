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
#   NAME.board    board of this test
#   NAME.more_sources   single C files from other folders, such as those of an operating system
#   NAME.more_includes  folders of their header files
#   NAME.oil      OIL file of Trampoline. goil makes C files from it.
#   NAME.generated      these files
#   NAME.stem     path of its ELF, A2L and DBC file without the suffix
#   NAME.obj      folder of its objects, of its map file and of the header
# What an example leaves out comes from the base framework of its device: a file
# of the example replaces the file of the same name there.

CONFIGURATIONS := $(DEVICES) BlinkyLed_TC39x KIT_TC334 KIT_TC375

$(foreach d,$(DEVICES),\
    $(eval $(d).device := $(d))\
    $(eval $(d).config := $(call framework,$(d))/0_Src/AppSw/CpuGeneric/Config))

BLINKY := $(FRAMEWORKS)/_Examples_TC3xx/BlinkyLed_TC39x/0_Src/AppSw
BlinkyLed_TC39x.device := TC39B
BlinkyLed_TC39x.config := $(BLINKY)/CpuGeneric/Config
# The README of iLLD asks for these two.
BlinkyLed_TC39x.defines := -DDEVICE_TC39XB=1 -DIFX_PIN_PACKAGE_516=1

KIT_TC334.device := TC33A
KIT_TC334.config := KIT_A2G_TC334_LITE/board
KIT_TC375.device := TC37A
KIT_TC375.config := KIT_A2G_TC375_LITE/board

$(foreach d,$(DEVICES),\
    $(eval BaseFramework_$(d).library := $(d))\
    $(eval BaseFramework_$(d).folders := $(call framework,$(d))/0_Src/AppSw))

BlinkyLed_TC39x.library := BlinkyLed_TC39x
BlinkyLed_TC39x.folders := $(BLINKY)

ILLD_EXAMPLES := $(DEVICES:%=BaseFramework_%) BlinkyLed_TC39x
$(foreach e,$(ILLD_EXAMPLES),\
    $(eval $(e).stem := $(OUT)/$(e))\
    $(eval $(e).obj := $(OUT)/obj/$(e)))

# The examples of this project are built in their own folders, for the boards that they are for. NAME is
# the program for the TC375, and NAME_TC334 that for the TC334. The ELF files are NAME_TC375.elf and
# NAME_TC334.elf.
# Requirements: None
# Plans: 35@plans/20270101_181748_examples-per-board-build.md
# Plans: 33@plans/20270101_182630_examples-sorted-by-board.md
BOARDS := tc334 tc375
chip = $(1:tc%=TC%)
suffix_tc334 := _TC334
# The TC334 has no other CPUs to put to sleep.
parts_without_tc334 := idle

# $(call kit_example,FOLDER,BOARDS,PARTS OF shared/common/,OTHER FOLDERS,NAME). The DBC file, the A2L file and
# the test over XCP are in FOLDER, if the example has them. NAME is that of the folder if it is left out.
kit_example = $(foreach b,$(2),$(call board_example,$(1),$(b),$(3),$(4),$(or $(5),$(notdir $(1)))$(suffix_$(b)),$(or $(5),$(notdir $(1)))))
define board_example
EXAMPLES_$(2) += $(5)
$(5).library := KIT_$(call chip,$(2))
$(5).folder := $(1)
$(5).folders := $(1) $(4) $(addprefix shared/common/,$(filter-out $(parts_without_$(2)),$(3))) KIT_A2G_$(call chip,$(2))_LITE/board
$(5).dbc := $(wildcard $(1)/$(6).dbc)
$(5).a2l := $(wildcard $(1)/$(6).a2l)
$(5).xcp_test := $(wildcard $(1)/sil_test.py)
$(5).board := KIT_A2G_$(call chip,$(2))_LITE
$(5).build := $(1)/build_$(2)
$(5).stem := $(1)/$(6)_$(call chip,$(2))
$(5).obj := $(1)/build_$(2)/$(TOOLCHAIN)

endef

include shared/examples.mk KIT_A2G_TC334_LITE/examples.mk KIT_A2G_TC375_LITE/examples.mk rtos/examples.mk

EXAMPLES := $(ILLD_EXAMPLES) $(foreach b,$(BOARDS),$(EXAMPLES_$(b)))

# What goil writes. With the header files, or make would compare objects with the old ones.
OIL_FILES := tpl_app_config.c tpl_dispatch_table.c tpl_invoque.c \
    tpl_app_config.h tpl_app_custom_types.h tpl_app_define.h tpl_os.h tpl_service_ids.h
$(foreach e,$(EXAMPLES),$(if $($(e).oil),\
    $(eval $(e).generated := $(OIL_FILES:%=$($(e).obj)/oil/%))\
    $(eval $(e).more_includes += $($(e).obj)/oil)))
