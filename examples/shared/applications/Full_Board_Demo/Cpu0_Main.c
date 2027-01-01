/*
 * The whole board in one program: LEDs, button, potentiometer, serial port, temperature, EEPROM,
 * all CPUs, and CAN with a DBC file and XCP.
 *
 * LED1  brightness from the potentiometer, or a fixed one from CAN or XCP
 * LED2  switched by BUTTON1, by the Command frame, over XCP, and by the key t on the serial port
 * UART  a line with all values every second
 * EEPROM  the address of the board, the number of starts, and the settings of LED1 and of the wave. The
 *       key s or XCP stores them, and the next start has them again
 * CAN   Inputs every 10 ms, Health every 100 ms, Board every second, Command from outside, see Full_Board_Demo.dbc
 * XCP   values and parameters of all CPUs, see Full_Board_Demo.a2l
 *
 * CPU0 does all of this. CPU1 makes a wave and CPU2 smooths the potentiometer. A device with one CPU does
 * both in the cycle of Inputs.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_150600_full-board-demo.md
 * Plans: 38@plans/20270101_151936_i2c-eeprom.md
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
 */
#include <string.h>
#include "Demo.h"
#include "Full_Board_Demo_dbc.h"
#include "IfxDts_Dts.h"
#include "Kit.h"
#include "KitCan.h"
#include "KitEeprom.h"
#include "KitPot.h"
#include "KitPwm.h"
#include "KitUart.h"
#include "KitXcp.h"
#include "Signal.h"
#include "Storage.h"

#define REPORT_MS       1000
#define FULL_BRIGHTNESS 1000 /* 0.1 % */
#define MAX_FREQUENCY   50   /* Hz */
#define STORED_PER_HZ   100

/* Parameters. An XCP master may change them at any time. A reset restores these values, or those in the
 * EEPROM. */
volatile float32 waveFrequency = 1.0f;
volatile uint8   led1Manual    = 0;   /* 1: LED1 has the brightness led1Request */
volatile uint32  led1Request   = 500; /* 0.1 % */
volatile uint8   led2Request   = COMMAND_LED2_REQUEST_NONE; /* as in the Command frame, done once */
volatile uint8   storeRequest  = 0;   /* 1: store waveFrequency, led1Manual and led1Request, done once */

/* Values for the XCP master. */
volatile uint32  potentiometer;
volatile uint32  led1Brightness; /* 0.1 % */
volatile uint8   led2;
volatile uint8   button1;
volatile uint8   buttonPresses;
volatile uint8   commandCounter;
volatile float32 dieTemperature; /* degrees Celsius */
volatile uint32  eui48Vendor;    /* upper 24 bits of the address of the board */
volatile uint32  eui48Serial;    /* lower 24 bits */
volatile uint32  starts;
volatile uint8   eepromState;    /* Storage_State */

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
        else if (key == 's')
        {
            storeRequest = 1;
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

static void storeSettings(void)
{
    Storage_Settings settings;
    float32          frequency = waveFrequency;

    if (storeRequest != 0)
    {
        /* What an XCP master wrote may be anything. */
        frequency              = frequency > 0 ? frequency : 0;
        frequency              = frequency < MAX_FREQUENCY ? frequency : MAX_FREQUENCY;
        settings.led1Manual    = led1Manual != 0;
        settings.led1Request   = (uint16)(led1Request < FULL_BRIGHTNESS ? led1Request : FULL_BRIGHTNESS);
        settings.waveFrequency = (uint16)(frequency * STORED_PER_HZ + 0.5f);
        Storage_save(&settings);
        storeRequest = 0;
    }
    if (Storage_poll())
    {
        KitUart_write("stored\r\n");
    }
    eepromState = Storage_getState();
}

static void loadSettings(void)
{
    Storage_Settings settings;

    if (Storage_load(&settings))
    {
        led1Manual    = settings.led1Manual;
        led1Request   = settings.led1Request;
        waveFrequency = (float32)settings.waveFrequency / STORED_PER_HZ;
    }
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

static void sendBoard(void)
{
    uint32 data[BOARD_WORDS] = {0};

    Signal_set(data, BOARD_EUI48_VENDOR, eui48Vendor);
    Signal_set(data, BOARD_EEPROM_STATE, eepromState);
    Signal_set(data, BOARD_EUI48_SERIAL, eui48Serial);
    Signal_set(data, BOARD_STARTS, starts);
    (void)KitCan_send(BOARD_ID, data, BOARD_DLC);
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

static void initEeprom(void)
{
    static const char digits[] = "0123456789ABCDEF";
    uint8             eui48[KIT_EEPROM_EUI48_SIZE];
    char              text[3 * KIT_EEPROM_EUI48_SIZE];
    uint32            i;

    Storage_init(eui48);
    loadSettings();
    starts      = Storage_getStarts();
    eepromState = Storage_getState();
    eui48Vendor = (uint32)eui48[0] << 16 | (uint32)eui48[1] << 8 | eui48[2];
    eui48Serial = (uint32)eui48[3] << 16 | (uint32)eui48[4] << 8 | eui48[5];
    if (eepromState == Storage_State_absent)
    {
        KitUart_write("no EEPROM\r\n");
        return;
    }
    for (i = 0; i < KIT_EEPROM_EUI48_SIZE; ++i)
    {
        text[3 * i]     = digits[eui48[i] >> 4];
        text[3 * i + 1] = digits[eui48[i] & 15];
        text[3 * i + 2] = '-';
    }
    text[sizeof(text) - 1] = 0;
    KitUart_write("EUI-48 ");
    KitUart_write(text);
    write(", start ", starts);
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
    KitUart_write("Full_Board_Demo, t toggles LED2, s stores the settings\r\n");
    initEeprom();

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
#if !DEMO_HAS_WORKERS
            Demo_makeWave();
            Demo_smoothPotentiometer();
#endif
            updateLed1();
            sendInputs();
            storeSettings();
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
            sendBoard();
        }
    }
}
