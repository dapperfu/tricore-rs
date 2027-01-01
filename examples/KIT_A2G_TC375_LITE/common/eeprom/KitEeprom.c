/*
 * EEPROM of KIT_A2G_TC375_LITE: 24AA02E48 at I2C0, with 400 kbit/s. The board has the pull-up resistors.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 38@plans/20270101_151936_i2c-eeprom.md
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
 * Reference: Microchip 24AA02E48 data sheet
 */
#include "KitEeprom.h"
#include <string.h>
#include "KitBoard.h"

#if KIT_HAS_EEPROM

#include "IfxI2c_I2c.h"
#include "IfxStm.h"

#define BAUD_RATE     400000
#define BUS_ADDRESS   (0x50 << 1)
#define EUI48_ADDRESS 0xFA

#define SCL (&MODULE_P13), 1
#define SDA (&MODULE_P13), 2

static IfxI2c_I2c        bus;
static IfxI2c_I2c_Device eeprom;

static void waitHalfBit(void)
{
    IfxStm_waitTicks(&MODULE_STM0, (uint32)IfxStm_getTicksFromMicroseconds(&MODULE_STM0, 2));
}

/* A reset in the middle of a read leaves the EEPROM waiting for the clock, and it may hold SDA low. At most
 * nine clock pulses end its byte, and the stop condition ends the transfer. */
static void freeBus(void)
{
    uint32 pulse;

    IfxPort_setPinHigh(SCL);
    IfxPort_setPinHigh(SDA);
    IfxPort_setPinModeOutput(SCL, IfxPort_OutputMode_openDrain, IfxPort_OutputIdx_general);
    IfxPort_setPinModeOutput(SDA, IfxPort_OutputMode_openDrain, IfxPort_OutputIdx_general);
    waitHalfBit();
    for (pulse = 0; pulse < 9 && !IfxPort_getPinState(SDA); ++pulse)
    {
        IfxPort_setPinLow(SCL);
        waitHalfBit();
        IfxPort_setPinHigh(SCL);
        waitHalfBit();
    }
    IfxPort_setPinLow(SCL);
    waitHalfBit();
    IfxPort_setPinLow(SDA);
    waitHalfBit();
    IfxPort_setPinHigh(SCL);
    waitHalfBit();
    IfxPort_setPinHigh(SDA);
    waitHalfBit();
}

void KitEeprom_init(void)
{
    const IfxI2c_Pins       pins = {&IfxI2c0_SCL_P13_1_INOUT, &IfxI2c0_SDA_P13_2_INOUT,
                                    IfxPort_PadDriver_cmosAutomotiveSpeed1};
    IfxI2c_I2c_Config       config;
    IfxI2c_I2c_deviceConfig deviceConfig;

    freeBus();
    IfxI2c_I2c_initConfig(&config, &MODULE_I2C0);
    config.pins     = &pins;
    config.baudrate = BAUD_RATE;
    IfxI2c_I2c_initModule(&bus, &config);

    IfxI2c_I2c_initDeviceConfig(&deviceConfig, &bus);
    deviceConfig.deviceAddress = BUS_ADDRESS;
    IfxI2c_I2c_initDevice(&eeprom, &deviceConfig);
}

/* Makes the stop condition, which the driver leaves out. */
static KitEeprom_Result finish(IfxI2c_I2c_Status status)
{
    IfxI2c_releaseBus(bus.i2c);
    switch (status)
    {
    case IfxI2c_I2c_Status_ok:
        return KitEeprom_Result_ok;
    case IfxI2c_I2c_Status_nak:
        return KitEeprom_Result_busy;
    default:
        return KitEeprom_Result_failed;
    }
}

KitEeprom_Result KitEeprom_read(uint8 address, uint8 *data, uint32 size)
{
    IfxI2c_I2c_Status status = IfxI2c_I2c_write2(&eeprom, &address, 1);

    if (status == IfxI2c_I2c_Status_ok)
    {
        status = IfxI2c_I2c_read2(&eeprom, data, (Ifx_SizeT)size);
    }
    return finish(status);
}

KitEeprom_Result KitEeprom_writePage(uint8 address, const uint8 *data)
{
    uint8 message[1 + KIT_EEPROM_PAGE_SIZE];

    message[0] = address;
    memcpy(&message[1], data, KIT_EEPROM_PAGE_SIZE);
    return finish(IfxI2c_I2c_write2(&eeprom, message, sizeof(message)));
}

KitEeprom_Result KitEeprom_readEui48(uint8 *address)
{
    return KitEeprom_read(EUI48_ADDRESS, address, KIT_EEPROM_EUI48_SIZE);
}

#else

/* A kit without an EEPROM answers like one whose bus does not work. */
void KitEeprom_init(void)
{
}

KitEeprom_Result KitEeprom_read(uint8 address, uint8 *data, uint32 size)
{
    return KitEeprom_Result_failed;
}

KitEeprom_Result KitEeprom_writePage(uint8 address, const uint8 *data)
{
    return KitEeprom_Result_failed;
}

KitEeprom_Result KitEeprom_readEui48(uint8 *address)
{
    return KitEeprom_Result_failed;
}

#endif
