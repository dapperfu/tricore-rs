/*
 * What the kit examples need to know about the KIT_A2G_TC375_LITE. The sources are the same for each kit.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
 */
#ifndef KIT_BOARD_H
#define KIT_BOARD_H

#define KIT_NAME "TC375 Lite Kit"

/* STB of the CAN transceiver. */
#define KIT_CAN_STANDBY (&MODULE_P20), 6

/* 24AA02E48 at I2C0. */
#define KIT_HAS_EEPROM 1

/* Bytes of the data memory of CPU0, of the shared memory and of the program flash. */
#define KIT_DSPR_SIZE  (240 * 1024)
#define KIT_LMU_SIZE   (3 * 64 * 1024)
#define KIT_FLASH_SIZE (6 * 1024 * 1024)

#endif
