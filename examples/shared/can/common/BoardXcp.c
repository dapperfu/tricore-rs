/*
 * XCP next to the other frames of a CAN node.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 35@plans/20270101_150600_full-board-demo.md
 */
#include "BoardXcp.h"
#include <string.h>
#include "KitXcp.h"

#define FIFO_SIZE 8

/* The driver copies as many words as the length code of a received frame stands for, up to 64 bytes. */
#define MAX_DATA_WORDS 16

static IfxCan_Can_Node *xcpNode;

void BoardXcp_configure(IfxCan_Can_NodeConfig *config)
{
    config->txConfig.txMode                   = IfxCan_TxMode_sharedFifo;
    config->txConfig.dedicatedTxBuffersNumber = 1;
    config->txConfig.txFifoQueueSize          = FIFO_SIZE;
    config->rxConfig.rxMode                   = IfxCan_RxMode_sharedAll;
    config->rxConfig.rxFifo1Size              = FIFO_SIZE;
    config->filterConfig.standardListSize     = 2;
}

/* XCP uses classic frames, also on a node with CAN FD. */
static boolean sendFrame(uint32 id, const void *data, uint32 length)
{
    uint32         words[2] = {0};
    IfxCan_Message message;

    memcpy(words, data, length);
    IfxCan_Can_initMessage(&message);
    message.messageId          = id;
    message.dataLengthCode     = (IfxCan_DataLengthCode)length;
    message.storeInTxFifoQueue = TRUE;
    return IfxCan_Can_sendMessage(xcpNode, &message, words) == IfxCan_Status_ok;
}

void BoardXcp_start(IfxCan_Can_Node *node)
{
    IfxCan_Filter filter = {
        .number               = 1,
        .elementConfiguration = IfxCan_FilterElementConfiguration_storeInRxFifo1,
        .type                 = IfxCan_FilterType_dualId,
        .id1                  = KIT_XCP_COMMAND_ID,
        .id2                  = KIT_XCP_COMMAND_ID,
    };

    xcpNode = node;
    IfxCan_Can_setStandardFilter(node, &filter);
    KitXcp_start(sendFrame);
}

void BoardXcp_poll(void)
{
    while (IfxCan_Can_getRxFifo1FillLevel(xcpNode) > 0)
    {
        uint32         words[MAX_DATA_WORDS];
        IfxCan_Message message;

        IfxCan_Can_initMessage(&message);
        message.readFromRxFifo1 = TRUE;
        IfxCan_Can_readMessage(xcpNode, &message, words);

        /* A longer frame is not from an XCP master with classic CAN. */
        if (message.dataLengthCode <= IfxCan_DataLengthCode_8)
        {
            KitXcp_execute((const uint8 *)words, message.dataLengthCode);
        }
    }
}
