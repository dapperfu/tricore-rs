/*
 * Signals in the data of a CAN frame. Their positions come from the header that the build makes from
 * the DBC file: Signal_set(data, STATUS_COUNTER, 5).
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef SIGNAL_H
#define SIGNAL_H

#include "Ifx_Types.h"

IFX_INLINE uint32 Signal_get(const uint32 *data, uint32 word, uint32 bit, uint32 length)
{
    return (data[word] >> bit) & (0xFFFFFFFFu >> (32 - length));
}

/* Adds a signal to data that starts as zero. */
IFX_INLINE void Signal_set(uint32 *data, uint32 word, uint32 bit, uint32 length, uint32 value)
{
    data[word] |= (value & (0xFFFFFFFFu >> (32 - length))) << bit;
}

#endif
