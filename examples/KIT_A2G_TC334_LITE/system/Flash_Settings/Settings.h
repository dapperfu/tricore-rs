/*
 * One setting that survives a reset and a loss of power, in the data flash of the TC334.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_182630_examples-sorted-by-board.md
 */
#ifndef SETTINGS_H
#define SETTINGS_H

#include "Ifx_Types.h"

typedef enum
{
    Settings_Event_none,
    Settings_Event_erasing, /* The other sector is being erased, which takes up to half a second. */
    Settings_Event_stored,
    Settings_Event_failed /* The flash does not keep what was written. */
} Settings_Event;

/* Finds the newest record. Returns false when there is none, and leaves value as it is. */
boolean Settings_load(uint8 *value);

/* Returns at once. Settings_poll does the work. A value that is not written yet is replaced. */
void Settings_save(uint8 value);

/* Takes the next step. Call it every millisecond. It never waits for the flash. */
Settings_Event Settings_poll(void);

/* Records that still fit into the sector. */
uint32 Settings_getFree(void);

#endif
