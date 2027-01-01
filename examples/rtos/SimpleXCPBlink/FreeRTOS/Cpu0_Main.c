/*
 * SimpleXCPBlink the way of FreeRTOS: tasks with loops. Each task waits for its next time, and the one with
 * the higher priority runs first.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 49@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "App.h"
#include "FreeRTOS.h"
#include "task.h"

/* In words of 4 bytes. */
#define BLINK_STACK 128
#define XCP_STACK   256

static StackType_t  blinkStack[BLINK_STACK], xcpStack[XCP_STACK];
static StaticTask_t blinkTask, xcpTask;

static void blink(void *parameters)
{
    TickType_t lastWake = xTaskGetTickCount();

    (void)parameters;
    while (1)
    {
        App_blink();
        vTaskDelayUntil(&lastWake, pdMS_TO_TICKS(APP_BLINK_MS));
    }
}

static void xcp(void *parameters)
{
    TickType_t lastWake = xTaskGetTickCount();

    (void)parameters;
    while (1)
    {
        App_poll();
        vTaskDelayUntil(&lastWake, pdMS_TO_TICKS(APP_POLL_MS));
    }
}

void core0_main(void)
{
    App_init();
    xTaskCreateStatic(blink, "blink", BLINK_STACK, NULL, tskIDLE_PRIORITY + 2, blinkStack, &blinkTask);
    xTaskCreateStatic(xcp, "xcp", XCP_STACK, NULL, tskIDLE_PRIORITY + 1, xcpStack, &xcpTask);
    vTaskStartScheduler();
}

void vApplicationIdleHook(void)
{
    TcContext_idle();
}

void vApplicationStackOverflowHook(TaskHandle_t task, char *name)
{
    (void)task;
    (void)name;
    configASSERT(pdFALSE);
}
