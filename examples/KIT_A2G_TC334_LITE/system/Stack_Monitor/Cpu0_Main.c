/*
 * How much of the small memories for calls is used: 2 KiB of stack, 1 KiB of stack for interrupts, and
 * 8 KiB for the contexts that the CPU saves with each call.
 *
 * The program fills what is free with a pattern at the start. What no longer has the pattern was used at
 * some time, also by an interrupt. The UART shows the three values after the start and after each press of
 * BUTTON1, which calls a function that calls itself and needs 512 bytes more each time. LED2 warns when
 * more than 75 % of the stack was used.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 36@plans/20270101_182630_examples-sorted-by-board.md
 */
#include "IfxCpu.h"
#include "Kit.h"
#include "KitUart.h"

#define PATTERN 0x5AFE5AFEu

#define STEP_BYTES      512
#define RESERVE_BYTES   256 /* The recursion never comes closer to the end of the stack. */
#define WARNING_PERCENT 75
#define BLINK_MS        100
#define FIRST_REPORT_MS 10

/* Of the linker script of iLLD. A stack grows from its highest address to the symbol with _END. */
extern uint32 __USTACK0_END[], __USTACK0[];
extern uint32 __ISTACK0_END[], __ISTACK0[];
extern uint32 __CSA0[], __CSA0_END[];

#define CONTEXT_WORDS 16
/* The first word of a free context is the link to the next one. Any other can have the pattern. */
#define CONTEXT_MARK 8

/* Most bytes that were ever used, for the debugger and the SIL test. */
volatile uint32 stackUsed;
volatile uint32 interruptStackUsed;
volatile uint32 contextsUsed;

static uint32 bytes(const uint32 *begin, const uint32 *end)
{
    return (uint32)end - (uint32)begin;
}

static const uint32 *stackPointer(void)
{
    const uint32 *pointer;

    __asm__ volatile("mov.aa %0, %%a10" : "=a"(pointer));
    return pointer;
}

/* A link has the segment in bits 16 to 19 and the number of the context in bits 0 to 15. */
static uint32 *contextAt(uint32 link)
{
    return (uint32 *)(((link & 0xF0000u) << 12) | ((link & 0xFFFFu) << 6));
}

/* Interrupts are off: one would take a context from the list, or write to its stack. */
static void fill(void)
{
    boolean       enabled = IfxCpu_disableInterrupts();
    /* The function that runs now may use a few words below the stack pointer. */
    const uint32 *free = stackPointer() - 16;
    uint32       *word;
    uint32        link;

    for (word = __USTACK0_END; word < free; ++word)
    {
        *word = PATTERN;
    }
    for (word = __ISTACK0_END; word < __ISTACK0; ++word)
    {
        *word = PATTERN;
    }
    __dsync();
    for (link = __mfcr(CPU_FCX) & 0xFFFFFu; link != 0; link = contextAt(link)[0] & 0xFFFFFu)
    {
        contextAt(link)[CONTEXT_MARK] = PATTERN;
    }
    IfxCpu_restoreInterrupts(enabled);
}

static uint32 usedOfStack(const uint32 *end, const uint32 *top)
{
    while (end < top && *end == PATTERN)
    {
        ++end;
    }
    return bytes(end, top);
}

static uint32 usedContexts(void)
{
    uint32  used = 0;
    uint32 *context;

    __dsync();
    for (context = __CSA0; context < __CSA0_END; context += CONTEXT_WORDS)
    {
        used += context[CONTEXT_MARK] != PATTERN;
    }
    return used * CONTEXT_WORDS * 4;
}

static void write(const char *name, uint32 used, uint32 size)
{
    char text[12];

    KitUart_write(name);
    Kit_formatUnsigned(text, used);
    KitUart_write(text);
    KitUart_write(" of ");
    Kit_formatUnsigned(text, size);
    KitUart_write(text);
}

static void measure(void)
{
    uint32 size = bytes(__USTACK0_END, __USTACK0);

    stackUsed          = usedOfStack(__USTACK0_END, __USTACK0);
    interruptStackUsed = usedOfStack(__ISTACK0_END, __ISTACK0);
    contextsUsed       = usedContexts();
    Kit_setLed(Kit_Led_2, stackUsed * 100 > size * WARNING_PERCENT);

    write("stack ", stackUsed, size);
    write(", interrupts ", interruptStackUsed, bytes(__ISTACK0_END, __ISTACK0));
    write(", contexts ", contextsUsed, bytes(__CSA0, __CSA0_END));
    KitUart_write("\r\n");
}

/* Calls itself until so many bytes of the stack are in use. */
static __attribute__((noinline)) uint32 descend(uint32 target)
{
    volatile uint32 local[8];

    local[0] = bytes(stackPointer(), __USTACK0);
    /* The addition after the call keeps the compiler from turning the recursion into a loop. */
    return local[0] >= target ? 1 : descend(target) + 1;
}

void core0_main(void)
{
    uint32 limit  = bytes(__USTACK0_END, __USTACK0) - RESERVE_BYTES;
    uint32 target = 0;

    fill();
    Kit_init();
    KitUart_init();

    while (1)
    {
        Kit_waitTick();
        if (Kit_now() % BLINK_MS == 0)
        {
            Kit_toggleLed(Kit_Led_1);
        }
        if (Kit_now() == FIRST_REPORT_MS)
        {
            measure();
        }
        if (Kit_wasButtonPressed())
        {
            target = target + STEP_BYTES < limit ? target + STEP_BYTES : limit;
            descend(target);
            measure();
        }
    }
}
