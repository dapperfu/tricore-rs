# The examples with an operating system. Included by mk/examples.mk.
#
# The systems are submodules in third-party, their ports are in ports/. Trampoline also needs goil, which
# makes C files from the OIL file of an example: `make goil` fetches it, or GOIL=/path/to/goil selects one.
#
# Requirements: None
# Plans: 47@plans/20270101_184050_rtos-ports-and-xcp-blink.md
# Plans: 60@plans/20270101_190157_rtos-switch-pwm-xcp.md

THIRD_PARTY := ../third-party
PORTS := ../ports

# What all ports share. A system without SYSCALL leaves TcSystemCall.c out.
RTOS_PORT := $(PORTS)/common
RTOS_PORT_SOURCES := $(addprefix $(RTOS_PORT)/,TcContext.c TcEntry.c TcTick.c)

# For each system:
#   NAME.sources    its C files
#   NAME.includes   its folders with header files
#   NAME.submodule  how to fetch it
FREERTOS := $(THIRD_PARTY)/FreeRTOS/FreeRTOS/Source
FreeRTOS.submodule := git submodule update --init third-party/FreeRTOS && git -C third-party/FreeRTOS submodule update --init FreeRTOS/Source
FreeRTOS.sources := $(addprefix $(FREERTOS)/,tasks.c list.c queue.c)
FreeRTOS.port := $(PORTS)/FreeRTOS/port.c $(RTOS_PORT)/TcSystemCall.c
FreeRTOS.includes := $(FREERTOS)/include $(PORTS)/FreeRTOS

CHIBIOS := $(THIRD_PARTY)/ChibiOS/os
ChibiOS.submodule := git submodule update --init third-party/ChibiOS
ChibiOS.sources := $(addprefix $(CHIBIOS)/rt/src/,chsys.c chsafety.c chrfcu.c chdebug.c chtrace.c chvt.c \
    chschd.c chinstances.c chthreads.c chtm.c chstats.c chregistry.c chsem.c chmtx.c chcond.c chevents.c \
    chmsg.c chdynamic.c)
ChibiOS.port := $(PORTS)/ChibiOS/chcore.c
ChibiOS.includes := $(addprefix $(CHIBIOS)/,license rt/include oslib/include common/portability/GCC) $(PORTS)/ChibiOS

TRAMPOLINE := $(THIRD_PARTY)/trampoline
TRAMPOLINE_PORT := $(PORTS)/trampolineos
GOIL_FOLDER := ../target/goil
GOIL ?= $(GOIL_FOLDER)/goil
Trampoline.submodule := git submodule update --init third-party/trampoline
Trampoline.sources := $(addprefix $(TRAMPOLINE)/os/,tpl_os_kernel.c tpl_os_timeobj_kernel.c tpl_os_action.c \
    tpl_os_error.c tpl_os_os.c tpl_os_os_kernel.c tpl_os_interrupt_kernel.c tpl_os_task_kernel.c \
    tpl_os_resource_kernel.c tpl_os_alarm_kernel.c)
# This one only compiles when the OIL file has an EVENT.
Trampoline.event_sources := $(TRAMPOLINE)/os/tpl_os_event_kernel.c
Trampoline.port := $(TRAMPOLINE_PORT)/machines/tricore/tpl_machine_tricore.c $(RTOS_PORT)/TcSystemCall.c
Trampoline.includes := $(TRAMPOLINE)/os $(TRAMPOLINE)/debug $(TRAMPOLINE_PORT)/machines/tricore

# $(call rtos_example,FOLDER,SYSTEM,PARTS OF shared/common/). FOLDER has the code in common, with the A2L file,
# the DBC file and the test over XCP, and a folder for each system. The program is NAME_SYSTEM.
define rtos_example
$(call kit_example,$(1)/$(2),$(BOARDS),idle can xcp $(3),$(1)/common rtos/common,$(notdir $(1))_$(2))
$(foreach b,$(BOARDS),$(call rtos_board,$(notdir $(1))_$(2)$(suffix_$(b)),$(1)/common,$(notdir $(1)),$(2),$(wildcard $(1)/$(2)/$(notdir $(1)).oil)))
endef
define rtos_board
$(1).dbc := $(2)/$(3).dbc
$(1).a2l := $(2)/$(3).a2l
$(1).xcp_test := $(2)/sil_test.py
$(1).more_sources := $($(4).sources) $(if $(5),$(if $(shell grep -w EVENT $(5)),$($(4).event_sources))) $($(4).port) $(RTOS_PORT_SOURCES)
$(1).more_includes := $($(4).includes) $(RTOS_PORT)
$(1).oil := $(5)

endef

$(eval $(call rtos_example,rtos/SimpleXCPBlink,FreeRTOS))
$(eval $(call rtos_example,rtos/SimpleXCPBlink,ChibiOS))
$(eval $(call rtos_example,rtos/SimpleXCPBlink,Trampoline))
$(eval $(call rtos_example,rtos/SwitchPwmXCP,FreeRTOS,pot signal))
$(eval $(call rtos_example,rtos/SwitchPwmXCP,ChibiOS,pot signal))
$(eval $(call rtos_example,rtos/SwitchPwmXCP,Trampoline,pot signal))
