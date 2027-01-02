/*
 * Brightness of the six LEDs at connector X2 of the Lite Kits, from the GTM with 1 kHz.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: PWM without the CPU, so that no task has to be on time for it.
 * Rationale: These channels are at these pins on the TC33x and on the TC37x. Port 33 in the device manuals has
 * the numbers of the outputs (TOUT), and figure 5 of the board manuals the pins of X2.
 * Requirements: None
 * Plans: 61@plans/20270101_190157_rtos-switch-pwm-xcp.md
 */
#include "LedPwm.h"
#include "IfxGtm_Tom_Pwm.h"

#define FREQUENCY_HZ 1000u

/* One line for each LED. To add one, take a pin with a TOM channel that is not in the list yet. */
static IfxGtm_Tom_ToutMap *const pins[LED_PWM_COUNT] = {
    &IfxGtm_TOM0_4_TOUT22_P33_0_OUT, /* X2.28 */
    &IfxGtm_TOM0_6_TOUT24_P33_2_OUT, /* X2.30 */
    &IfxGtm_TOM0_0_TOUT26_P33_4_OUT, /* X2.32 */
    &IfxGtm_TOM0_2_TOUT28_P33_6_OUT, /* X2.34 */
    &IfxGtm_TOM1_4_TOUT30_P33_8_OUT, /* X2.36 */
    &IfxGtm_TOM1_0_TOUT32_P33_10_OUT /* X2.38 */
};

static uint32 period;

void LedPwm_init(void)
{
    IfxGtm_Tom_Pwm_Config config;
    IfxGtm_Tom_Pwm_Driver driver;
    uint32                led;

    IfxGtm_enable(&MODULE_GTM);
    IfxGtm_Cmu_enableClocks(&MODULE_GTM, IFXGTM_CMU_CLKEN_FXCLK);
    period = (uint32)(IfxGtm_Cmu_getFxClkFrequency(&MODULE_GTM, IfxGtm_Cmu_Fxclk_1, TRUE) / FREQUENCY_HZ);

    IfxGtm_Tom_Pwm_initConfig(&config, &MODULE_GTM);
    config.clock                    = IfxGtm_Tom_Ch_ClkSrc_cmuFxclk1;
    config.synchronousUpdateEnabled = TRUE;
    config.signalLevel              = Ifx_ActiveState_high;
    config.dutyCycle                = 0;
    config.period                   = period;
    for (led = 0; led < LED_PWM_COUNT; ++led)
    {
        config.tom           = pins[led]->tom;
        config.tomChannel    = pins[led]->channel;
        config.pin.outputPin = pins[led];
        IfxGtm_Tom_Pwm_init(&driver, &config);
        IfxGtm_Tom_Pwm_start(&driver, TRUE);
    }
}

void LedPwm_set(uint32 led, float32 percent)
{
    uint32 lit = 0;

    if (percent >= 100.0f)
    {
        lit = period;
    }
    else if (percent > 0.0f)
    {
        lit = (uint32)(percent * (float32)period / 100.0f + 0.5f);
    }
    /* Shadow register: the timer takes the value at the start of a period. */
    IfxGtm_Tom_Ch_setCompareOneShadow(&MODULE_GTM.TOM[pins[led]->tom], pins[led]->channel, lit);
}
