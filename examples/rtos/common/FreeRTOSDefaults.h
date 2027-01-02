/*
 * Settings of FreeRTOS for all examples: only static memory. FreeRTOSConfig.h of an example sets what differs,
 * and then includes this file.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef FREERTOS_DEFAULTS_H
#define FREERTOS_DEFAULTS_H

#define configTICK_RATE_HZ               1000
#define configTICK_TYPE_WIDTH_IN_BITS    TICK_TYPE_WIDTH_32_BITS
#define configUSE_PREEMPTION             1
#ifndef configMAX_PRIORITIES
#define configMAX_PRIORITIES             4
#endif
#define configMINIMAL_STACK_SIZE         128 /* words */
#define configMAX_TASK_NAME_LEN          8

#define configSUPPORT_STATIC_ALLOCATION      1
#define configSUPPORT_DYNAMIC_ALLOCATION     0
#define configKERNEL_PROVIDED_STATIC_MEMORY  1

#define configUSE_IDLE_HOOK              1
#define configUSE_TICK_HOOK              0
#define configCHECK_FOR_STACK_OVERFLOW   2
#define configUSE_TIMERS                 0
#ifndef configUSE_MUTEXES
#define configUSE_MUTEXES                0
#endif

#define INCLUDE_xTaskDelayUntil          1

/* Stops here, where a debugger sees it. */
#define configASSERT(condition)                 \
    do                                          \
    {                                           \
        if (!(condition))                       \
        {                                       \
            __asm__ volatile("disable\ndebug"); \
            while (1)                           \
            {                                   \
            }                                   \
        }                                       \
    } while (0)

#endif
