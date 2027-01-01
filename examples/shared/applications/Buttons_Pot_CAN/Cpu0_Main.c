/*
 * BUTTON1 and the potentiometer control the LEDs, and all of them go out on CAN and on XCP.
 *
 * LED1 has the brightness that the potentiometer sets, but never more than the XCP parameter
 * maxBrightness. Each press of BUTTON1 switches LED2. An Inputs frame goes out every 10 ms.
 * Buttons_Pot_CAN.dbc describes the frames, and Buttons_Pot_CAN.a2l the values for an XCP master.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 48@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Buttons_Pot_CAN_dbc.h"
#include "Kit.h"
#include "KitCan.h"
#include "KitPot.h"
#include "KitPwm.h"
#include "KitXcp.h"
#include "Signal.h"

#define FULL_BRIGHTNESS 1000

/* Parameter in 0.1 %. An XCP master may change it at any time. */
volatile uint32 maxBrightness = FULL_BRIGHTNESS;

/* Values for the XCP master, as in the last frame. */
volatile uint32 potentiometer;
volatile uint32 brightness;
volatile uint8  button1;
volatile uint8  led2;

static void update(void)
{
    uint32 limit = maxBrightness;

    if (limit > FULL_BRIGHTNESS)
    {
        limit = FULL_BRIGHTNESS;
    }
    potentiometer = KitPot_read();
    brightness    = potentiometer * limit / KIT_POT_MAX;
    button1       = Kit_isButtonDown();
    led2          = Kit_isLedOn(Kit_Led_2);
    KitPwm_setBrightness(brightness);
}

static void sendInputs(void)
{
    static uint8 counter;
    uint32       data[INPUTS_WORDS] = {0};

    Signal_set(data, INPUTS_COUNTER, counter++);
    Signal_set(data, INPUTS_BUTTON1, button1);
    Signal_set(data, INPUTS_LED2, led2);
    Signal_set(data, INPUTS_POTENTIOMETER, potentiometer);
    Signal_set(data, INPUTS_LED1_BRIGHTNESS, brightness);

    /* Without another node on the bus nothing is acknowledged, and the frame is left out. */
    (void)KitCan_send(INPUTS_ID, data, INPUTS_DLC);
}

void core0_main(void)
{
    Kit_init();
    KitPot_init();
    KitPwm_init();
    KitXcp_init();

    while (1)
    {
        Kit_waitTick();
        KitXcp_poll();
        if (Kit_wasButtonPressed())
        {
            Kit_toggleLed(Kit_Led_2);
        }
        if (Kit_now() % INPUTS_CYCLE_MS == 0)
        {
            update();
            sendInputs();
            KitXcp_event10ms();
        }
    }
}
