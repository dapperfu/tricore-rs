/*
 * Configuration of the XCP server for classic CAN. xcp_config.h includes this file.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef XCP_CFG_H
#define XCP_CFG_H

/* XCP_STATION_ID, from the folder of the example. */
#include "XcpName.h"

/* One packet in each frame. */
#define XCP_MAX_CTO 8
#define XCP_MAX_DTO 8

#define XCP_MAX_DAQ       4
#define XCP_MAX_ODT       16
#define XCP_MAX_ODT_ENTRY 64
#define XCP_MAX_EVENT     1

/* Commands and the event both run in the main loop of CPU0. */
#define XCP_ENABLE_LOCK 0

/* With time stamps, the server would refuse a measurement of more than 3 bytes, such as a float32. */
#define XCP_ENABLE_TIMESTAMP 0

/* Any other address gets an error response instead of a trap. */
int KitXcp_isAccessible(const void *address, unsigned long length, int write);
#define XCP_READ_ALLOWED(p, n)  KitXcp_isAccessible((p), (n), 0)
#define XCP_WRITE_ALLOWED(p, n) KitXcp_isAccessible((p), (n), 1)

#endif
