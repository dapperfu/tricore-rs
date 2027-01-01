# Rules for the libraries and the examples. Each rule carries its own paths and
# flags, so targets can be built in parallel and in any order.

# One place for the messages. V=1 shows the commands.
Q := $(if $(filter 1,$(V)),,@)
say = @printf '  %-4s %s\n' $(1) $(2:$(OUT)/%=%)

# The tools and their flags. The file changes only when one of them does, and
# then everything is built again. Several make at the same time each write their own copy.
TOOLS := $(OUT)/tools.txt
$(TOOLS): FORCE
	@mkdir -p $(@D)
	@command -v $(CC) >/dev/null || { echo "$(CC) is not found. Set TRICORE_GCC to the prefix of the compiler, for example TRICORE_GCC=/opt/gcc/bin/tricore-elf-" >&2; exit 1; }
	@{ command -v $(CC); $(CC) --version | head -n 1; echo '$(CFLAGS) $(LDFLAGS) $(LDLIBS)'; } > $@.$$$$; \
	if cmp -s $@.$$$$ $@; then rm $@.$$$$; else mv $@.$$$$ $@; fi
FORCE:

# $(call compile,OBJECT,SOURCE,FLAGS,ORDER-ONLY PREREQUISITES)
define compile
OBJECTS += $(1)
$(1): $(2) $(TOOLS) | $(4)
	$$(call say,CC,$$@)
	@mkdir -p $$(@D)
	$(Q)$(CC) $(CFLAGS) $(3) -MMD -MP -c $$< -o $$@
endef

# $(call flags,CONFIGURATION)
flags = $($(1).defines) -I$($(1).config) \
    -I$(call framework,$($(1).device))/0_Src/AppSw/Tricore/Cfg_Ssw \
    $(call illd_includes,$($(1).device))

# $(call library,CONFIGURATION)
define library
$(1).flags := $$(call flags,$(1))
$(1).objects := $$(patsubst $(BASESW)/%.c,$(OUT)/lib/$(1)/%.o,$$(call illd_sources,$($(1).device)))
$$(foreach o,$$($(1).objects),$$(eval $$(call \
    compile,$$(o),$$(o:$(OUT)/lib/$(1)/%.o=$(BASESW)/%.c),$$($(1).flags))))
$(OUT)/lib/$(1)/libilld.a: $$($(1).objects)
	$$(call say,AR,$$@)
	@rm -f $$@
	$(Q)$(AR) rcs $$@ $$^
endef

# Files of the example, then those of the base framework that it does not replace.
# $(call example_sources,OWN FILES,FRAMEWORK FILES)
example_sources = $(1) $(foreach f,$(2),$(if $(filter $(notdir $(f)),$(notdir $(1))),,$(f)))
# The build folders are left out: CMake writes C files there.
c_files = $(sort $(shell find $(1) -name 'build_*' -prune -o -name '*.c' -print))

# $(call example,NAME): the folder of Ifx_Cfg.h comes first, because can/common has one too.
define example
$(1).device := $($($(1).library).device)
$(1).sources := $$(call example_sources,$$(call c_files,$($(1).folders)),$$(call \
    c_files,$$(call framework,$$($(1).device))/0_Src/AppSw))
$(1).objects := $$(patsubst %.c,$($(1).obj)/%.o,$$(notdir $$($(1).sources)))
$(1).header := $(if $($(1).dbc),$($(1).obj)/$(basename $(notdir $($(1).dbc)))_dbc.h)
$$(foreach s,$$($(1).sources),$$(eval $$(call \
    compile,$($(1).obj)/$$(basename $$(notdir $$(s))).o,$$(s),-I$($($(1).library).config) $$(addprefix \
    -I,$($(1).folders)) -I$($(1).obj) $$($($(1).library).flags),$$($(1).header))))
$(if $($(1).dbc),$$($(1).header): $($(1).dbc) tools/dbc_header.py
	$$(call say,DBC,$$@)
	@mkdir -p $$(@D)
	$(Q)$(PYTHON) tools/dbc_header.py $$< > $$@.new && mv $$@.new $$@)
$($(1).stem).elf: $$($(1).objects) $(OUT)/lib/$($(1).library)/libilld.a $$(call linker_script,$$($(1).device))
	$$(call say,LD,$$@)
	$(Q)$(CC) $(LDFLAGS) -T $$(call linker_script,$$($(1).device)) -Wl,-Map=$($(1).obj)/$(1).map \
	    $$($(1).objects) -Wl,--whole-archive $(OUT)/lib/$($(1).library)/libilld.a \
	    -Wl,--no-whole-archive $(LDLIBS) -o $$@
$(if $($(1).a2l),$($(1).stem).a2l: $($(1).stem).elf $($(1).a2l) $(wildcard $(addsuffix /*.aml,$($(1).folders))) tools/a2l_addresses.py
	$$(call say,A2L,$$@)
	$(Q)$(NM) -S $$< | $(PYTHON) tools/a2l_addresses.py $($(1).a2l) > $$@.new && mv $$@.new $$@)
$(if $($(1).dbc),$($(1).stem).dbc: $($(1).dbc) $$($(1).header)
	$$(call say,DBC,$$@)
	$(Q)cp $$< $$@)
.PHONY: $(1) a2l-$(1) dbc-$(1)
$(1): $($(1).stem).elf a2l-$(1) dbc-$(1)
a2l-$(1): $(if $($(1).a2l),$($(1).stem).a2l)
dbc-$(1): $(if $($(1).dbc),$($(1).stem).dbc)
endef

$(foreach c,$(CONFIGURATIONS),$(eval $(call library,$(c))))
$(foreach e,$(EXAMPLES),$(eval $(call example,$(e))))

-include $(wildcard $(OBJECTS:.o=.d))
