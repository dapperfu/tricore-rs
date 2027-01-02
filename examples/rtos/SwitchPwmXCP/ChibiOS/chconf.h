/*
 * ChibiOS/RT for SwitchPwmXCP: with mutexes and events.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef CHCONF_H
#define CHCONF_H

#define _CHIBIOS_RT_CONF_
#define _CHIBIOS_RT_CONF_VER_8_0_

#define CH_CFG_USE_MUTEXES        TRUE
#define CH_CFG_USE_EVENTS         TRUE
#define CH_CFG_USE_EVENTS_TIMEOUT TRUE

#include "chconf_defaults.h"

#endif
