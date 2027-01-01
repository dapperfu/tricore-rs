/*
 * FreeRTOS on the AURIX TC3xx, with GCC and iLLD.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: The part of FreeRTOS that depends on the CPU.
 * Rationale: The port for the TC1782 in the kernel needs another compiler, timer and interrupt registers.
 * It also puts the link to the context areas in the place of the stack pointer, which the kernel now rejects.
 * Here the link is in the top word of the stack, and pxTopOfStack always points there.
 * Requirements: None
 * Plans: 44@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "FreeRTOS.h"
#include "task.h"
#include "TcEntry.h"
#include "TcTick.h"

/* A task starts with its pxTopOfStack. */
typedef struct
{
    TcContext *link;
} Task;

extern Task *volatile pxCurrentTCB;

volatile BaseType_t xPortYieldPending;

StackType_t *pxPortInitialiseStack(StackType_t *pxTopOfStack, TaskFunction_t pxCode, void *pvParameters)
{
    /* The stack grows down from here, so the task does not overwrite this word. */
    *pxTopOfStack = TcContext_create(pxTopOfStack, (void *)pxCode, pvParameters, NULL);
    return pxTopOfStack;
}

void vPortCleanUpTCB(void *pxTCB)
{
    TcContext_free(*((Task *)pxTCB)->link);
}

static TcContext prvSwitch(TcContext stopped)
{
    *pxCurrentTCB->link = stopped;
    vTaskSwitchContext();
    return *pxCurrentTCB->link;
}

TcContext TcSystemCall_execute(TcContext caller, uint32_t number)
{
    switch (number)
    {
        case portSYSCALL_YIELD:
            return prvSwitch(caller);
        case portSYSCALL_START:
            /* main never goes on. */
            TcContext_free(caller);
            return *pxCurrentTCB->link;
        default:
            configASSERT(pdFALSE);
            return caller;
    }
}

TcContext xPortLeaveInterrupt(TcContext stopped)
{
    if (xPortYieldPending == pdFALSE)
    {
        return stopped;
    }
    xPortYieldPending = pdFALSE;
    return prvSwitch(stopped);
}

portINTERRUPT(prvTickISR, TC_TICK_PRIORITY)
{
    TcTick_acknowledge();
    portYIELD_FROM_ISR(xTaskIncrementTick());
}

BaseType_t xPortStartScheduler(void)
{
    /* Interrupts are off until the first task runs. */
    TcSystemCall_install();
    TcTick_start(configTICK_RATE_HZ);
    TcSystemCall(portSYSCALL_START);
    return pdFALSE;
}

void vPortEndScheduler(void)
{
    /* There is nothing to return to. */
    configASSERT(pdFALSE);
}
