/*
 * FreeRTOS for SwitchPwmXCP: four tasks besides the idle task, and mutexes.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef FREERTOS_CONFIG_H
#define FREERTOS_CONFIG_H

#define configMAX_PRIORITIES 5
#define configUSE_MUTEXES    1

#include "FreeRTOSDefaults.h"

#endif
