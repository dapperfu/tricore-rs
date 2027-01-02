/*
 * BUTTON1 switches LED1, the GTM dims six LEDs at connector X2, and the inputs go out on CAN.
 *
 * An XCP master allows or forbids LED1, and sets the brightness of the six LEDs. SwitchPwmXCP.dbc describes the
 * frames, and SwitchPwmXCP.a2l the values for the XCP master.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: Keep everything that the three systems have in common in one place.
 * Requirements: None
 * Plans: 61@plans/20270101_190157_rtos-switch-pwm-xcp.md
 */
#include "App.h"
#include "IfxPort.h"
#include "KitCan.h"
#include "KitPot.h"
#include "KitXcp.h"
#include "LedPwm.h"
#include "Signal.h"
#include "Start.h"
#include "SwitchPwmXCP_dbc.h"

/* Both connect to ground: low is on, and low is pressed. */
#define LED1    (&MODULE_P00), 5
#define BUTTON1 (&MODULE_P00), 7

#define POLLS_PER_EVENT (10 / APP_POLL_MS)

/* Parameters. An XCP master may change them at any time, and a reset restores these values. */
volatile uint8   led1Enabled    = 1;
volatile uint8   X2_28_enabled  = 1;
volatile float32 X2_28_duty_pct = 100.0f;
volatile uint8   X2_30_enabled  = 1;
volatile float32 X2_30_duty_pct = 50.0f;
volatile uint8   X2_32_enabled  = 1;
volatile float32 X2_32_duty_pct = 25.0f;
volatile uint8   X2_34_enabled  = 1;
volatile float32 X2_34_duty_pct = 12.5f;
volatile uint8   X2_36_enabled  = 1;
volatile float32 X2_36_duty_pct = 6.25f;
volatile uint8   X2_38_enabled  = 1;
volatile float32 X2_38_duty_pct = 3.125f;

/* Values for the XCP master. */
volatile uint8  led1;
volatile uint8  button1;
volatile uint16 potentiometer;

typedef struct
{
    volatile uint8   *enabled;
    volatile float32 *duty;
} Led;

static const Led leds[LED_PWM_COUNT] = {
    {&X2_28_enabled, &X2_28_duty_pct},
    {&X2_30_enabled, &X2_30_duty_pct},
    {&X2_32_enabled, &X2_32_duty_pct},
    {&X2_34_enabled, &X2_34_duty_pct},
    {&X2_36_enabled, &X2_36_duty_pct},
    {&X2_38_enabled, &X2_38_duty_pct},
};

static void setLed1(uint8 on)
{
    IfxPort_setPinState(LED1, on ? IfxPort_State_low : IfxPort_State_high);
    led1 = on;
}

static uint8 isButtonDown(void)
{
    return !IfxPort_getPinState(BUTTON1);
}

static boolean send(uint32 id, const void *data, uint32 length)
{
    boolean queued;

    App_lockCan();
    queued = KitCan_send(id, data, length);
    App_unlockCan();
    return queued;
}

void App_init(void)
{
    Start_cpu0();
    setLed1(0);
    IfxPort_setPinModeOutput(LED1, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);
    IfxPort_setPinModeInput(BUTTON1, IfxPort_InputMode_pullUp);
    LedPwm_init();
    KitPot_init();
    KitXcp_init();
    /* The answers of XCP must wait for the other task too. */
    KitXcp_start(send);
}

boolean App_wasPressed(void)
{
    static uint8 last, pressed;
    uint8        now = isButtonDown(), before = pressed;

    /* A bouncing contact does not give two equal samples. */
    if (now == last)
    {
        pressed = now;
    }
    last = now;
    return pressed && !before;
}

void App_toggleLed(void)
{
    if (led1Enabled)
    {
        setLed1(!led1);
    }
}

void App_updateLights(void)
{
    uint32 n;

    if (!led1Enabled)
    {
        setLed1(0);
    }
    for (n = 0; n < LED_PWM_COUNT; ++n)
    {
        LedPwm_set(n, *leds[n].enabled ? *leds[n].duty : 0.0f);
    }
}

void App_sendInputs(void)
{
    uint32 data[INPUTS_WORDS] = {0};

    potentiometer = (uint16)KitPot_read();
    button1       = isButtonDown();
    Signal_set(data, INPUTS_POTENTIOMETER, potentiometer);
    Signal_set(data, INPUTS_BUTTON1, button1);
    Signal_set(data, INPUTS_LED1, led1);
    Signal_set(data, INPUTS_LED1_ENABLED, led1Enabled != 0);

    /* Without another node on the bus nothing is acknowledged, and the frame is left out. */
    (void)send(INPUTS_ID, data, INPUTS_DLC);
}

void App_poll(void)
{
    static uint32 polls;

    KitXcp_poll();
    if (++polls == POLLS_PER_EVENT)
    {
        polls = 0;
        KitXcp_event10ms();
    }
}
