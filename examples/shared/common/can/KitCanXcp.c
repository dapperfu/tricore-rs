/*
 * XCP on the CAN node of KitCan, which an example can share for a frame of its own.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 33@plans/20270101_150600_full-board-demo.md
 */
#include "KitCan.h"
#include "KitXcp.h"

static KitXcp_Receive receiveOther;

void KitXcp_initShared(uint32 id, KitXcp_Receive receive)
{
    receiveOther = receive;
    KitCan_init(KIT_XCP_COMMAND_ID, id);
    KitXcp_start(KitCan_send);
}

void KitXcp_init(void)
{
    KitXcp_initShared(KIT_XCP_COMMAND_ID, NULL_PTR);
}

void KitXcp_poll(void)
{
    uint8  data[8];
    uint32 id;
    sint32 length;

    while ((length = KitCan_receive(&id, data)) >= 0)
    {
        if (id == KIT_XCP_COMMAND_ID)
        {
            KitXcp_execute(data, (uint32)length);
        }
        else
        {
            receiveOther(data, (uint32)length);
        }
    }
}
