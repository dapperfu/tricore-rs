# The examples for the TC375 Lite Kit alone. Those for both kits are in shared. Included by mk/examples.mk.
#
# Requirements: None
# Plans: 37@plans/20270101_134256_tc375-lite-kit-examples.md
# Plans: 33@plans/20270101_182630_examples-sorted-by-board.md

# Needs more than one CPU.
$(eval $(call kit_example,KIT_A2G_TC375_LITE/basics/Multicore_Blink,tc375))
