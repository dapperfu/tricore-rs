/*
 * The GTM measures its own PWM signal: TOM0 channel 11 drives P02.3, and TIM0 channel 0 reads P02.0.
 *
 * Put a jumper wire between D5 (P02.3) and D2 (P02.0). BUTTON1 changes between 1 kHz with 25 % and
 * 2 kHz with 60 %. LED1 is on while the measured values fit, LED2 while no signal arrives.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 41@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "IfxGtm_Tim_In.h"
#include "IfxGtm_Tom_Pwm.h"
#include "Kit.h"

/* A signal without a complete period for this long is gone. */
#define TIMEOUT_MS 20

typedef struct
{
    uint32 frequencyHz;
    uint32 dutyPermille;
} Signal;

static const Signal signals[] = {{1000, 250}, {2000, 600}};

/* Measured values, zero without a signal. For the debugger and the SIL test. */
volatile uint32 measuredFrequencyHz;
volatile uint32 measuredDutyPermille;

static IfxGtm_Tom_Pwm_Config pwmConfig;
static IfxGtm_Tom_Pwm_Driver pwm;
static IfxGtm_Tim_In         input;
static uint32                pwmClockHz;

static void setSignal(const Signal *signal)
{
    pwmConfig.period    = pwmClockHz / signal->frequencyHz;
    pwmConfig.dutyCycle = pwmConfig.period * signal->dutyPermille / 1000;
    IfxGtm_Tom_Pwm_init(&pwm, &pwmConfig);
}

static void initPwm(void)
{
    IfxGtm_Tom_Pwm_initConfig(&pwmConfig, &MODULE_GTM);
    pwmClockHz = (uint32)IfxGtm_Cmu_getFxClkFrequency(&MODULE_GTM, IfxGtm_Cmu_Fxclk_1, TRUE);

    pwmConfig.tom                      = IfxGtm_TOM0_11_TOUT3_P02_3_OUT.tom;
    pwmConfig.tomChannel               = IfxGtm_TOM0_11_TOUT3_P02_3_OUT.channel;
    pwmConfig.pin.outputPin            = &IfxGtm_TOM0_11_TOUT3_P02_3_OUT;
    pwmConfig.clock                    = IfxGtm_Tom_Ch_ClkSrc_cmuFxclk1;
    pwmConfig.synchronousUpdateEnabled = TRUE;
    setSignal(&signals[0]);
    IfxGtm_Tom_Pwm_start(&pwm, TRUE);
}

static void initInput(void)
{
    IfxGtm_Tim_In_Config config;

    IfxGtm_Tim_In_initConfig(&config, &MODULE_GTM);
    config.filter.inputPin     = &IfxGtm_TIM0_0_P02_0_IN;
    config.filter.inputPinMode = IfxPort_InputMode_pullDown;
    IfxGtm_Tim_In_init(&input, &config);
}

static uint32 rounded(float32 value)
{
    return (uint32)(value + 0.5f);
}

/* Returns false when no period ended since the last call. */
static boolean measure(void)
{
    boolean coherent = FALSE;
    float32 period, duty;

    IfxGtm_Tim_In_update(&input);
    if (!input.newData)
    {
        return FALSE;
    }
    period = IfxGtm_Tim_In_getPeriodSecond(&input);
    duty   = IfxGtm_Tim_In_getDutyPercent(&input, &coherent);
    if (!coherent || period <= 0)
    {
        return FALSE;
    }
    measuredFrequencyHz  = rounded(1 / period);
    measuredDutyPermille = rounded(duty * 10);
    return TRUE;
}

static boolean isNear(uint32 value, uint32 wanted)
{
    return value >= wanted - wanted / 100 && value <= wanted + wanted / 100;
}

void core0_main(void)
{
    uint32 selected = 0;
    uint32 silentMs = 0;

    Kit_init();
    IfxGtm_enable(&MODULE_GTM);
    IfxGtm_Cmu_enableClocks(&MODULE_GTM, IFXGTM_CMU_CLKEN_FXCLK | IFXGTM_CMU_CLKEN_CLK0);
    initInput();
    initPwm();

    while (1)
    {
        Kit_waitTick();
        if (Kit_wasButtonPressed())
        {
            selected ^= 1;
            setSignal(&signals[selected]);
        }

        silentMs = measure() ? 0 : silentMs + 1;
        if (silentMs >= TIMEOUT_MS)
        {
            silentMs             = TIMEOUT_MS;
            measuredFrequencyHz  = 0;
            measuredDutyPermille = 0;
        }
        Kit_setLed(Kit_Led_1, isNear(measuredFrequencyHz, signals[selected].frequencyHz)
                                  && isNear(measuredDutyPermille, signals[selected].dutyPermille));
        Kit_setLed(Kit_Led_2, silentMs == TIMEOUT_MS);
    }
}
