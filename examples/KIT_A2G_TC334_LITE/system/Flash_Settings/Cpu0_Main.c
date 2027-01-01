/*
 * A setting in the data flash, because the TC334 Lite Kit has no EEPROM.
 *
 * BUTTON1 selects one of four brightnesses of LED1, and the next start has it again. LED2 is on while the
 * flash erases a sector. LED1 and the button work meanwhile. The key f on the serial port stores the
 * setting again until the sector is full, so that the next press of BUTTON1 shows the change to the other.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_182630_examples-sorted-by-board.md
 */
#include "Kit.h"
#include "KitPwm.h"
#include "KitUart.h"
#include "Settings.h"

#define LEVELS 4

/* Share of the time in which LED1 is on, in 0.1 %. */
static const uint16 brightness[LEVELS] = {20, 100, 400, 1000};

/* For the debugger and the SIL test. */
volatile uint8  level;
volatile uint32 recordsStored;

static void write(const char *name, uint32 value, const char *rest)
{
    char text[12];

    Kit_formatUnsigned(text, value);
    KitUart_write(name);
    KitUart_write(text);
    KitUart_write(rest);
}

static void start(void)
{
    uint8 stored = 0;

    if (Settings_load(&stored) && stored < LEVELS)
    {
        level = stored;
        write("level ", level, "\r\n");
    }
    else
    {
        KitUart_write("nothing stored\r\n");
    }
    KitPwm_setBrightness(brightness[level]);
}

/* Returns whether a record has been written. */
static boolean store(boolean quiet)
{
    switch (Settings_poll())
    {
    case Settings_Event_erasing:
        Kit_setLed(Kit_Led_2, TRUE);
        KitUart_write("erase\r\n");
        return FALSE;
    case Settings_Event_stored:
        Kit_setLed(Kit_Led_2, FALSE);
        ++recordsStored;
        if (!quiet)
        {
            write("stored ", level, "\r\n");
        }
        return TRUE;
    case Settings_Event_failed:
        Kit_setLed(Kit_Led_2, FALSE);
        KitUart_write("flash error\r\n");
        return FALSE;
    default:
        return FALSE;
    }
}

void core0_main(void)
{
    boolean filling = FALSE;
    char    key;

    Kit_init();
    KitUart_init();
    KitPwm_init();
    start();

    while (1)
    {
        Kit_waitTick();
        if (Kit_wasButtonPressed())
        {
            level = (uint8)((level + 1) % LEVELS);
            KitPwm_setBrightness(brightness[level]);
            Settings_save(level);
        }
        if (KitUart_read(&key) && key == 'f' && Settings_getFree() > 0)
        {
            filling = TRUE;
            Settings_save(level);
        }
        if (store(filling) && filling)
        {
            filling = Settings_getFree() > 0;
            if (filling)
            {
                Settings_save(level);
            }
            else
            {
                KitUart_write("full\r\n");
            }
        }
    }
}
