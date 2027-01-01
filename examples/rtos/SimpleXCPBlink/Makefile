# SimpleXCPBlink with each operating system. `make` builds all, and every goal of the three folders works
# here too: tc334, tc375, cmake-tc334, cmake-tc375, a2l, dbc, test, test-tc334, test-tc375, clean.
SYSTEMS := FreeRTOS ChibiOS Trampoline
GOALS := all tc334 tc375 cmake-tc334 cmake-tc375 a2l dbc test test-tc334 test-tc375 clean

.DEFAULT_GOAL := all
.PHONY: $(GOALS)
# One after the other, because they build the same iLLD library. Each of them uses the jobs of -j.
$(GOALS):
	+@for system in $(SYSTEMS); do $(MAKE) --no-print-directory -C $$system $@ || exit 1; done
