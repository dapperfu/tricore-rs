/*
 * The XCP server: frames, event and memory ranges. The CAN node belongs to the caller.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 * Plans: 33@plans/20270101_150600_full-board-demo.md
 */
#include "KitXcp.h"
#include "KitBoard.h"
#include "xcp.h"

#define EVENT_10MS 0
#define UNIT_1MS   6

typedef struct
{
    uint32  start;
    uint32  size;
    boolean writable;
} Range;

static const Range ranges[] = {
    {0x70000000, KIT_DSPR_SIZE, TRUE},   /* data memory of CPU0 */
    {0x90000000, KIT_LMU_SIZE, TRUE},    /* shared memory */
    {0xB0000000, KIT_LMU_SIZE, TRUE},    /* the same, not cached */
    {0x80000000, KIT_FLASH_SIZE, FALSE}, /* program flash */
};

static const xcp_event_desc_t events[] = {{"10ms", 10, UNIT_1MS}};

static KitXcp_Send sendFrame;
static boolean     lostMaster;

int KitXcp_isAccessible(const void *address, unsigned long length, int write)
{
    uint32 start = (uint32)address;
    uint32 i;

    for (i = 0; i < sizeof(ranges) / sizeof(ranges[0]); ++i)
    {
        const Range *range = &ranges[i];

        if (start >= range->start && length <= range->size && start - range->start <= range->size - length)
        {
            return !write || range->writable;
        }
    }
    return 0;
}

/* Nobody acknowledged: end the session, so that the measurements stop. */
static void endLostSession(void)
{
    if (lostMaster)
    {
        lostMaster = FALSE;
        xcp_disconnect();
    }
}

static int transmit(void *context, uint32_t id, const uint8_t *data, uint8_t length)
{
    (void)context;
    if (sendFrame(id, data, length))
    {
        return 0;
    }
    lostMaster = TRUE;
    return -1;
}

void KitXcp_start(KitXcp_Send send)
{
    sendFrame = send;
    xcp_can_init(transmit, NULL_PTR, KIT_XCP_RESPONSE_ID);
    xcp_set_events(events, sizeof(events) / sizeof(events[0]));
}

void KitXcp_execute(const uint8 *data, uint32 length)
{
    endLostSession();
    xcp_can_rx(data, (uint8_t)length);
}

void KitXcp_event10ms(void)
{
    endLostSession();
    xcp_event(EVENT_10MS);
}
