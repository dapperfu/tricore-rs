# The examples of KIT_A2G_TC375_LITE. Included by mk/examples.mk.
#
# Every example takes its folder, the shared board code and the parts of common/
# that it names. CPU1 and CPU2 sleep, except in
# Multicore_Blink and Full_Board_Demo.
#
# Requirements: None
# Plans: 55@plans/20270101_134256_tc375-lite-kit-examples.md

KIT := KIT_A2G_TC375_LITE

# $(call kit_example,CATEGORY/NAME,PARTS OF common/)
define kit_example
KIT_EXAMPLES += $(notdir $(1))
# The iLLD configuration of can/ is that of this board.
$(notdir $(1)).library := can
$(notdir $(1)).folders := $(KIT)/$(1) $(addprefix $(KIT)/common/,$(2)) $(KIT)/board
endef

$(eval $(call kit_example,basics/Hello_World,board idle))
$(eval $(call kit_example,basics/Multicore_Blink,))
$(eval $(call kit_example,analog/ADC_Pot,board idle uart pot))
$(eval $(call kit_example,analog/Die_Temperature,board idle uart))
$(eval $(call kit_example,timers/GTM_PWM_Pot,board idle pot pwm))
$(eval $(call kit_example,timers/GTM_PWM_Measure,board idle))
$(eval $(call kit_example,timers/GPT12_Timer_Interrupt,board idle))
$(eval $(call kit_example,communication/UART_Shell,board idle uart pot))
$(eval $(call kit_example,communication/SPI_Loopback,board idle))
$(eval $(call kit_example,system/DMA_CRC,board idle))
$(eval $(call kit_example,safety/SMU_Alarm,board idle))
$(eval $(call kit_example,safety/Watchdog_Reset,board idle uart))
$(eval $(call kit_example,applications/Buttons_Pot_CAN,board idle pot pwm can xcp))
$(eval $(call kit_example,applications/LED_Blink_XCP,board idle pot can xcp))
$(eval $(call kit_example,applications/Full_Board_Demo,board uart pot pwm can xcp eeprom))

# Examples with XCP have a DBC file, an A2L file and a test that speaks XCP.
KIT_XCP := Buttons_Pot_CAN LED_Blink_XCP Full_Board_Demo
$(foreach e,$(KIT_XCP),\
    $(eval $(e).dbc := $(KIT)/applications/$(e)/$(e).dbc)\
    $(eval $(e).a2l := $(KIT)/applications/$(e)/$(e).a2l)\
    $(eval $(e).xcp_test := $(KIT)/applications/$(e)/sil_test.py))
