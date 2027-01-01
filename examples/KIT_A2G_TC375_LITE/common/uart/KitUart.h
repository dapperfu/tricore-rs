/*
 * USB serial port of KIT_A2G_TC375_LITE: ASCLIN0 with 115200 bit/s, 8 data bits, no parity.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_UART_H
#define KIT_UART_H

#include "Ifx_Types.h"

void KitUart_init(void);

/* Waits only while the buffer of 256 characters is full. */
void KitUart_write(const char *text);

/* Returns false when no character arrived. */
boolean KitUart_read(char *character);

#endif
