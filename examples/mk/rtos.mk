# Rules for the examples with an operating system: missing submodules, and goil. Included by
# examples/Makefile.
#
# Requirements: None
# Plans: 47@plans/20270101_184050_rtos-ports-and-xcp-blink.md

# Without the submodule the files do not exist, and make comes here.
define missing
$($(1).sources):
	@echo "$$@ is missing. Run: $($(1).submodule)" >&2; exit 1
endef
$(foreach s,FreeRTOS ChibiOS Trampoline,$(eval $(call missing,$(s))))

$(GOIL):
	@echo "$@ is missing. Run: make -C examples goil" >&2; exit 1

# goil reads its templates from one folder. So those of the port are put into a copy of the others.
GOIL_TEMPLATES := $(OUT_ROOT)/goil-templates
$(GOIL_TEMPLATES)/ready: $(shell find $(TRAMPOLINE_PORT)/templates -type f) $(firstword $(Trampoline.sources))
	@rm -rf $(@D) && mkdir -p $(@D)
	@cp -R $(TRAMPOLINE)/goil/templates/. $(TRAMPOLINE_PORT)/templates/. $(@D)
	@touch $@

# $(call goil,NAME): the C and header files from the OIL file of an example, in the folder of its objects.
define goil
$($(1).generated) &: $($(1).oil) $(GOIL) $(GOIL_TEMPLATES)/ready
	$$(call say,GOIL,$($(1).obj)/oil)
	@mkdir -p $($(1).obj)
	@cp $($(1).oil) $($(1).obj)/$(1).oil
	$(Q)cd $($(1).obj) && $(abspath $(GOIL)) --no-color --target=tricore/tc3xx \
	    --templates=$(abspath $(GOIL_TEMPLATES))/ --project=oil $(1).oil > goil.txt || { cat goil.txt >&2; exit 1; }
	@touch $($(1).generated)
endef
$(foreach e,$(EXAMPLES),$(if $($(e).oil),$(eval $(call goil,$(e)))))
