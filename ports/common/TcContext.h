/*
 * The context of a stopped task, as all systems in ports/ keep it.
 *
 * A TriCore CPU saves registers in a linked list of context save areas. The list of a stopped task starts
 * with a lower context, then comes an upper context, then one area for each function that has not
 * returned. So one word is enough to find everything: the link to the first area, as PCXI has it.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef TC_CONTEXT_H
#define TC_CONTEXT_H

#include <stdbool.h>
#include <stdint.h>

/* Value of PCXI after SVLCX. 0 is no context. */
typedef uint32_t TcContext;

/* Words of a lower context. Word 0 of both is the link to the next area. */
typedef enum
{
    TcLower_pc = 1, /* A11: where the task goes on */
    TcLower_d2 = 6, /* result of a function */
    TcLower_a4 = 8, /* A4 to A7: pointers for a function */
    TcLower_d4 = 12 /* D4 to D7: numbers for a function */
} TcLower;

/* Words of an upper context. */
typedef enum
{
    TcUpper_psw = 1,
    TcUpper_sp  = 2
} TcUpper;

/* Interrupt enable bit that the task gets back, in a link to an upper context. */
#define TC_CONTEXT_PIE (1u << 21)

/* The 16 words of an area. */
static inline uint32_t *TcContext_area(uint32_t link)
{
    return (uint32_t *)((link & 0x000F0000u) << 12 | (link & 0x0000FFFFu) << 6);
}

/* The upper context of a stopped task. */
static inline uint32_t *TcContext_upper(TcContext context)
{
    return TcContext_area(TcContext_area(context)[0]);
}

/* A new task. It starts in entry(first, second) with interrupts on. entry never returns. */
TcContext TcContext_create(void *stackTop, void *entry, const void *first, const void *second);

/* Gives all areas of a task back, which never runs again. */
void TcContext_free(TcContext context);

/* Waits for an interrupt. */
static inline void TcContext_idle(void)
{
    __asm__ volatile("wait" ::: "memory");
}

#endif
