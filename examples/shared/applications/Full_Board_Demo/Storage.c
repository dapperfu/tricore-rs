/*
 * What Full_Board_Demo keeps in the EEPROM. Each record is one page with a check value: the EEPROM writes
 * a page in one cycle, so a power failure damages no other record.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 38@plans/20270101_151936_i2c-eeprom.md
 */
#include "Storage.h"
#include <string.h>
#include "Kit.h"
#include "KitEeprom.h"

/* A write takes at most 5 ms. */
#define WRITE_TIMEOUT_MS 20

#define SETTINGS_VERSION 1

typedef enum
{
    Record_starts,
    Record_settings,
    Record_count
} Record;

typedef struct
{
    uint32 starts;
    uint32 inverted;
} Starts;

typedef struct
{
    uint8  version;
    uint8  led1Manual;
    uint16 led1Request;
    uint16 waveFrequency;
    uint16 check;
} Settings;

typedef union
{
    Starts   starts;
    Settings settings;
    uint8    bytes[KIT_EEPROM_PAGE_SIZE];
} Page;

static Page          pages[Record_count];
static boolean       pending[Record_count];
static Storage_State state = Storage_State_absent;
/* When the EEPROM last answered. */
static uint32 lastAnswer;

static uint8 addressOf(Record record)
{
    return (uint8)(record * KIT_EEPROM_PAGE_SIZE);
}

static uint16 checkOf(const Settings *settings)
{
    return (uint16)~(settings->version + settings->led1Manual + settings->led1Request + settings->waveFrequency);
}

/* After a reset, the last write of the program before it may still run. */
static boolean read(uint8 address, uint8 *data, uint32 size)
{
    uint32           begin = Kit_now();
    KitEeprom_Result result;

    do
    {
        result = KitEeprom_read(address, data, size);
    } while (result == KitEeprom_Result_busy && Kit_now() - begin < WRITE_TIMEOUT_MS);
    return result == KitEeprom_Result_ok;
}

void Storage_init(uint8 *eui48)
{
    Starts *starts = &pages[Record_starts].starts;

    KitEeprom_init();
    memset(eui48, 0, KIT_EEPROM_EUI48_SIZE);
    if (read(addressOf(Record_starts), (uint8 *)pages, sizeof(pages)) &&
        KitEeprom_readEui48(eui48) == KitEeprom_Result_ok)
    {
        state      = Storage_State_writing;
        lastAnswer = Kit_now();
    }
    if (state == Storage_State_absent || starts->inverted != ~starts->starts)
    {
        starts->starts = 0;
    }
    ++starts->starts;
    starts->inverted       = ~starts->starts;
    pending[Record_starts] = TRUE;
}

boolean Storage_load(Storage_Settings *settings)
{
    const Settings *stored = &pages[Record_settings].settings;

    if (state == Storage_State_absent || stored->version != SETTINGS_VERSION || stored->check != checkOf(stored))
    {
        return FALSE;
    }
    settings->led1Manual    = stored->led1Manual != 0;
    settings->led1Request   = stored->led1Request;
    settings->waveFrequency = stored->waveFrequency;
    return TRUE;
}

void Storage_save(const Storage_Settings *settings)
{
    Settings *stored = &pages[Record_settings].settings;

    stored->version          = SETTINGS_VERSION;
    stored->led1Manual       = settings->led1Manual;
    stored->led1Request      = settings->led1Request;
    stored->waveFrequency    = settings->waveFrequency;
    stored->check            = checkOf(stored);
    pending[Record_settings] = TRUE;
    if (state == Storage_State_ready)
    {
        state      = Storage_State_writing;
        lastAnswer = Kit_now();
    }
}

boolean Storage_poll(void)
{
    Record record = pending[Record_starts] ? Record_starts : Record_settings;

    if (state != Storage_State_writing)
    {
        return FALSE;
    }
    if (!pending[record])
    {
        state = Storage_State_ready;
        return FALSE;
    }
    switch (KitEeprom_writePage(addressOf(record), pages[record].bytes))
    {
    case KitEeprom_Result_ok:
        lastAnswer      = Kit_now();
        pending[record] = FALSE;
        return record == Record_settings;
    case KitEeprom_Result_busy:
        if (Kit_now() - lastAnswer > WRITE_TIMEOUT_MS)
        {
            state = Storage_State_absent;
        }
        return FALSE;
    default:
        state = Storage_State_absent;
        return FALSE;
    }
}

Storage_State Storage_getState(void)
{
    return state;
}

uint32 Storage_getStarts(void)
{
    return pages[Record_starts].starts.starts;
}
