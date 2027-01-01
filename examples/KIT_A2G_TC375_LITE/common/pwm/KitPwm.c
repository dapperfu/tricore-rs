/*
 * Brightness of LED1 of KIT_A2G_TC375_LITE with the GTM.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "KitPwm.h"
#include "IfxGtm_Tom_Pwm.h"

#define FREQUENCY_HZ 1000u
#define FULL         1000u

static IfxGtm_Tom_Pwm_Config config;
static IfxGtm_Tom_Pwm_Driver driver;

void KitPwm_init(void)
{
    IfxGtm_enable(&MODULE_GTM);
    IfxGtm_Cmu_enableClocks(&MODULE_GTM, IFXGTM_CMU_CLKEN_FXCLK);

    IfxGtm_Tom_Pwm_initConfig(&config, &MODULE_GTM);
    config.tom                      = IfxGtm_TOM1_4_TOUT14_P00_5_OUT.tom;
    config.tomChannel               = IfxGtm_TOM1_4_TOUT14_P00_5_OUT.channel;
    config.pin.outputPin            = &IfxGtm_TOM1_4_TOUT14_P00_5_OUT;
    config.clock                    = IfxGtm_Tom_Ch_ClkSrc_cmuFxclk1;
    config.synchronousUpdateEnabled = TRUE;
    config.signalLevel              = Ifx_ActiveState_low;
    config.dutyCycle                = 0;
    config.period = (uint32)(IfxGtm_Cmu_getFxClkFrequency(&MODULE_GTM, IfxGtm_Cmu_Fxclk_1, TRUE) / FREQUENCY_HZ);
    IfxGtm_Tom_Pwm_init(&driver, &config);
    IfxGtm_Tom_Pwm_start(&driver, TRUE);
}

void KitPwm_setBrightness(uint32 permille)
{
    /* Shadow registers: the timer takes the value at the start of a period. */
    IfxGtm_Tom_Ch_setCompareOneShadow(driver.tom, driver.tomChannel, config.period * permille / FULL);
}
