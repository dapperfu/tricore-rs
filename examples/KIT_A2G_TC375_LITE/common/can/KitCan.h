/*
 * CAN node 0 of KIT_A2G_TC375_LITE at its transceiver: classic CAN with 500 kbit/s.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_CAN_H
#define KIT_CAN_H

#include "Ifx_Types.h"

/* Joins the bus. Of the received frames only those with these standard identifiers are kept. Both may
 * be the same. */
void KitCan_init(uint32 receiveId, uint32 otherId);

/* Queues a frame of up to 8 bytes. Returns false when 16 frames wait, because nobody acknowledges. */
boolean KitCan_send(uint32 id, const void *data, uint32 length);

/* Copies the oldest received frame and its identifier. Returns its number of bytes, or -1 when none is there. */
sint32 KitCan_receive(uint32 *id, uint8 data[8]);

#endif
