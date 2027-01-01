/*
 * LEDs, button and CAN transceiver of the Lite Kits. Only the standby pin differs.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_181748_examples-per-board-build.md
 */
#include "Board.h"
#include "IfxCan_PinMap.h"
#include "IfxPort.h"
#include "KitBoard.h"

/* The LEDs and the button connect to ground: low is on, and low is pressed. */
#define LED_PORT   (&MODULE_P00)
#define BUTTON     (&MODULE_P00), 7

/* The pull-up of the transceiver keeps it in standby until the pin KIT_CAN_STANDBY drives low. */

const IfxCan_Can_Pins Board_canPins = {
    .txPin     = &IfxCan_TXD00_P20_8_OUT,
    .txPinMode = IfxPort_OutputMode_pushPull,
    .rxPin     = &IfxCan_RXD00B_P20_7_IN,
    .rxPinMode = IfxPort_InputMode_pullUp,
    .padDriver = IfxPort_PadDriver_cmosAutomotiveSpeed1,
};

static void initLed(Board_Led led)
{
    Board_setLed(led, FALSE);
    IfxPort_setPinModeOutput(LED_PORT, led, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);
}

void Board_init(void)
{
    initLed(Board_Led_1);
    initLed(Board_Led_2);
    IfxPort_setPinModeInput(BUTTON, IfxPort_InputMode_pullUp);
}

void Board_setLed(Board_Led led, boolean on)
{
    IfxPort_setPinState(LED_PORT, led, on ? IfxPort_State_low : IfxPort_State_high);
}

void Board_toggleLed(Board_Led led)
{
    IfxPort_togglePin(LED_PORT, led);
}

boolean Board_isLedOn(Board_Led led)
{
    return (LED_PORT->OUT.U & (1u << led)) == 0;
}

boolean Board_isButtonPressed(void)
{
    return !IfxPort_getPinState(BUTTON);
}

void Board_wakeTransceiver(void)
{
    IfxPort_setPinLow(KIT_CAN_STANDBY);
    IfxPort_setPinModeOutput(KIT_CAN_STANDBY, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);
}
