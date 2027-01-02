/*
 * The start of CPU0 for an example with an operating system.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef START_H
#define START_H

/* First call of core0_main: watchdogs off, and all CPUs started. Interrupts stay off for the system. */
void Start_cpu0(void);

#endif
