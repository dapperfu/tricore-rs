/*
 * The LEDs blink at rates that an XCP master sets, and three waves have frequencies that it sets.
 *
 * Each LED has a rate in Hz and a switch. The sine, square and sawtooth wave go out on CAN every 10 ms,
 * and so do the LEDs, the button and the potentiometer. LED_Blink_XCP.dbc describes the frames, and
 * LED_Blink_XCP.a2l the parameters and the values.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 49@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include <math.h>
#include "Kit.h"
#include "KitCan.h"
#include "KitPot.h"
#include "KitXcp.h"
#include "LED_Blink_XCP_dbc.h"
#include "Signal.h"

#define TWO_PI 6.28318531f

/* Parameters. An XCP master may change them at any time, and a reset restores these values. */
volatile float32 led1Rate          = 1.0f; /* Hz, 0 keeps the LED as it is */
volatile float32 led2Rate          = 2.0f;
volatile uint8   led1Enabled       = 1;
volatile uint8   led2Enabled       = 1;
volatile float32 sineFrequency     = 1.0f; /* Hz, 0 keeps the value as it is */
volatile float32 squareFrequency   = 1.0f;
volatile float32 sawtoothFrequency = 1.0f;

/* Values for the XCP master. */
volatile float32 sine; /* the waves go from -1 to 1 */
volatile float32 square;
volatile float32 sawtooth;
volatile uint32  potentiometer;
volatile uint8   button1;
volatile uint8   led1;
volatile uint8   led2;

/* Advances a phase, 0 to 1, by one step. It goes on from where it is, so a new frequency makes no jump.
 * At most half a period fits in a step. Anything that is not a positive number counts as 0. */
static float32 advance(float32 phase, float32 frequency, float32 seconds)
{
    float32 step = frequency * seconds;

    if (!(step > 0.0f))
    {
        return phase;
    }
    phase += step < 0.5f ? step : 0.5f;
    return phase >= 1.0f ? phase - 1.0f : phase;
}

/* Returns whether the LED is on: in the first half of each period. */
static boolean blink(Kit_Led led, float32 *phase, float32 rate, boolean enabled)
{
    boolean on = enabled && *phase < 0.5f;

    Kit_setLed(led, on);
    *phase = enabled ? advance(*phase, rate, 0.001f) : 0.0f;
    return on;
}

static void updateLeds(void)
{
    static float32 phase1, phase2;

    led1 = blink(Kit_Led_1, &phase1, led1Rate, led1Enabled != 0);
    led2 = blink(Kit_Led_2, &phase2, led2Rate, led2Enabled != 0);
}

static void updateWaves(void)
{
    static float32 sinePhase, squarePhase, sawtoothPhase;
    const float32  seconds = WAVES_CYCLE_MS / 1000.0f;

    sine          = sinf(TWO_PI * sinePhase);
    square        = squarePhase < 0.5f ? 1.0f : -1.0f;
    sawtooth      = 2.0f * sawtoothPhase - 1.0f;
    sinePhase     = advance(sinePhase, sineFrequency, seconds);
    squarePhase   = advance(squarePhase, squareFrequency, seconds);
    sawtoothPhase = advance(sawtoothPhase, sawtoothFrequency, seconds);
}

/* Nearest whole number of the units of the DBC file. */
static uint32 scaled(float32 wave, uint32 perUnit)
{
    float32 value = wave * (float32)perUnit;

    return (uint32)(sint32)(value < 0 ? value - 0.5f : value + 0.5f);
}

static void sendFrames(void)
{
    uint32 waves[WAVES_WORDS] = {0};
    uint32 board[BOARD_WORDS] = {0};

    Signal_set(waves, WAVES_SINE, scaled(sine, WAVES_SINE_PER_UNIT));
    Signal_set(waves, WAVES_SQUARE, scaled(square, WAVES_SQUARE_PER_UNIT));
    Signal_set(waves, WAVES_SAWTOOTH, scaled(sawtooth, WAVES_SAWTOOTH_PER_UNIT));

    Signal_set(board, BOARD_LED1, led1);
    Signal_set(board, BOARD_LED2, led2);
    Signal_set(board, BOARD_BUTTON1, button1);
    Signal_set(board, BOARD_POTENTIOMETER, potentiometer);

    /* Without another node on the bus nothing is acknowledged, and the frames are left out. */
    (void)KitCan_send(WAVES_ID, waves, WAVES_DLC);
    (void)KitCan_send(BOARD_ID, board, BOARD_DLC);
}

void core0_main(void)
{
    Kit_init();
    KitPot_init();
    KitXcp_init();

    while (1)
    {
        Kit_waitTick();
        KitXcp_poll();
        updateLeds();
        if (Kit_now() % WAVES_CYCLE_MS == 0)
        {
            updateWaves();
            potentiometer = KitPot_read();
            button1       = Kit_isButtonDown();
            sendFrames();
            KitXcp_event10ms();
        }
    }
}
