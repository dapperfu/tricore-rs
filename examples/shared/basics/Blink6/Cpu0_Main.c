/*
 * Six LEDs at connector X2 blink as an XCP master sets them, and the potentiometer goes out on CAN.
 *
 * Each LED connects a pin of X2 through a resistor of 470 ohm to the ground at X2.40, and lights while
 * the pin is high: X2.28, .30, .32, .34, .36 and .38, which are P33.0, .2, .4, .6, .8 and .10 on both
 * kits. For each there are three parameters:
 *
 *   X2_nn_enabled   0 switches the LED off
 *   X2_nn_freq_hz   blinks per second, up to 500. 0 keeps the LED as it is
 *   X2_nn_duty_pct  percent of each period in which the LED is lit
 *
 * At the start each LED is half as fast as the one before it, so together they count from 0 to 63 in
 * steps of 500 ms. Blink6.dbc describes the frames, and Blink6.a2l the parameters and the values.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 36@plans/20270101_183709_blink6-header-leds-xcp.md
 */
#include "Blink6_dbc.h"
#include "IfxPort.h"
#include "Kit.h"
#include "KitCan.h"
#include "KitPot.h"
#include "KitXcp.h"
#include "Signal.h"

#define LEDS 6

/* LED n is at pin 2n of P33. */
#define LED_PORT   (&MODULE_P33)
#define LED_PIN(n) (2 * (n))
#define LED_PINS   0x0555u

/* A phase has this many steps in a period. It moves by the frequency in uHz every millisecond. */
#define PERIOD      1000000000u
#define HALF_PERIOD (PERIOD / 2)

/* Parameters. An XCP master may change them at any time, and a reset restores these values. */
volatile uint8   X2_28_enabled  = 1;
volatile float32 X2_28_freq_hz  = 1.0f;
volatile float32 X2_28_duty_pct = 50.0f;
volatile uint8   X2_30_enabled  = 1;
volatile float32 X2_30_freq_hz  = 0.5f;
volatile float32 X2_30_duty_pct = 50.0f;
volatile uint8   X2_32_enabled  = 1;
volatile float32 X2_32_freq_hz  = 0.25f;
volatile float32 X2_32_duty_pct = 50.0f;
volatile uint8   X2_34_enabled  = 1;
volatile float32 X2_34_freq_hz  = 0.125f;
volatile float32 X2_34_duty_pct = 50.0f;
volatile uint8   X2_36_enabled  = 1;
volatile float32 X2_36_freq_hz  = 0.0625f;
volatile float32 X2_36_duty_pct = 50.0f;
volatile uint8   X2_38_enabled  = 1;
volatile float32 X2_38_freq_hz  = 0.03125f;
volatile float32 X2_38_duty_pct = 50.0f;

/* Values for the XCP master. */
volatile uint8  pattern; /* bit n is LED n */
volatile uint16 potentiometer;

typedef struct
{
    volatile uint8   *enabled;
    volatile float32 *frequency;
    volatile float32 *duty;
    uint32            phase;
} Led;

static Led leds[LEDS] = {
    {&X2_28_enabled, &X2_28_freq_hz, &X2_28_duty_pct, 0}, {&X2_30_enabled, &X2_30_freq_hz, &X2_30_duty_pct, 0},
    {&X2_32_enabled, &X2_32_freq_hz, &X2_32_duty_pct, 0}, {&X2_34_enabled, &X2_34_freq_hz, &X2_34_duty_pct, 0},
    {&X2_36_enabled, &X2_36_freq_hz, &X2_36_duty_pct, 0}, {&X2_38_enabled, &X2_38_freq_hz, &X2_38_duty_pct, 0},
};

/* One write to the modification register changes all LEDs at once, and no other pin of the port. */
static void writeLeds(uint32 lit)
{
    uint32 high = 0;
    uint32 n;

    for (n = 0; n < LEDS; ++n)
    {
        high |= ((lit >> n) & 1u) << LED_PIN(n);
    }
    LED_PORT->OMR.U = high | (LED_PINS & ~high) << 16;
}

static void initLeds(void)
{
    uint32 n;

    /* Low before the pins become outputs, so that no LED flashes. */
    writeLeds(0);
    for (n = 0; n < LEDS; ++n)
    {
        IfxPort_setPinPadDriver(LED_PORT, (uint8)LED_PIN(n), IfxPort_PadDriver_cmosAutomotiveSpeed1);
        IfxPort_setPinModeOutput(LED_PORT, (uint8)LED_PIN(n), IfxPort_OutputMode_pushPull,
                                 IfxPort_OutputIdx_general);
    }
}

/* Steps of the phase in a millisecond. Anything that is not a positive number counts as 0. */
static uint32 speed(float32 hz)
{
    if (!(hz > 0.0f))
    {
        return 0;
    }
    return hz < 500.0f ? (uint32)(hz * 1e6f + 0.5f) : HALF_PERIOD;
}

/* The phase from which the LED is lit, until the end of the period. */
static uint32 litFrom(float32 percent)
{
    if (!(percent > 0.0f))
    {
        return PERIOD;
    }
    return percent < 100.0f ? PERIOD - (uint32)(percent * (PERIOD / 100)) : 0;
}

/* Returns whether the LED is lit in this millisecond. A new frequency goes on from the same phase. */
static boolean blink(Led *led)
{
    boolean lit;

    if (*led->enabled == 0)
    {
        led->phase = 0;
        return FALSE;
    }
    lit = led->phase >= litFrom(*led->duty);
    led->phase += speed(*led->frequency);
    if (led->phase >= PERIOD)
    {
        led->phase -= PERIOD;
    }
    return lit;
}

static void updateLeds(void)
{
    uint32 lit = 0;
    uint32 n;

    for (n = 0; n < LEDS; ++n)
    {
        lit |= (uint32)blink(&leds[n]) << n;
    }
    if (lit != pattern)
    {
        writeLeds(lit);
        pattern = (uint8)lit;
    }
}

static void sendPotentiometer(void)
{
    uint32 data[POTENTIOMETER_WORDS] = {0};

    potentiometer = (uint16)KitPot_read();
    Signal_set(data, POTENTIOMETER_RAW_COUNT, potentiometer);

    /* Without another node on the bus nothing is acknowledged, and the frame is left out. */
    (void)KitCan_send(POTENTIOMETER_ID, data, POTENTIOMETER_DLC);
}

void core0_main(void)
{
    Kit_init();
    initLeds();
    KitPot_init();
    KitXcp_init();

    while (1)
    {
        Kit_waitTick();
        KitXcp_poll();
        updateLeds();
        if (Kit_now() % POTENTIOMETER_CYCLE_MS == 0)
        {
            sendPotentiometer();
            KitXcp_event10ms();
        }
    }
}
