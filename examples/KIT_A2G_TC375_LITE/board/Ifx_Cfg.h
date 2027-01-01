/*
 * iLLD configuration of the CAN examples for KIT_A2G_TC375_LITE.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef IFX_CFG_H
#define IFX_CFG_H

/* TC375 in LQFP176. The pin package selects which pins iLLD declares. */
#define DEVICE_TC37X 1
#define IFX_PIN_PACKAGE_LQFP176 1

/* Crystal of the board. The PLLs keep the defaults of iLLD: 300 MHz for the CPUs, 80 MHz for CAN. */
#define IFX_CFG_SCU_XTAL_FREQUENCY (20000000)

#endif
