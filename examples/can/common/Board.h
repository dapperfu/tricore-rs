/*
 * LEDs, button and CAN transceiver of KIT_A2G_TC375_LITE.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef BOARD_H
#define BOARD_H

#include "IfxCan_Can.h"

typedef enum
{
    Board_Led_1 = 5, /* P00.5 */
    Board_Led_2 = 6  /* P00.6 */
} Board_Led;

/* CAN node 0 at the transceiver. */
extern const IfxCan_Can_Pins Board_canPins;

/* LEDs off, button as input. The transceiver stays in standby. */
void Board_init(void);

void    Board_setLed(Board_Led led, boolean on);
void    Board_toggleLed(Board_Led led);
boolean Board_isLedOn(Board_Led led);
boolean Board_isButtonPressed(void);

/* Connects the CAN node to the bus. Call it when the node is ready. */
void Board_wakeTransceiver(void);

#endif
