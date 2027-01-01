/*
 * The common end of all entries: call the handler, then go on with the context that it returns.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: One place that changes the running task, for interrupts and for system calls.
 * Assumptions: The entry has executed SVLCX and put the handler into A15. Interrupts are off.
 * Requirements: None
 * Plans: 43@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "TcEntry.h"

__asm__(".pushsection .text.TcEntry_dispatch, \"ax\", @progbits\n"
        ".global TcEntry_dispatch\n"
        ".type   TcEntry_dispatch, @function\n"
        "TcEntry_dispatch:\n"
        "    mfcr  %d4, $pcxi\n"
        "    calli %a15\n"
        "    dsync\n"
        "    mtcr  $pcxi, %d2\n"
        "    isync\n"
        "    rslcx\n"
        "    rfe\n"
        ".size TcEntry_dispatch, . - TcEntry_dispatch\n"
        ".popsection\n");
