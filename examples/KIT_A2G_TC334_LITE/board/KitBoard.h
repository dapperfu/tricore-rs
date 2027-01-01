/*
 * What the kit examples need to know about the KIT_A2G_TC334_LITE. The sources are the same for each kit.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
 */
#ifndef KIT_BOARD_H
#define KIT_BOARD_H

#define KIT_NAME "TC334 Lite Kit"

/* STB of the CAN transceiver. */
#define KIT_CAN_STANDBY (&MODULE_P20), 9

/* The TC33x has no I2C module either. */
#define KIT_HAS_EEPROM 0

/* Bytes of the data memory of CPU0, of its DLMU and of the program flash. */
#define KIT_DSPR_SIZE  (192 * 1024)
#define KIT_LMU_SIZE   (8 * 1024)
#define KIT_FLASH_SIZE (2 * 1024 * 1024)

#endif
