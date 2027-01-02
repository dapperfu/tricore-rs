/*
 * What the program does, without the operating system. The system decides when, and in which task.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef APP_H
#define APP_H

#include "Ifx_Types.h"

#define APP_BUTTON_MS 5
#define APP_LIGHTS_MS 10
#define APP_INPUTS_MS 10
#define APP_POLL_MS   1

/* First call of core0_main. Starts no interrupt, because that is the work of the system. */
void App_init(void);

/* Every APP_BUTTON_MS: true once for each press of BUTTON1. */
boolean App_wasPressed(void);

/* After a press: LED1 goes on or off, if the XCP master allows it. Only the task of App_updateLights calls it. */
void App_toggleLed(void);

/* Every APP_LIGHTS_MS at the latest: gives all LEDs what the XCP master has set. */
void App_updateLights(void);

/* Every APP_INPUTS_MS: sends the potentiometer and the button on CAN. */
void App_sendInputs(void);

/* Every APP_POLL_MS: answers the XCP master. Call it from one task alone. */
void App_poll(void);

/* Supplied by the system. App_sendInputs and App_poll send from two tasks, and only one may at a time. */
void App_lockCan(void);
void App_unlockCan(void);

#endif
