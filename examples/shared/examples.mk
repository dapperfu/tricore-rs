# The examples for both Lite Kits. Included by mk/examples.mk.
#
# CPU1 and CPU2 of the TC375 sleep, except in Full_Board_Demo and in the folder can.
#
# Requirements: None
# Plans: 55@plans/20270101_134256_tc375-lite-kit-examples.md
# Plans: 33@plans/20270101_182630_examples-sorted-by-board.md

BOTH := tc334 tc375

$(eval $(call kit_example,shared/basics/Hello_World,$(BOTH),board idle))
$(eval $(call kit_example,shared/basics/Blink6,$(BOTH),board idle pot can signal xcp))
$(eval $(call kit_example,shared/analog/ADC_Pot,$(BOTH),board idle uart pot))
$(eval $(call kit_example,shared/analog/Die_Temperature,$(BOTH),board idle uart))
$(eval $(call kit_example,shared/timers/GTM_PWM_Pot,$(BOTH),board idle pot pwm))
$(eval $(call kit_example,shared/timers/GTM_PWM_Measure,$(BOTH),board idle))
$(eval $(call kit_example,shared/timers/GPT12_Timer_Interrupt,$(BOTH),board idle))
$(eval $(call kit_example,shared/communication/UART_Shell,$(BOTH),board idle uart pot))
$(eval $(call kit_example,shared/communication/SPI_Loopback,$(BOTH),board idle))
$(eval $(call kit_example,shared/system/DMA_CRC,$(BOTH),board idle))
$(eval $(call kit_example,shared/safety/SMU_Alarm,$(BOTH),board idle))
$(eval $(call kit_example,shared/safety/Watchdog_Reset,$(BOTH),board idle uart))
$(eval $(call kit_example,shared/applications/Buttons_Pot_CAN,$(BOTH),board idle pot pwm can signal xcp))
$(eval $(call kit_example,shared/applications/LED_Blink_XCP,$(BOTH),board idle pot can signal xcp))
$(eval $(call kit_example,shared/applications/Full_Board_Demo,$(BOTH),board uart pot pwm can signal xcp eeprom))

# Two with interrupts and their own board code. They share the XCP server and the signals with the others.
$(eval $(call kit_example,shared/can/heartbeat,$(BOTH),signal xcp,shared/can/common))
$(eval $(call kit_example,shared/can/heartbeat_fd,$(BOTH),signal xcp,shared/can/common))
