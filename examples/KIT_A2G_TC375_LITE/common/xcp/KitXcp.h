/*
 * XCP on CAN for KIT_A2G_TC375_LITE: commands 0x7E0, responses and measurements 0x7E1.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_XCP_H
#define KIT_XCP_H

#include "Ifx_Types.h"

/* Joins the CAN bus with KitCan_init. The example may send frames of its own with KitCan_send. */
void KitXcp_init(void);

/* Executes the commands that arrived. */
void KitXcp_poll(void);

/* Sends the measurements that the master asked for. Call it every 10 ms. */
void KitXcp_event10ms(void);

#endif
