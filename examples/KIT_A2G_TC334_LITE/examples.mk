# The examples for the TC334 Lite Kit alone. Those for both kits are in shared. Included by mk/examples.mk.
#
# Requirements: None
# Plans: 33@plans/20270101_182630_examples-sorted-by-board.md

$(eval $(call kit_example,KIT_A2G_TC334_LITE/basics/Task_Scheduler,tc334,board uart pot))
$(eval $(call kit_example,KIT_A2G_TC334_LITE/system/Stack_Monitor,tc334,board uart))
$(eval $(call kit_example,KIT_A2G_TC334_LITE/system/Flash_Settings,tc334,board uart pwm))
