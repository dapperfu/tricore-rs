/*
 * FreeRTOS on the AURIX TC3xx, with GCC and iLLD.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef PORTMACRO_H
#define PORTMACRO_H

#include <stdint.h>
#include "TcEntry.h"

/* Method 1 compares pxTopOfStack, which is not the stack pointer here, see port.c. */
#if configCHECK_FOR_STACK_OVERFLOW == 1
#error "Use configCHECK_FOR_STACK_OVERFLOW 2, which checks the end of the stack"
#endif

typedef uint32_t      StackType_t;
typedef long          BaseType_t;
typedef unsigned long UBaseType_t;

#if configTICK_TYPE_WIDTH_IN_BITS != TICK_TYPE_WIDTH_32_BITS
#error "This port has a tick of 32 bits"
#endif
typedef uint32_t TickType_t;
#define portMAX_DELAY              ((TickType_t)0xFFFFFFFFu)
#define portTICK_TYPE_IS_ATOMIC    1
#define portTICK_PERIOD_MS         ((TickType_t)1000 / configTICK_RATE_HZ)

#define portSTACK_GROWTH           (-1)
#define portBYTE_ALIGNMENT         8
#define portNOP()                  __asm__ volatile("nop")
#define portMEMORY_BARRIER()       __asm__ volatile("" ::: "memory")

/* Critical sections turn all interrupts off. Each task has its own count. */
#define portCRITICAL_NESTING_IN_TCB 1
extern void vTaskEnterCritical(void);
extern void vTaskExitCritical(void);
#define portENTER_CRITICAL()       vTaskEnterCritical()
#define portEXIT_CRITICAL()        vTaskExitCritical()
#define portDISABLE_INTERRUPTS()   __asm__ volatile("disable" ::: "memory")
#define portENABLE_INTERRUPTS()    __asm__ volatile("enable" ::: "memory")

/* Numbers of the system calls. */
#define portSYSCALL_YIELD 0
#define portSYSCALL_START 1
#define portYIELD()                TcSystemCall(portSYSCALL_YIELD)

/* An interrupt that uses the ...FromISR functions. Interrupts do not nest.
 *
 *     portINTERRUPT(vButtonISR, 10)
 *     {
 *         BaseType_t xWoken = pdFALSE;
 *         xSemaphoreGiveFromISR(xButton, &xWoken);
 *         portYIELD_FROM_ISR(xWoken);
 *     }
 */
#define portINTERRUPT(isr, priority)                    \
    static void isr(void);                              \
    __attribute__((used)) TcContext isr##_entry(TcContext stopped) \
    {                                                   \
        isr();                                          \
        return xPortLeaveInterrupt(stopped);            \
    }                                                   \
    TC_ENTRY(isr##_entry, priority, TcEntry_dispatch);  \
    static void isr(void)

extern volatile BaseType_t xPortYieldPending;
TcContext                  xPortLeaveInterrupt(TcContext stopped);
#define portYIELD_FROM_ISR(woken)     do { if ((woken) != 0) { xPortYieldPending = 1; } } while (0)
#define portEND_SWITCHING_ISR(woken)  portYIELD_FROM_ISR(woken)

/* A deleted task gives its context areas back. */
void vPortCleanUpTCB(void *pxTCB);
#define portCLEAN_UP_TCB(pxTCB) vPortCleanUpTCB(pxTCB)

#define portTASK_FUNCTION_PROTO(function, parameters) void function(void *parameters)
#define portTASK_FUNCTION(function, parameters)       void function(void *parameters)

#endif
