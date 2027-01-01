/*
 * Heartbeat on CAN FD with 500 kbit/s and 2 Mbit/s in the data phase, for KIT_A2G_TC375_LITE.
 *
 * The board sends a Status frame every 100 ms and toggles LED1. A Command frame switches LED2, and
 * the next Status frame returns its two tokens. heartbeat_fd.dbc describes both frames. CPU1 and
 * CPU2 run the code of the iLLD base framework.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_023010_examples-gcc-socketcan-dbc.md
 */
#include "Board.h"
#include "IfxCpu.h"
#include "IfxCpu_Irq.h"
#include "IfxScuWdt.h"
#include "IfxStm.h"
#include "Signal.h"
#include "heartbeat_fd_dbc.h"

#define RECEIVE_PRIORITY 10
#define RECEIVE_FIFO_SIZE 8

/* Transmitter delay compensation: the sample point, 80 % of 500 ns, in clocks of 12.5 ns. */
#define DELAY_OFFSET 32

/* The driver copies as many words as the length code of a received frame stands for, up to 64 bytes. */
#define MAX_DATA_WORDS 16

/* CPU1 and CPU2 wait for it. */
IFX_ALIGN(4) IfxCpu_syncEvent cpuSyncEvent = 0;

static IfxCan_Can_Node node;
static volatile uint8  commandCounter;
static volatile uint32 tokenA;
static volatile uint32 tokenB;

static void switchLed2(uint32 request)
{
    switch (request)
    {
    case COMMAND_LED2_REQUEST_OFF:
        Board_setLed(Board_Led_2, FALSE);
        break;
    case COMMAND_LED2_REQUEST_ON:
        Board_setLed(Board_Led_2, TRUE);
        break;
    case COMMAND_LED2_REQUEST_TOGGLE:
        Board_toggleLed(Board_Led_2);
        break;
    default:
        break;
    }
}

IFX_INTERRUPT(onReceive, 0, RECEIVE_PRIORITY)
{
    /* Cleared before the FIFO is read: a frame that arrives meanwhile sets it again. */
    IfxCan_Node_clearInterruptFlag(node.node, IfxCan_Interrupt_rxFifo0NewMessage);

    while (IfxCan_Can_getRxFifo0FillLevel(&node) > 0)
    {
        uint32         data[MAX_DATA_WORDS];
        IfxCan_Message message;

        IfxCan_Can_initMessage(&message);
        message.readFromRxFifo0 = TRUE;
        IfxCan_Can_readMessage(&node, &message, data);

        if (message.dataLengthCode == COMMAND_DLC)
        {
            switchLed2(Signal_get(data, COMMAND_LED2_REQUEST));
            tokenA = Signal_get(data, COMMAND_TOKEN_A);
            tokenB = Signal_get(data, COMMAND_TOKEN_B);
            ++commandCounter;
        }
    }
}

/* Only the Command frame passes the filter, into FIFO 0. */
static void initFilter(void)
{
    IfxCan_Filter filter = {
        .number               = 0,
        .elementConfiguration = IfxCan_FilterElementConfiguration_storeInRxFifo0,
        .type                 = IfxCan_FilterType_dualId,
        .id1                  = COMMAND_ID,
        .id2                  = COMMAND_ID,
    };
    IfxCan_Can_setStandardFilter(&node, &filter);
}

static void initCan(void)
{
    IfxCan_Can            module;
    IfxCan_Can_Config     moduleConfig;
    IfxCan_Can_NodeConfig config;

    IfxCan_Can_initModuleConfig(&moduleConfig, &MODULE_CAN0);
    IfxCan_Can_initModule(&module, &moduleConfig);

    IfxCan_Can_initNodeConfig(&config, &module);
    config.nodeId            = IfxCan_NodeId_0;
    config.pins              = &Board_canPins;
    config.frame.type        = IfxCan_FrameType_transmitAndReceive;
    config.frame.mode        = IfxCan_FrameMode_fdLongAndFast;
    config.baudRate.baudrate = 500000;

    config.fastBaudRate.baudrate              = 2000000;
    config.fastBaudRate.tranceiverDelayOffset = DELAY_OFFSET;

    config.txConfig.txBufferDataFieldSize = IfxCan_DataFieldSize_20;

    config.rxConfig.rxMode               = IfxCan_RxMode_fifo0;
    config.rxConfig.rxFifo0Size          = RECEIVE_FIFO_SIZE;
    config.rxConfig.rxFifo0DataFieldSize = IfxCan_DataFieldSize_12;

    /* Without "both", extended frames would keep the reset value: accept all into FIFO 0. */
    config.filterConfig.messageIdLength                   = IfxCan_MessageIdLength_both;
    config.filterConfig.standardListSize                  = 1;
    config.filterConfig.standardFilterForNonMatchingFrames = IfxCan_NonMatchingFrame_reject;
    config.filterConfig.extendedFilterForNonMatchingFrames = IfxCan_NonMatchingFrame_reject;
    config.filterConfig.rejectRemoteFramesWithStandardId  = TRUE;
    config.filterConfig.rejectRemoteFramesWithExtendedId  = TRUE;

    config.interruptConfig.rxFifo0NewMessageEnabled = TRUE;
    config.interruptConfig.rxf0n.priority           = RECEIVE_PRIORITY;
    config.interruptConfig.rxf0n.interruptLine      = IfxCan_InterruptLine_0;
    config.interruptConfig.rxf0n.typeOfService      = IfxSrc_Tos_cpu0;

    IfxCan_Can_initNode(&node, &config);
    initFilter();
    Board_wakeTransceiver();
}

static uint32 uptime(void)
{
    uint32 ticks = (uint32)IfxStm_getFrequency(&MODULE_STM0) / STATUS_UPTIME_PER_UNIT;
    return (uint32)(IfxStm_get(&MODULE_STM0) / ticks);
}

static void sendStatus(void)
{
    static uint8   counter;
    uint32         data[STATUS_WORDS] = {0};
    IfxCan_Message message;
    Ifx_CAN_N_ECR  errors;
    boolean        interrupts;

    errors.U = node.node->ECR.U;

    Signal_set(data, STATUS_COUNTER, counter++);
    Signal_set(data, STATUS_LED1, Board_isLedOn(Board_Led_1));
    Signal_set(data, STATUS_LED2, Board_isLedOn(Board_Led_2));
    Signal_set(data, STATUS_BUTTON1, Board_isButtonPressed());
    Signal_set(data, STATUS_UPTIME, uptime());
    Signal_set(data, STATUS_TRANSMIT_ERRORS, errors.B.TEC);
    Signal_set(data, STATUS_RECEIVE_ERRORS, errors.B.REC);

    /* The counter and the tokens have to come from the same command. */
    interrupts = IfxCpu_disableInterrupts();
    Signal_set(data, STATUS_COMMAND_COUNTER, commandCounter);
    Signal_set(data, STATUS_TOKEN_ECHO_A, tokenA);
    Signal_set(data, STATUS_TOKEN_ECHO_B, tokenB);
    IfxCpu_restoreInterrupts(interrupts);

    IfxCan_Can_initMessage(&message);
    message.messageId      = STATUS_ID;
    message.dataLengthCode = (IfxCan_DataLengthCode)STATUS_DLC;
    message.frameMode      = IfxCan_FrameMode_fdLongAndFast;

    /* Returns busy while nobody acknowledges the previous frame. This cycle is then left out. */
    (void)IfxCan_Can_sendMessage(&node, &message, data);

    /* The node leaves the bus after too many errors, and returns only when told to. */
    if (IfxCan_Node_getBusOffStatus(node.node) == IfxCan_CanNodeBusOffErrorStatus_BusOffErr)
    {
        node.node->CCCR.B.INIT = 0;
    }
}

void core0_main(void)
{
    IfxCpu_enableInterrupts();
    IfxScuWdt_disableCpuWatchdog(IfxScuWdt_getCpuWatchdogPassword());
    IfxScuWdt_disableSafetyWatchdog(IfxScuWdt_getSafetyWatchdogPassword());
    IfxCpu_emitEvent(&cpuSyncEvent);
    IfxCpu_waitEvent(&cpuSyncEvent, 1);

    Board_init();
    initCan();

    uint32 period = IfxStm_getTicksFromMilliseconds(&MODULE_STM0, STATUS_CYCLE_MS);
    uint64 due    = IfxStm_get(&MODULE_STM0);

    while (1)
    {
        if (IfxStm_get(&MODULE_STM0) >= due)
        {
            due += period;
            Board_toggleLed(Board_Led_1);
            sendStatus();
        }
    }
}
