/*
 * EEPROM of KIT_A2G_TC375_LITE: 24AA02E48 at I2C0. Its first half keeps 128 bytes without power. The other
 * half is write protected and holds an address of 48 bits, which no other device has.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef KIT_EEPROM_H
#define KIT_EEPROM_H

#include "Ifx_Types.h"

#define KIT_EEPROM_SIZE       128u
#define KIT_EEPROM_PAGE_SIZE  8u
#define KIT_EEPROM_EUI48_SIZE 6u

typedef enum
{
    KitEeprom_Result_ok,
    KitEeprom_Result_busy,  /* The last write still runs, for at most 5 ms. Or there is no EEPROM. */
    KitEeprom_Result_failed /* The bus does not work. */
} KitEeprom_Result;

/* To be called after Kit_init. */
void KitEeprom_init(void);

/* Takes 25 us for each byte, and 75 us in addition. */
KitEeprom_Result KitEeprom_read(uint8 address, uint8 *data, uint32 size);

/* Writes one page. The address is a multiple of the page size. Takes 250 us, and the EEPROM goes on for up
 * to 5 ms by itself. Each page can be written a million times. */
KitEeprom_Result KitEeprom_writePage(uint8 address, const uint8 *data);

/* The address of the board, in the order in which it is written. */
KitEeprom_Result KitEeprom_readEui48(uint8 *address);

#endif
