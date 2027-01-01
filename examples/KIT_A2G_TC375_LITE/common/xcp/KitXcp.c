/*
 * The XCP server on CAN node 0: frames, event and memory ranges.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "KitXcp.h"
#include "KitCan.h"
#include "xcp.h"

#define COMMAND_ID  0x7E0
#define RESPONSE_ID 0x7E1

#define EVENT_10MS 0
#define UNIT_1MS   6

typedef struct
{
    uint32  start;
    uint32  size;
    boolean writable;
} Range;

static const Range ranges[] = {
    {0x70000000, 240 * 1024, TRUE},       /* data memory of CPU0 */
    {0x90000000, 3 * 64 * 1024, TRUE},    /* shared memory */
    {0xB0000000, 3 * 64 * 1024, TRUE},    /* the same, not cached */
    {0x80000000, 6 * 1024 * 1024, FALSE}, /* program flash */
};

static const xcp_event_desc_t events[] = {{"10ms", 10, UNIT_1MS}};

static boolean lostMaster;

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

static int transmit(void *context, uint32_t id, const uint8_t *data, uint8_t length)
{
    (void)context;
    if (KitCan_send(id, data, length))
    {
        return 0;
    }
    lostMaster = TRUE;
    return -1;
}

void KitXcp_init(void)
{
    KitCan_init(COMMAND_ID);
    xcp_can_init(transmit, NULL_PTR, RESPONSE_ID);
    xcp_set_events(events, sizeof(events) / sizeof(events[0]));
}

void KitXcp_poll(void)
{
    uint8  data[8];
    sint32 length;

    /* Nobody acknowledges: end the session, so that the measurements stop. */
    if (lostMaster)
    {
        lostMaster = FALSE;
        xcp_disconnect();
    }
    while ((length = KitCan_receive(data)) >= 0)
    {
        xcp_can_rx(data, (uint8_t)length);
    }
}

void KitXcp_event10ms(void)
{
    xcp_event(EVENT_10MS);
}
