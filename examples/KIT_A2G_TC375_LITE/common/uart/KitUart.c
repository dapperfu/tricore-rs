/*
 * USB serial port of KIT_A2G_TC375_LITE, with interrupts and software buffers.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "KitUart.h"
#include <string.h>
#include "IfxAsclin_Asc.h"
#include "IfxCpu_Irq.h"

#define BAUD_RATE 115200

#define TRANSMIT_PRIORITY 2
#define RECEIVE_PRIORITY  3
#define ERROR_PRIORITY    4

#define TRANSMIT_SIZE 256
#define RECEIVE_SIZE  64

/* The driver keeps its own data in front of the characters. */
#define BUFFER_WORDS(size) (((size) + sizeof(Ifx_Fifo) + 8) / 4)

static IfxAsclin_Asc uart;
static uint32        transmitBuffer[BUFFER_WORDS(TRANSMIT_SIZE)];
static uint32        receiveBuffer[BUFFER_WORDS(RECEIVE_SIZE)];

IFX_INTERRUPT(onTransmit, 0, TRANSMIT_PRIORITY)
{
    IfxAsclin_Asc_isrTransmit(&uart);
}

IFX_INTERRUPT(onReceive, 0, RECEIVE_PRIORITY)
{
    IfxAsclin_Asc_isrReceive(&uart);
}

IFX_INTERRUPT(onError, 0, ERROR_PRIORITY)
{
    IfxAsclin_Asc_isrError(&uart);
}

void KitUart_init(void)
{
    const IfxAsclin_Asc_Pins pins = {
        .rx        = &IfxAsclin0_RXA_P14_1_IN,
        .rxMode    = IfxPort_InputMode_pullUp,
        .tx        = &IfxAsclin0_TX_P14_0_OUT,
        .txMode    = IfxPort_OutputMode_pushPull,
        .pinDriver = IfxPort_PadDriver_cmosAutomotiveSpeed1,
    };
    IfxAsclin_Asc_Config config;

    IfxAsclin_Asc_initModuleConfig(&config, &MODULE_ASCLIN0);
    config.baudrate.baudrate       = BAUD_RATE;
    config.interrupt.txPriority    = TRANSMIT_PRIORITY;
    config.interrupt.rxPriority    = RECEIVE_PRIORITY;
    config.interrupt.erPriority    = ERROR_PRIORITY;
    config.interrupt.typeOfService = IfxSrc_Tos_cpu0;
    config.txBuffer                = transmitBuffer;
    config.txBufferSize            = TRANSMIT_SIZE;
    config.rxBuffer                = receiveBuffer;
    config.rxBufferSize            = RECEIVE_SIZE;
    config.pins                    = &pins;
    IfxAsclin_Asc_initModule(&uart, &config);
}

void KitUart_write(const char *text)
{
    uint16 count = (uint16)strlen(text);

    IfxAsclin_Asc_write(&uart, text, &count, TIME_INFINITE);
}

boolean KitUart_read(char *character)
{
    uint16 count = 1;

    return IfxAsclin_Asc_getReadCount(&uart) > 0 && IfxAsclin_Asc_read(&uart, character, &count, TIME_NULL);
}
