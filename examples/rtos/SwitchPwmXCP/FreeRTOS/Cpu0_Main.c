/*
 * SwitchPwmXCP the way of FreeRTOS: a notification wakes the task of the LEDs at once when the button is
 * pressed, and a mutex protects CAN.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 62@plans/20270101_190157_rtos-switch-pwm-xcp.md
 */
#include "App.h"
#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

/* In words of 4 bytes. */
#define STACK 256

typedef struct
{
    StackType_t  stack[STACK];
    StaticTask_t task;
} Memory;

static Memory            buttonMemory, lightsMemory, inputsMemory, xcpMemory;
static TaskHandle_t      lightsTask;
static StaticSemaphore_t canMemory;
static SemaphoreHandle_t can;

void App_lockCan(void)
{
    xSemaphoreTake(can, portMAX_DELAY);
}

void App_unlockCan(void)
{
    xSemaphoreGive(can);
}

static void button(void *parameters)
{
    TickType_t lastWake = xTaskGetTickCount();

    (void)parameters;
    while (1)
    {
        if (App_wasPressed())
        {
            xTaskNotifyGive(lightsTask);
        }
        vTaskDelayUntil(&lastWake, pdMS_TO_TICKS(APP_BUTTON_MS));
    }
}

static void lights(void *parameters)
{
    (void)parameters;
    while (1)
    {
        App_updateLights();
        /* The number of presses, or 0 after the time. */
        if (ulTaskNotifyTake(pdFALSE, pdMS_TO_TICKS(APP_LIGHTS_MS)) > 0)
        {
            App_toggleLed();
        }
    }
}

static void inputs(void *parameters)
{
    TickType_t lastWake = xTaskGetTickCount();

    (void)parameters;
    while (1)
    {
        App_sendInputs();
        vTaskDelayUntil(&lastWake, pdMS_TO_TICKS(APP_INPUTS_MS));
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

static TaskHandle_t start(TaskFunction_t function, const char *name, UBaseType_t priority, Memory *memory)
{
    return xTaskCreateStatic(function, name, STACK, NULL, tskIDLE_PRIORITY + priority, memory->stack, &memory->task);
}

void core0_main(void)
{
    App_init();
    can        = xSemaphoreCreateMutexStatic(&canMemory);
    lightsTask = start(lights, "lights", 3, &lightsMemory);
    start(button, "button", 4, &buttonMemory);
    start(inputs, "inputs", 2, &inputsMemory);
    start(xcp, "xcp", 1, &xcpMemory);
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
