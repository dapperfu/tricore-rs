/*
 * The potentiometer dims LED1. The GTM makes the signal of 1 kHz, and the CPU only sets its duty cycle.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 40@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "Kit.h"
#include "KitPot.h"
#include "KitPwm.h"

/* Share of the period in which LED1 is on, for the debugger and the SIL test. */
volatile uint32 brightnessPermille;

void core0_main(void)
{
    Kit_init();
    KitPot_init();
    KitPwm_init();

    while (1)
    {
        Kit_waitTick();
        brightnessPermille = KitPot_read() * 1000 / KIT_POT_MAX;
        KitPwm_setBrightness(brightnessPermille);
    }
}
