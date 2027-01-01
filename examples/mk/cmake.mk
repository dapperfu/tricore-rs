# The CMake build of an example. Included by examples/Makefile after the rules.
#
#   make cmake-NAME     configure and build NAME with CMake, in its build folder
#   make describe-NAME  print what cmake/example.cmake needs to build NAME
#
# CMake gets the sources and the flags from here, so that the two builds cannot
# differ. Its paths are absolute, because it compiles in the build folder.
#
# Requirements: None
# Plans: 36@plans/20270101_181748_examples-per-board-build.md

CMAKE ?= cmake

# $(call absolute,FLAGS): folders stand after -I, or alone after -idirafter.
absolute = $(foreach f,$(1),$(if $(filter -I%,$(f)),-I$(abspath $(f:-I%=%)),$(if $(filter -%,$(f)),$(f),$(abspath $(f)))))

set = $(info set($(1) "$(2)"))
set_list = $(info set($(1) $(foreach f,$(2),"$(f)")))

CMAKE_EXAMPLES := $(foreach b,$(BOARDS),$(EXAMPLES_$(b)))
.PHONY: $(CMAKE_EXAMPLES:%=describe-%) $(CMAKE_EXAMPLES:%=cmake-%) $(BOARDS:%=cmake-%)

$(CMAKE_EXAMPLES:%=describe-%): describe-%:
	$(call set,EXAMPLE_OUTPUT,$(notdir $($*.stem)))
	$(call set_list,EXAMPLE_SOURCES,$(abspath $($*.sources)))
	$(call set,EXAMPLE_FLAGS,$(call absolute,$(CFLAGS) $(addprefix -I,$($*.folders) $($*.more_includes)) $($($*.library).flags)))
	$(call set,EXAMPLE_LINK_FLAGS,$(LDFLAGS))
	$(call set,EXAMPLE_LINK_LIBRARIES,$(LDLIBS))
	$(call set,EXAMPLE_LINKER_SCRIPT,$(abspath $(call linker_script,$($*.device))))
	$(call set,EXAMPLE_ILLD_GOAL,$(OUT)/lib/$($*.library)/libilld.a)
	$(call set,EXAMPLE_ILLD,$(abspath $(OUT)/lib/$($*.library)/libilld.a))
	$(call set,EXAMPLE_DBC,$(abspath $($*.dbc)))
	$(call set,EXAMPLE_A2L,$(abspath $($*.a2l)))
	$(call set_list,EXAMPLE_AML,$(abspath $(wildcard $(addsuffix /*.aml,$($*.folders)))))
	$(call set_list,EXAMPLE_GENERATED,$(abspath $($*.generated)))
	$(call set_list,EXAMPLE_GENERATED_GOALS,$($*.generated))
	$(call set,EXAMPLE_OIL,$(abspath $($*.oil)))
	$(call set_list,EXAMPLE_MAKEFILES,$(abspath $(filter-out %.d,$(MAKEFILE_LIST))))
	@:

# The library is built first, so that several examples do not build it at the same time.
$(CMAKE_EXAMPLES:%=cmake-%): cmake-%:
	@$(CMAKE) -S $($*.folder) -B $($*.build) -DTRICORE_GCC=$(TRICORE_GCC) -DTOOLCHAIN=$(TOOLCHAIN)
	+@$(CMAKE) --build $($*.build)
$(foreach e,$(CMAKE_EXAMPLES),$(eval cmake-$(e): $(OUT)/lib/$($(e).library)/libilld.a))

$(foreach b,$(BOARDS),$(eval cmake-$(b): $(EXAMPLES_$(b):%=cmake-%)))
