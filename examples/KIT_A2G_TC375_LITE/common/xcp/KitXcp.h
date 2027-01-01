/*
 * XCP on CAN for KIT_A2G_TC375_LITE: commands 0x7E0, responses and measurements 0x7E1.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_XCP_H
#define KIT_XCP_H

#include "Ifx_Types.h"

#define KIT_XCP_COMMAND_ID  0x7E0
#define KIT_XCP_RESPONSE_ID 0x7E1

/* Queues a classic frame and keeps the order. Returns false when there is no room. */
typedef boolean (*KitXcp_Send)(uint32 id, const void *data, uint32 length);

/* Takes a frame that is not for XCP. */
typedef void (*KitXcp_Receive)(const uint8 *data, uint32 length);

/* With the CAN node of common/can, see KitCanXcp.c. KitXcp_init joins the bus, and the example may send
 * frames of its own with KitCan_send. KitXcp_initShared also receives the frames with one more
 * identifier, and KitXcp_poll gives them to the function. */
void KitXcp_init(void);
void KitXcp_initShared(uint32 id, KitXcp_Receive receive);

/* Executes the commands that arrived. */
void KitXcp_poll(void);

/* With a CAN node of the example: start once, and execute each frame with KIT_XCP_COMMAND_ID. */
void KitXcp_start(KitXcp_Send send);
void KitXcp_execute(const uint8 *data, uint32 length);

/* Sends the measurements that the master asked for. Call it every 10 ms. */
void KitXcp_event10ms(void);

#endif
