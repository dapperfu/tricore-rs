/*
 * DMA copies a block of 1 KiB to the shared memory, and the FCE computes its CRC-32, every 100 ms.
 *
 * The CPU computes the same CRC from the source. LED1 is on while both agree. While BUTTON1 is pressed,
 * one bit of the copy is changed before the check, and LED2 reports the error.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 45@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "IfxCpu_Irq.h"
#include "IfxDma_Dma.h"
#include "IfxFce_Crc.h"
#include "Kit.h"

#define WORDS        256
#define DMA_PRIORITY 10
#define INTERVAL_MS  100

/* CRC-32 of Ethernet, with the lowest bit first. */
#define POLYNOMIAL 0xEDB88320u
#define SEED       0xFFFFFFFFu

/* For the debugger and the SIL test. */
volatile uint32 goodBlocks;
volatile uint32 badBlocks;
volatile uint32 hardwareCrc;
volatile uint32 softwareCrc;

/* The configuration refers to the module at every start. */
static IfxDma_Dma               dma;
static IfxDma_Dma_Channel       channel;
static IfxDma_Dma_ChannelConfig channelConfig;
static IfxFce_Crc_Crc           crc;
static volatile boolean         copied;

static IFX_ALIGN(32) uint32 source[WORDS];
static uint32 destination[WORDS] __attribute__((section(".lmubss_cpu0"), aligned(32)));

IFX_INTERRUPT(onCopied, 0, DMA_PRIORITY)
{
    copied = TRUE;
}

static void initDma(void)
{
    IfxDma_Dma_Config config;

    IfxDma_Dma_initModuleConfig(&config, &MODULE_DMA);
    IfxDma_Dma_initModule(&dma, &config);

    IfxDma_Dma_initChannelConfig(&channelConfig, &dma);
    channelConfig.channelId                     = IfxDma_ChannelId_0;
    channelConfig.moveSize                      = IfxDma_ChannelMoveSize_32bit;
    channelConfig.transferCount                 = WORDS;
    channelConfig.requestMode                   = IfxDma_ChannelRequestMode_completeTransactionPerRequest;
    channelConfig.sourceAddress                 = IFXCPU_GLB_ADDR_DSPR(IfxCpu_getCoreId(), source);
    channelConfig.destinationAddress            = (uint32)destination;
    channelConfig.channelInterruptEnabled       = TRUE;
    channelConfig.channelInterruptPriority      = DMA_PRIORITY;
    channelConfig.channelInterruptTypeOfService = IfxSrc_Tos_cpu0;
}

static void initCrc(void)
{
    IfxFce_Crc           module;
    IfxFce_Crc_Config    config;
    IfxFce_Crc_CrcConfig crcConfig;

    IfxFce_Crc_initModuleConfig(&config, &MODULE_FCE);
    IfxFce_Crc_initModule(&module, &config);
    IfxFce_Crc_initCrcConfig(&crcConfig, &module);
    crcConfig.crcKernel = IfxFce_CrcKernel_0;
    IfxFce_Crc_initCrc(&crc, &crcConfig);
}

/* The FCE takes the highest byte of each word first. */
static uint32 computeCrc(const uint32 *data, uint32 words)
{
    uint32 value = SEED;
    uint32 i, bit;
    sint32 shift;

    for (i = 0; i < words; ++i)
    {
        for (shift = 24; shift >= 0; shift -= 8)
        {
            value ^= (data[i] >> shift) & 0xFF;
            for (bit = 0; bit < 8; ++bit)
            {
                value = (value >> 1) ^ ((value & 1) ? POLYNOMIAL : 0);
            }
        }
    }
    return ~value;
}

static void startCopy(void)
{
    static uint32 seed = 1;
    uint32        i;

    for (i = 0; i < WORDS; ++i)
    {
        seed      = seed * 1664525u + 1013904223u;
        source[i] = seed;
    }
    /* A finished transaction leaves the addresses at the end of the block. */
    IfxDma_Dma_initChannel(&channel, &channelConfig);
    IfxDma_Dma_startChannelTransaction(&channel);
}

static void checkCopy(void)
{
    boolean good;

    if (Kit_isButtonDown())
    {
        destination[WORDS / 2] ^= 1u << 7;
    }
    softwareCrc = computeCrc(source, WORDS);
    hardwareCrc = IfxFce_Crc_calculateCrc(&crc, destination, WORDS, SEED);

    good = hardwareCrc == softwareCrc;
    ++*(good ? &goodBlocks : &badBlocks);
    Kit_setLed(Kit_Led_1, good);
    Kit_setLed(Kit_Led_2, !good);
}

void core0_main(void)
{
    Kit_init();
    initDma();
    initCrc();

    while (1)
    {
        Kit_waitTick();
        if (Kit_now() % INTERVAL_MS == 0)
        {
            startCopy();
        }
        if (copied)
        {
            copied = FALSE;
            checkCopy();
        }
    }
}
