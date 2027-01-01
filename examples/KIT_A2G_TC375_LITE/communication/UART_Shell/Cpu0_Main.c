/*
 * Commands over the USB serial port, 115200 bit/s: help, led1 on, led1 off, led2 on, led2 off, status.
 *
 * A line ends with a carriage return or a line feed. The answer is ok, error or a line of values.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 43@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include <string.h>
#include "Kit.h"
#include "KitBoard.h"
#include "KitPot.h"
#include "KitUart.h"

#define LINE_SIZE 32

static void writeValue(const char *name, uint32 value)
{
    char text[12];

    Kit_formatUnsigned(text, value);
    KitUart_write(name);
    KitUart_write(text);
}

static void writeStatus(void)
{
    writeValue("led1=", Kit_isLedOn(Kit_Led_1));
    writeValue(" led2=", Kit_isLedOn(Kit_Led_2));
    writeValue(" button=", Kit_isButtonDown());
    writeValue(" pot=", KitPot_read());
    KitUart_write("\r\n");
}

static void execute(const char *line)
{
    static const struct
    {
        const char *text;
        Kit_Led     led;
        boolean     on;
    } switches[] = {
        {"led1 on", Kit_Led_1, TRUE},
        {"led1 off", Kit_Led_1, FALSE},
        {"led2 on", Kit_Led_2, TRUE},
        {"led2 off", Kit_Led_2, FALSE},
    };
    uint32 i;

    for (i = 0; i < sizeof(switches) / sizeof(switches[0]); ++i)
    {
        if (strcmp(line, switches[i].text) == 0)
        {
            Kit_setLed(switches[i].led, switches[i].on);
            KitUart_write("ok\r\n");
            return;
        }
    }
    if (strcmp(line, "status") == 0)
    {
        writeStatus();
    }
    else if (strcmp(line, "help") == 0)
    {
        KitUart_write("led1|led2 on|off, status, help\r\n");
    }
    else
    {
        KitUart_write("error\r\n");
    }
}

/* Collects a line. One that is too long is an error as a whole, not a command and a rest. */
static void receive(char character)
{
    static char   line[LINE_SIZE];
    static uint32 length;

    if (character != '\r' && character != '\n')
    {
        if (length < LINE_SIZE)
        {
            line[length++] = character;
        }
    }
    else if (length == LINE_SIZE)
    {
        length = 0;
        KitUart_write("error\r\n");
    }
    else if (length > 0)
    {
        line[length] = '\0';
        length       = 0;
        execute(line);
    }
}

void core0_main(void)
{
    char character;

    Kit_init();
    KitPot_init();
    KitUart_init();
    KitUart_write(KIT_NAME "\r\n");

    while (1)
    {
        Kit_waitTick();
        while (KitUart_read(&character))
        {
            receive(character);
        }
    }
}
