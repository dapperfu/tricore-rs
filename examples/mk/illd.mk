# Where things are in the iLLD release, and how it names them for each device.

ILLD := illd_release_tc3x
BASESW := $(ILLD)/src/BaseSw
DRIVERS := $(BASESW)/iLLD/TC3xx/Tricore
FRAMEWORKS := $(ILLD)/examples

DEVICES := TC33A TC33AED TC35A TC36A TC37A TC37AED TC38A TC39B

# Folder of the device in Infra/Sfr, _Impl and _PinMap.
SFR_TC33A := TC33x
SFR_TC33AED := TC33xED
SFR_TC35A := TC35x
SFR_TC36A := TC36x
SFR_TC37A := TC37x
SFR_TC37AED := TC37xED
SFR_TC38A := TC38x
SFR_TC39B := TC39xB

framework = $(FRAMEWORKS)/BaseFramework_$(1)
linker_script = $(call framework,$(1))/1_ToolEnv/0_Build/1_Config/$(LINKER)

# The folders of single devices are in _Impl, _PinMap and Infra/Sfr.
ILLD_FILES := $(sort $(shell find $(BASESW) -name '*.[ch]'))
COMMON_FILES := $(filter-out \
    $(foreach d,_Impl _PinMap,$(DRIVERS)/$(d)/TC3%) $(BASESW)/Infra/Sfr/%,$(ILLD_FILES))

# $(call illd_sources,DEVICE)
illd_sources = $(filter %.c,$(COMMON_FILES) $(filter \
    $(foreach d,_Impl _PinMap,$(DRIVERS)/$(d)/$(SFR_$(1))/%),$(ILLD_FILES)))

# $(call illd_includes,DEVICE): headers are included by file name as well as by
# a path from one of the first three folders.
illd_includes = $(addprefix -I,$(DRIVERS) $(BASESW)/Service/CpuGeneric $(BASESW)/Infra/Platform \
    $(foreach d,_Impl _PinMap,$(DRIVERS)/$(d)/$(SFR_$(1))) \
    $(BASESW)/Infra/Sfr/$(SFR_$(1)) \
    $(patsubst %/,%,$(sort $(dir $(filter %.h,$(COMMON_FILES))))))
