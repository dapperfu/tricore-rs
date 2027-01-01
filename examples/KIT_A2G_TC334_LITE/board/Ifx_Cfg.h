/*
 * iLLD configuration of the examples for KIT_A2G_TC334_LITE.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
 */
#ifndef IFX_CFG_H
#define IFX_CFG_H

/* TC334 in TQFP144. The pin package selects which pins iLLD declares. */
#define DEVICE_TC33X 1
#define IFX_PIN_PACKAGE_TQFP144 1

/* Crystal of the board. The PLLs keep the defaults of iLLD: 300 MHz for the CPU, 80 MHz for CAN. */
#define IFX_CFG_SCU_XTAL_FREQUENCY (20000000)

#endif
