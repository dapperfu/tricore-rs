/*
 * What Full_Board_Demo keeps in the EEPROM: the number of starts, and the settings.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 38@plans/20270101_151936_i2c-eeprom.md
 */
#ifndef STORAGE_H
#define STORAGE_H

#include "Ifx_Types.h"

typedef enum
{
    Storage_State_absent, /* No EEPROM, or it does not work. Nothing is stored. */
    Storage_State_ready,
    Storage_State_writing
} Storage_State;

typedef struct
{
    boolean led1Manual;
    uint16  led1Request;   /* 0.1 % */
    uint16  waveFrequency; /* 0.01 Hz */
} Storage_Settings;

/* Counts this start and reads the address of the board, which has 6 bytes. */
void Storage_init(uint8 *eui48);

/* Returns false when no valid settings are stored. */
boolean Storage_load(Storage_Settings *settings);

/* Returns at once. Storage_poll does the work. */
void Storage_save(const Storage_Settings *settings);

/* Writes at most one page. Call it every 10 ms. Returns true when the settings have been written. */
boolean Storage_poll(void);

Storage_State Storage_getState(void);

/* This start included. */
uint32 Storage_getStarts(void);

#endif
