/*
 * ChibiOS/RT on the AURIX TC3xx, with GCC and iLLD.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef CHCORE_H
#define CHCORE_H

#include "TcContext.h"
#include "TcEntry.h"

#define PORT_ARCHITECTURE_TRICORE
#define PORT_ARCHITECTURE_NAME "TriCore"
#define PORT_CORE_VARIANT_NAME "TC1.6.2P"
#define PORT_COMPILER_NAME     "GCC " __VERSION__
#define PORT_INFO              "Interrupts do not nest"

#define PORT_SUPPORTS_RT        TRUE
#define PORT_NATURAL_ALIGN      sizeof(void *)
#define PORT_STACK_ALIGN        8U
#define PORT_WORKING_AREA_ALIGN 8U

#if CH_CFG_ST_TIMEDELTA > 0
#error "This port has a periodic tick only: CH_CFG_ST_TIMEDELTA must be 0"
#endif

/* Registers go to the context save areas and interrupts have their own stack. What is left is the call of
 * the scheduler after an interrupt. */
#if !defined(PORT_IDLE_THREAD_STACK_SIZE)
#define PORT_IDLE_THREAD_STACK_SIZE 128
#endif
#if !defined(PORT_INT_REQUIRED_STACK)
#define PORT_INT_REQUIRED_STACK 128
#endif

/* Main keeps the stack of the startup code, which the linker script of iLLD names like this. */
#define __main_thread_stack_base__ __USTACK0_END
#define __main_thread_stack_end__  __USTACK0

struct port_intctx
{
    TcContext link;
};

struct port_context
{
    TcContext link;
};

#define PORT_SETUP_CONTEXT(tp, wbase, wtop, pf, arg) \
    (tp)->ctx.link = TcContext_create((wtop), (void *)_port_thread_start, (void *)(pf), (arg))

#define PORT_WA_SIZE(n) ((size_t)(n) + (size_t)PORT_INT_REQUIRED_STACK)

/* All priorities of the interrupt router may call the kernel. */
#define PORT_IRQ_IS_VALID_PRIORITY(n)        (((n) > 0U) && ((n) <= 255U))
#define PORT_IRQ_IS_VALID_KERNEL_PRIORITY(n) PORT_IRQ_IS_VALID_PRIORITY(n)

/* The entry does both, see _port_irq_entry. */
#define PORT_IRQ_PROLOGUE()
#define PORT_IRQ_EPILOGUE()

#define PORT_THD_FUNCTION(tname, arg) void tname(void *arg)

#define PORT_IRQ_HANDLER(id)      void id(void)
#define PORT_FAST_IRQ_HANDLER(id) void id(void)

/* Connects a handler with the priority of its service request node:
 *
 *     PORT_IRQ_VECTOR(onButton, 10);
 *     CH_IRQ_HANDLER(onButton) { CH_IRQ_PROLOGUE(); ... CH_IRQ_EPILOGUE(); }
 */
#define PORT_IRQ_VECTOR(id, priority) TC_ENTRY(id, priority, _port_irq_entry)

#if CH_DBG_ENABLE_STACK_CHECK == TRUE
#define PORT_CHECK_STACK(otp)                                                 \
    if ((uint32_t)__builtin_frame_address(0) < (uint32_t)(otp)->wabase)       \
    {                                                                         \
        chSysHalt("stack overflow");                                          \
    }
#else
#define PORT_CHECK_STACK(otp)
#endif

/* A thread that has ended gives its context areas back after the switch. */
#define port_switch(ntp, otp)                                                 \
    do                                                                        \
    {                                                                         \
        PORT_CHECK_STACK(otp)                                                 \
        _port_switch(&(ntp)->ctx, &(otp)->ctx, (otp)->state == CH_STATE_FINAL); \
    } while (false)

void _port_switch(const struct port_context *to, struct port_context *from, uint32_t ended);
void _port_thread_start(void (*function)(void *), void *argument);
void _port_irq_entry(void);

#define port_get_lock_status() _port_interrupts_enabled()
#define port_is_locked(sts)    ((sts) == 0U)

/* Before chSysInit, main has turned interrupts off. */
#define port_init(oip) (void)(oip)

/* ICR.IE */
static inline uint32_t _port_interrupts_enabled(void)
{
    uint32_t icr;

    __asm__ volatile("mfcr %0, $icr" : "=d"(icr)::"memory");
    return icr & (1u << 15);
}

/* PSW.IS: the interrupt stack is in use. */
static inline bool port_is_isr_context(void)
{
    uint32_t psw;

    __asm__ volatile("mfcr %0, $psw" : "=d"(psw)::"memory");
    return (psw & (1u << 9)) != 0U;
}

static inline void port_disable(void)
{
    __asm__ volatile("disable" ::: "memory");
}

static inline void port_enable(void)
{
    __asm__ volatile("enable" ::: "memory");
}

static inline void port_suspend(void)
{
    port_disable();
}

static inline void port_lock(void)
{
    port_disable();
}

static inline void port_unlock(void)
{
    port_enable();
}

/* Handlers run with interrupts off. */
static inline void port_lock_from_isr(void)
{
}

static inline void port_unlock_from_isr(void)
{
}

static inline void port_wait_for_interrupt(void)
{
    TcContext_idle();
}

port_rtcnt_t port_rt_get_counter_value(void);

/* Starts the system tick with CH_CFG_ST_FREQUENCY. First call after chSysInit. */
void port_start_tick(void);

#endif
