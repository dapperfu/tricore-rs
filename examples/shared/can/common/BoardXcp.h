/*
 * XCP next to the other frames of a CAN node: commands arrive in FIFO 1, and responses leave through
 * the transmit FIFO. Transmit buffer 0 and FIFO 0 stay free for the example.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef BOARD_XCP_H
#define BOARD_XCP_H

#include "IfxCan_Can.h"

/* Adds the buffers to the configuration, for one filter of the example and one of XCP. */
void BoardXcp_configure(IfxCan_Can_NodeConfig *config);

/* Call it after IfxCan_Can_initNode. XCP takes filter 1. */
void BoardXcp_start(IfxCan_Can_Node *node);

/* Executes the commands that arrived. Call it in the main loop, where KitXcp_event10ms is called too. */
void BoardXcp_poll(void);

#endif
