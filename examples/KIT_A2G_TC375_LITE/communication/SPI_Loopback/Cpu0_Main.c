/*
 * QSPI1 as master sends 16 bytes to QSPI2 as slave and gets 16 other bytes back, every 100 ms at 1 Mbit/s.
 *
 * Four jumper wires join the Arduino header and the mikroBUS socket:
 *   SCLK D13 (P10.2) - SCK  (P15.8)    MTSR D11 (P10.3) - MOSI (P15.6)
 *   MRST D12 (P10.1) - MISO (P15.7)    SLS  D10 (P10.5) - RX   (P15.1)
 * LED1 is on after a transfer without an error, LED2 after one with an error.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 44@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include <string.h>
#include "IfxCpu_Irq.h"
#include "IfxQspi_SpiMaster.h"
#include "IfxQspi_SpiSlave.h"
#include "Kit.h"

#define BAUD_RATE   1000000
#define LENGTH      16
#define INTERVAL_MS 100

/* A transfer takes less than 1 ms. */
#define TIMEOUT_MS 5

#define MASTER_TRANSMIT_PRIORITY 10
#define MASTER_RECEIVE_PRIORITY  11
#define MASTER_ERROR_PRIORITY    12
#define SLAVE_TRANSMIT_PRIORITY  13
#define SLAVE_RECEIVE_PRIORITY   14
#define SLAVE_ERROR_PRIORITY     15

/* For the debugger and the SIL test. */
volatile uint32 goodTransfers;
volatile uint32 badTransfers;

static IfxQspi_SpiMaster         master;
static IfxQspi_SpiMaster_Channel channel;
static IfxQspi_SpiSlave          slave;

static uint8 masterSends[LENGTH], masterReceives[LENGTH];
static uint8 slaveSends[LENGTH], slaveReceives[LENGTH];

IFX_INTERRUPT(onMasterTransmit, 0, MASTER_TRANSMIT_PRIORITY)
{
    IfxQspi_SpiMaster_isrTransmit(&master);
}

IFX_INTERRUPT(onMasterReceive, 0, MASTER_RECEIVE_PRIORITY)
{
    IfxQspi_SpiMaster_isrReceive(&master);
}

IFX_INTERRUPT(onMasterError, 0, MASTER_ERROR_PRIORITY)
{
    IfxQspi_SpiMaster_isrError(&master);
}

IFX_INTERRUPT(onSlaveTransmit, 0, SLAVE_TRANSMIT_PRIORITY)
{
    IfxQspi_SpiSlave_isrTransmit(&slave);
}

IFX_INTERRUPT(onSlaveReceive, 0, SLAVE_RECEIVE_PRIORITY)
{
    IfxQspi_SpiSlave_isrReceive(&slave);
}

IFX_INTERRUPT(onSlaveError, 0, SLAVE_ERROR_PRIORITY)
{
    IfxQspi_SpiSlave_isrError(&slave);
}

static void initSlave(void)
{
    const IfxQspi_SpiSlave_Pins pins = {
        &IfxQspi2_SCLKB_P15_8_IN, IfxPort_InputMode_pullDown,
        &IfxQspi2_MTSRB_P15_6_IN, IfxPort_InputMode_pullDown,
        &IfxQspi2_MRST_P15_7_OUT, IfxPort_OutputMode_pushPull,
        &IfxQspi2_SLSIB_P15_1_IN, IfxPort_InputMode_pullUp,
        IfxPort_PadDriver_cmosAutomotiveSpeed3,
    };
    IfxQspi_SpiSlave_Config config;

    IfxQspi_SpiSlave_initModuleConfig(&config, &MODULE_QSPI2);
    config.pins             = &pins;
    config.txPriority  = SLAVE_TRANSMIT_PRIORITY;
    config.rxPriority  = SLAVE_RECEIVE_PRIORITY;
    config.erPriority  = SLAVE_ERROR_PRIORITY;
    config.isrProvider = IfxSrc_Tos_cpu0;
    IfxQspi_SpiSlave_initModule(&slave, &config);
}

static void initMaster(void)
{
    const IfxQspi_SpiMaster_Pins pins = {
        &IfxQspi1_SCLK_P10_2_OUT, IfxPort_OutputMode_pushPull,
        &IfxQspi1_MTSR_P10_3_OUT, IfxPort_OutputMode_pushPull,
        &IfxQspi1_MRSTA_P10_1_IN, IfxPort_InputMode_pullDown,
        IfxPort_PadDriver_cmosAutomotiveSpeed3,
    };
    const IfxQspi_SpiMaster_Output select = {
        &IfxQspi1_SLSO9_P10_5_OUT, IfxPort_OutputMode_pushPull,
        IfxPort_PadDriver_cmosAutomotiveSpeed1,
    };
    IfxQspi_SpiMaster_Config        config;
    IfxQspi_SpiMaster_ChannelConfig channelConfig;

    IfxQspi_SpiMaster_initModuleConfig(&config, &MODULE_QSPI1);
    config.pins             = &pins;
    config.mode        = IfxQspi_Mode_master;
    config.txPriority  = MASTER_TRANSMIT_PRIORITY;
    config.rxPriority  = MASTER_RECEIVE_PRIORITY;
    config.erPriority  = MASTER_ERROR_PRIORITY;
    config.isrProvider = IfxSrc_Tos_cpu0;
    IfxQspi_SpiMaster_initModule(&master, &config);

    IfxQspi_SpiMaster_initChannelConfig(&channelConfig, &master);
    channelConfig.ch.baudrate = BAUD_RATE;
    channelConfig.sls.output    = select;
    IfxQspi_SpiMaster_initChannel(&channel, &channelConfig);
}

static boolean isBusy(void)
{
    return IfxQspi_SpiMaster_getStatus(&channel) == IfxQspi_Status_busy
           || IfxQspi_SpiSlave_getStatus(&slave) == IfxQspi_Status_busy;
}

/* New data for each transfer, so that old data cannot pass as new. */
static void start(uint8 seed)
{
    uint32 i;

    for (i = 0; i < LENGTH; ++i)
    {
        masterSends[i] = (uint8)(seed + i);
        slaveSends[i]  = (uint8)~(seed + 3 * i);
    }
    memset(masterReceives, 0, LENGTH);
    memset(slaveReceives, 0, LENGTH);

    /* The slave first: it has to be ready when the clock starts. */
    IfxQspi_SpiSlave_exchange(&slave, slaveSends, slaveReceives, LENGTH);
    IfxQspi_SpiMaster_exchange(&channel, masterSends, masterReceives, LENGTH);
}

static boolean isCorrect(void)
{
    return !isBusy() && memcmp(masterSends, slaveReceives, LENGTH) == 0
           && memcmp(slaveSends, masterReceives, LENGTH) == 0;
}

void core0_main(void)
{
    uint8  seed = 0;
    uint32 phase;

    Kit_init();
    initSlave();
    initMaster();

    while (1)
    {
        Kit_waitTick();
        phase = Kit_now() % INTERVAL_MS;
        if (phase == 0)
        {
            /* Without a wire the slave still waits for its data. */
            if (isBusy())
            {
                initSlave();
                initMaster();
            }
            start(++seed);
        }
        else if (phase == TIMEOUT_MS && seed != 0)
        {
            boolean good = isCorrect();

            ++*(good ? &goodTransfers : &badTransfers);
            Kit_setLed(Kit_Led_1, good);
            Kit_setLed(Kit_Led_2, !good);
        }
    }
}
