/*
 * LED1 blinks once per second, and LED2 is on while BUTTON1 is pressed.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 36@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Kit.h"

#define HALF_PERIOD_MS 500

void core0_main(void)
{
    Kit_init();

    while (1)
    {
        Kit_waitTick();
        Kit_setLed(Kit_Led_1, Kit_now() / HALF_PERIOD_MS % 2 != 0);
        Kit_setLed(Kit_Led_2, Kit_isButtonDown());
    }
}
