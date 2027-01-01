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
include KIT_A2G_TC334_LITE/examples.mk

EXAMPLES := $(DEVICES:%=BaseFramework_%) BlinkyLed_TC39x heartbeat heartbeat_fd \
    $(KIT_EXAMPLES) $(KIT_EXAMPLES_TC334)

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
