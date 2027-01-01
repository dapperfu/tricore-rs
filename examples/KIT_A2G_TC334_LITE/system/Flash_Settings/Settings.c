/*
 * A flash cell can only be erased together with its sector of 4 KiB, which is slow and wears it out. So
 * each new value is a new record of one page behind the last one, and the newest record counts. When the
 * sector is full, the other one is erased and continues. The full sector keeps its newest record until
 * then, so a loss of power at any time leaves the old value or the new one.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 37@plans/20270101_182630_examples-sorted-by-board.md
 */
#include "Settings.h"
#include "IfxFlash.h"
#include "IfxScuWdt.h"

#define SECTOR_SIZE   0x1000u
#define PAGES         (SECTOR_SIZE / IFXFLASH_DFLASH_PAGE_LENGTH)
#define MOST_FAILURES 3

/* A page. Erased cells are 0, so an erased page is no valid record. */
typedef struct
{
    uint32 content;  /* number in bits 16 to 31, value in bits 0 to 7 */
    uint32 inverted; /* ~content */
} Record;

typedef enum
{
    State_idle,
    State_erasing,
    State_writing
} State;

static State   state;
static uint32  sector;
static uint32  nextPage;
static uint16  number;
static uint8   newest;
static boolean pending;
static uint32  failures;
static uint32  written; /* content of the record that is being written */

static uint32 addressOf(uint32 inSector, uint32 page)
{
    return IFXFLASH_DFLASH_START + inSector * SECTOR_SIZE + page * IFXFLASH_DFLASH_PAGE_LENGTH;
}

static Record read(uint32 inSector, uint32 page)
{
    const volatile Record *record = (const volatile Record *)addressOf(inSector, page);
    Record                 copy   = {record->content, record->inverted};

    return copy;
}

static boolean isValid(Record record)
{
    return record.inverted == ~record.content;
}

static boolean isBusy(void)
{
    return DMU_HF_STATUS.B.D0BUSY != 0;
}

/*
 * Purpose: Read cells that a reset or a loss of power damaged during a write.
 * Rationale: Such a cell has an error that the ECC cannot correct, and reading it would raise a trap. The
 * inverted copy in each record finds it as well.
 * Requirements: None
 * Plans: 37@plans/20270101_182630_examples-sorted-by-board.md
 */
static void disableReadTraps(void)
{
    uint16 password = IfxScuWdt_getCpuWatchdogPassword();

    IfxScuWdt_clearCpuEndinit(password);
    DMU_HF_ECCC.B.TRAPDIS = 3;
    IfxScuWdt_setCpuEndinit(password);
}

static void startErase(uint32 inSector)
{
    uint16 password = IfxScuWdt_getSafetyWatchdogPassword();

    IfxFlash_clearStatus(0);
    IfxScuWdt_clearSafetyEndinit(password);
    IfxFlash_eraseSector(addressOf(inSector, 0));
    IfxScuWdt_setSafetyEndinit(password);
}

static void startWrite(uint32 inSector, uint32 page, uint32 content)
{
    uint16 password = IfxScuWdt_getSafetyWatchdogPassword();
    uint32 address  = addressOf(inSector, page);

    IfxFlash_clearStatus(0);
    IfxFlash_enterPageMode(address);
    /* Takes less than a microsecond. */
    IfxFlash_waitUnbusy(0, IfxFlash_FlashType_D0);
    IfxFlash_loadPage2X32(address, content, ~content);
    IfxScuWdt_clearSafetyEndinit(password);
    IfxFlash_writePage(address);
    IfxScuWdt_setSafetyEndinit(password);
}

boolean Settings_load(uint8 *value)
{
    boolean found = FALSE;
    uint32  inSector;
    uint32  page;

    disableReadTraps();
    for (inSector = 0; inSector < 2; ++inSector)
    {
        for (page = 0; page < PAGES; ++page)
        {
            Record record = read(inSector, page);
            uint16 its    = (uint16)(record.content >> 16);

            /* The difference also works when the number starts again at 0. */
            if (isValid(record) && (!found || (sint16)(its - number) > 0))
            {
                found  = TRUE;
                number = its;
                newest = (uint8)record.content;
                sector = inSector;
            }
        }
    }
    /* Continue behind the last page that is not empty, also if it is damaged. */
    for (nextPage = PAGES; nextPage > 0; --nextPage)
    {
        Record record = read(sector, nextPage - 1);

        if (record.content != 0 || record.inverted != 0)
        {
            break;
        }
    }
    if (found)
    {
        *value = newest;
    }
    return found;
}

void Settings_save(uint8 value)
{
    newest   = value;
    pending  = TRUE;
    failures = 0;
}

static Settings_Event startNext(void)
{
    if (nextPage == PAGES)
    {
        startErase(1 - sector);
        state = State_erasing;
        return Settings_Event_erasing;
    }
    written = ((uint32)(uint16)(number + 1) << 16) | newest;
    pending = FALSE;
    startWrite(sector, nextPage, written);
    state = State_writing;
    return Settings_Event_none;
}

static Settings_Event finishWrite(void)
{
    Record record = read(sector, nextPage);

    state = State_idle;
    ++nextPage;
    if (isValid(record) && record.content == written)
    {
        ++number;
        failures = 0;
        return Settings_Event_stored;
    }
    /* The next page may be better. */
    if (++failures < MOST_FAILURES)
    {
        pending = TRUE;
        return Settings_Event_none;
    }
    return Settings_Event_failed;
}

Settings_Event Settings_poll(void)
{
    if (isBusy())
    {
        return Settings_Event_none;
    }
    switch (state)
    {
    case State_erasing:
        sector   = 1 - sector;
        nextPage = 0;
        state    = State_idle;
        return Settings_Event_none;
    case State_writing:
        return finishWrite();
    default:
        return pending ? startNext() : Settings_Event_none;
    }
}

uint32 Settings_getFree(void)
{
    return PAGES - nextPage;
}
