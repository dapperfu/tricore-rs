/*
 * LEDs, button and CAN transceiver of KIT_A2G_TC375_LITE.
 *
 * Part of tricore-rs, see LICENSE.
 */
#include "Board.h"
#include "IfxCan_PinMap.h"
#include "IfxPort.h"

/* The LEDs and the button connect to ground: low is on, and low is pressed. */
#define LED_PORT   (&MODULE_P00)
#define BUTTON     (&MODULE_P00), 7

/* STB of the TLE9251V. Its own pull-up keeps it in standby until the pin drives low. */
#define CAN_STANDBY (&MODULE_P20), 6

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
    IfxPort_setPinLow(CAN_STANDBY);
    IfxPort_setPinModeOutput(CAN_STANDBY, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);
}
