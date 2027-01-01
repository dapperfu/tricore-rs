/*
 * What the program does, without the operating system. The system only decides when.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef APP_H
#define APP_H

#define APP_BLINK_MS 500
#define APP_POLL_MS  1

/* First call of core0_main. Starts no interrupt, because that is the work of the system. */
void App_init(void);

/* Every APP_BLINK_MS: LED1 goes on or off. While it is not enabled, it is off. */
void App_blink(void);

/* Every APP_POLL_MS: answers the XCP master. Call it from one task alone. */
void App_poll(void);

#endif
