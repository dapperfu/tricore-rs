/*
 * CAN node 0 of KIT_A2G_TC375_LITE, without interrupts.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "KitCan.h"
#include <string.h>
#include "IfxCan_Can.h"
#include "IfxPort.h"
#include "KitBoard.h"

#define BAUD_RATE     500000
#define TRANSMIT_SIZE 16
#define RECEIVE_SIZE  16

/* STB of the TLE9251V. Its own pull-up keeps it in standby until the pin drives low. */
#define STANDBY KIT_CAN_STANDBY

/* The driver copies as many words as the length code of a received frame stands for, up to 64 bytes. */
#define MAX_DATA_WORDS 16

static const IfxCan_Can_Pins pins = {
    .txPin     = &IfxCan_TXD00_P20_8_OUT,
    .txPinMode = IfxPort_OutputMode_pushPull,
    .rxPin     = &IfxCan_RXD00B_P20_7_IN,
    .rxPinMode = IfxPort_InputMode_pullUp,
    .padDriver = IfxPort_PadDriver_cmosAutomotiveSpeed1,
};

static IfxCan_Can_Node node;

void KitCan_init(uint32 receiveId, uint32 otherId)
{
    IfxCan_Can            module;
    IfxCan_Can_Config     moduleConfig;
    IfxCan_Can_NodeConfig config;
    IfxCan_Filter         filter = {
                .number               = 0,
                .elementConfiguration = IfxCan_FilterElementConfiguration_storeInRxFifo0,
                .type                 = IfxCan_FilterType_dualId,
                .id1                  = receiveId,
                .id2                  = otherId,
    };

    IfxCan_Can_initModuleConfig(&moduleConfig, &MODULE_CAN0);
    IfxCan_Can_initModule(&module, &moduleConfig);

    IfxCan_Can_initNodeConfig(&config, &module);
    config.nodeId            = IfxCan_NodeId_0;
    config.pins              = &pins;
    config.frame.type        = IfxCan_FrameType_transmitAndReceive;
    config.frame.mode        = IfxCan_FrameMode_standard;
    config.baudRate.baudrate = BAUD_RATE;

    /* A FIFO keeps the order of the frames, which the answers of XCP need. */
    config.txConfig.txMode                   = IfxCan_TxMode_fifo;
    config.txConfig.dedicatedTxBuffersNumber = 0;
    config.txConfig.txFifoQueueSize          = TRANSMIT_SIZE;

    config.rxConfig.rxMode      = IfxCan_RxMode_fifo0;
    config.rxConfig.rxFifo0Size = RECEIVE_SIZE;

    /* Without "both", extended frames would keep the reset value: accept all into FIFO 0. */
    config.filterConfig.messageIdLength                    = IfxCan_MessageIdLength_both;
    config.filterConfig.standardListSize                   = 1;
    config.filterConfig.standardFilterForNonMatchingFrames = IfxCan_NonMatchingFrame_reject;
    config.filterConfig.extendedFilterForNonMatchingFrames = IfxCan_NonMatchingFrame_reject;
    config.filterConfig.rejectRemoteFramesWithStandardId   = TRUE;
    config.filterConfig.rejectRemoteFramesWithExtendedId   = TRUE;

    IfxCan_Can_initNode(&node, &config);
    IfxCan_Can_setStandardFilter(&node, &filter);

    IfxPort_setPinLow(STANDBY);
    IfxPort_setPinModeOutput(STANDBY, IfxPort_OutputMode_pushPull, IfxPort_OutputIdx_general);
}

boolean KitCan_send(uint32 id, const void *data, uint32 length)
{
    uint32         words[2] = {0};
    IfxCan_Message message;

    /* The node leaves the bus after too many errors, and returns only when told to. */
    if (IfxCan_Node_getBusOffStatus(node.node) == IfxCan_CanNodeBusOffErrorStatus_BusOffErr)
    {
        node.node->CCCR.B.INIT = 0;
    }

    memcpy(words, data, length);
    IfxCan_Can_initMessage(&message);
    message.messageId          = id;
    message.dataLengthCode     = (IfxCan_DataLengthCode)length;
    message.storeInTxFifoQueue = TRUE;
    return IfxCan_Can_sendMessage(&node, &message, words) == IfxCan_Status_ok;
}

sint32 KitCan_receive(uint32 *id, uint8 data[8])
{
    uint32         words[MAX_DATA_WORDS];
    IfxCan_Message message;
    uint32         length;

    if (IfxCan_Can_getRxFifo0FillLevel(&node) == 0)
    {
        return -1;
    }
    IfxCan_Can_initMessage(&message);
    message.readFromRxFifo0 = TRUE;
    IfxCan_Can_readMessage(&node, &message, words);

    /* Codes above 8 also stand for 8 bytes in classic CAN. */
    length = message.dataLengthCode > 8 ? 8 : message.dataLengthCode;
    memcpy(data, words, length);
    *id = message.messageId;
    return (sint32)length;
}
