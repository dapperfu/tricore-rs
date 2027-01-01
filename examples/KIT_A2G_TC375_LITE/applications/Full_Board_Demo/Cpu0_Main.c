/*
 * The whole board in one program: LEDs, button, potentiometer, serial port, temperature, three CPUs,
 * and CAN with a DBC file and XCP.
 *
 * LED1  brightness from the potentiometer, or a fixed one from CAN or XCP
 * LED2  switched by BUTTON1, by the Command frame, over XCP, and by the key t on the serial port
 * UART  a line with all values every second
 * CAN   Inputs every 10 ms, Health every 100 ms, Command from outside, see Full_Board_Demo.dbc
 * XCP   values and parameters of all CPUs, see Full_Board_Demo.a2l
 *
 * CPU0 does all of this. CPU1 makes a wave and CPU2 smooths the potentiometer.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_150600_full-board-demo.md
 */
#include <string.h>
#include "Demo.h"
#include "Full_Board_Demo_dbc.h"
#include "IfxDts_Dts.h"
#include "Kit.h"
#include "KitCan.h"
#include "KitPot.h"
#include "KitPwm.h"
#include "KitUart.h"
#include "KitXcp.h"
#include "Signal.h"

#define REPORT_MS       1000
#define FULL_BRIGHTNESS 1000 /* 0.1 % */

/* Parameters. An XCP master may change them at any time, and a reset restores these values. */
volatile float32 waveFrequency = 1.0f;
volatile uint8   led1Manual    = 0;   /* 1: LED1 has the brightness led1Request */
volatile uint32  led1Request   = 500; /* 0.1 % */
volatile uint8   led2Request   = COMMAND_LED2_REQUEST_NONE; /* as in the Command frame, done once */

/* Values for the XCP master. */
volatile uint32  potentiometer;
volatile uint32  led1Brightness; /* 0.1 % */
volatile uint8   led2;
volatile uint8   button1;
volatile uint8   buttonPresses;
volatile uint8   commandCounter;
volatile float32 dieTemperature; /* degrees Celsius */

static void initTemperature(void)
{
    IfxDts_Dts_Config config;

    IfxDts_Dts_initModuleConfig(&config);
    config.lowerTemperatureLimit = -40;
    config.upperTemperatureLimit = 170;
    IfxDts_Dts_initModule(&config);
}

static void onCommand(const uint8 *data, uint32 length)
{
    uint32 words[COMMAND_WORDS] = {0};

    if (length != COMMAND_DLC)
    {
        return;
    }
    memcpy(words, data, length);
    led2Request = (uint8)Signal_get(words, COMMAND_LED2_REQUEST);
    led1Manual  = (uint8)Signal_get(words, COMMAND_LED1_MANUAL);
    led1Request = Signal_get(words, COMMAND_LED1_REQUEST);
    ++commandCounter;
}

static void readKeys(void)
{
    char key;

    while (KitUart_read(&key))
    {
        if (key == 't')
        {
            led2Request = COMMAND_LED2_REQUEST_TOGGLE;
        }
    }
}

static void readButton(void)
{
    button1 = Kit_isButtonDown();
    if (Kit_wasButtonPressed())
    {
        ++buttonPresses;
        led2Request = COMMAND_LED2_REQUEST_TOGGLE;
    }
}

static void updateLed2(void)
{
    switch (led2Request)
    {
    case COMMAND_LED2_REQUEST_OFF:
        Kit_setLed(Kit_Led_2, FALSE);
        break;
    case COMMAND_LED2_REQUEST_ON:
        Kit_setLed(Kit_Led_2, TRUE);
        break;
    case COMMAND_LED2_REQUEST_TOGGLE:
        Kit_toggleLed(Kit_Led_2);
        break;
    default:
        break;
    }
    led2Request = COMMAND_LED2_REQUEST_NONE;
    led2        = Kit_isLedOn(Kit_Led_2);
}

static void updateLed1(void)
{
    uint32 request = led1Manual ? led1Request : potentiometer * FULL_BRIGHTNESS / KIT_POT_MAX;

    led1Brightness = request < FULL_BRIGHTNESS ? request : FULL_BRIGHTNESS;
    KitPwm_setBrightness(led1Brightness);
}

/* Nearest whole number of the units of the DBC file. */
static uint32 scaled(float32 value, uint32 perUnit)
{
    float32 units = value * (float32)perUnit;

    return (uint32)(sint32)(units < 0 ? units - 0.5f : units + 0.5f);
}

static void sendInputs(void)
{
    static uint8 counter;
    uint32       data[INPUTS_WORDS] = {0};

    Signal_set(data, INPUTS_COUNTER, counter++);
    Signal_set(data, INPUTS_BUTTON1, button1);
    Signal_set(data, INPUTS_LED2, led2);
    Signal_set(data, INPUTS_LED1_MANUAL, led1Manual != 0);
    Signal_set(data, INPUTS_POTENTIOMETER, potentiometer);
    Signal_set(data, INPUTS_LED1_BRIGHTNESS, led1Brightness);
    Signal_set(data, INPUTS_BUTTON_PRESSES, buttonPresses);

    /* Without another node on the bus nothing is acknowledged, and the frame is left out. */
    (void)KitCan_send(INPUTS_ID, data, INPUTS_DLC);
}

static void sendHealth(void)
{
    uint32 data[HEALTH_WORDS] = {0};

    Signal_set(data, HEALTH_DIE_TEMPERATURE, scaled(dieTemperature, HEALTH_DIE_TEMPERATURE_PER_UNIT));
    Signal_set(data, HEALTH_WAVE, scaled(wave, HEALTH_WAVE_PER_UNIT));
    Signal_set(data, HEALTH_POTENTIOMETER_SMOOTH, scaled(potentiometerSmooth, 1));
    Signal_set(data, HEALTH_COMMAND_COUNTER, commandCounter);
    (void)KitCan_send(HEALTH_ID, data, HEALTH_DLC);
}

static void write(const char *name, uint32 value)
{
    char number[12];

    Kit_formatUnsigned(number, value);
    KitUart_write(name);
    KitUart_write(number);
}

static void report(void)
{
    sint32 celsius = (sint32)scaled(dieTemperature, 1);

    write("pot=", potentiometer);
    write(" led1=", led1Brightness);
    write(" led2=", led2);
    write(" button=", button1);
    write(celsius < 0 ? " die=-" : " die=", (uint32)(celsius < 0 ? -celsius : celsius));
    KitUart_write("\r\n");
}

void core0_main(void)
{
    Kit_init();
    KitUart_init();
    KitPot_init();
    KitPwm_init();
    initTemperature();
    KitXcp_initShared(COMMAND_ID, onCommand);
    KitUart_write("Full_Board_Demo, t toggles LED2\r\n");

    while (1)
    {
        Kit_waitTick();
        KitXcp_poll();
        readKeys();
        readButton();
        updateLed2();
        if (Kit_now() % INPUTS_CYCLE_MS == 0)
        {
            potentiometer = KitPot_read();
            updateLed1();
            sendInputs();
            KitXcp_event10ms();
        }
        if (Kit_now() % HEALTH_CYCLE_MS == 0)
        {
            dieTemperature = IfxDts_Dts_getTemperatureCelsius();
            sendHealth();
        }
        if (Kit_now() % REPORT_MS == 0)
        {
            report();
        }
    }
}
