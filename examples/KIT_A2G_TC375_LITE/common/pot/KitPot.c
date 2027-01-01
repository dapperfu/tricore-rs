/*
 * Potentiometer of KIT_A2G_TC375_LITE: channel 0 of group 0 of the EVADC.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Requirements: None
 * Plans: 54@plans/20270101_134256_tc375-lite-kit-examples.md
 */
#include "KitPot.h"
#include "IfxEvadc_Adc.h"

/* The channel refers to its group at every read. */
static IfxEvadc_Adc_Group   group;
static IfxEvadc_Adc_Channel channel;

void KitPot_init(void)
{
    IfxEvadc_Adc               module;
    IfxEvadc_Adc_Config        moduleConfig;
    IfxEvadc_Adc_GroupConfig   groupConfig;
    IfxEvadc_Adc_ChannelConfig channelConfig;

    IfxEvadc_Adc_initModuleConfig(&moduleConfig, &MODULE_EVADC);
    IfxEvadc_Adc_initModule(&module, &moduleConfig);

    IfxEvadc_Adc_initGroupConfig(&groupConfig, &module);
    groupConfig.groupId                                  = IfxEvadc_GroupId_0;
    groupConfig.master                                   = IfxEvadc_GroupId_0;
    groupConfig.arbiter.requestSlotQueue0Enabled         = TRUE;
    groupConfig.queueRequest[0].triggerConfig.gatingMode = IfxEvadc_GatingMode_always;
    IfxEvadc_Adc_initGroup(&group, &groupConfig);

    IfxEvadc_Adc_initChannelConfig(&channelConfig, &group);
    channelConfig.channelId      = IfxEvadc_ChannelId_0;
    channelConfig.resultRegister = IfxEvadc_ChannelResult_0;
    IfxEvadc_Adc_initChannel(&channel, &channelConfig);

    /* With refill, the entry returns to the queue after each conversion. */
    IfxEvadc_Adc_addToQueue(&channel, IfxEvadc_RequestSource_queue0, IFXEVADC_QUEUE_REFILL);
    IfxEvadc_Adc_startQueue(&group, IfxEvadc_RequestSource_queue0);
}

uint32 KitPot_read(void)
{
    Ifx_EVADC_G_RES result;

    /* Reading clears the valid flag. The next conversion ends within a few microseconds. */
    do
    {
        result = IfxEvadc_Adc_getResult(&channel);
    } while (!result.B.VF);
    return result.B.RESULT;
}

uint32 KitPot_toMillivolts(uint32 value)
{
    return value * KIT_POT_MILLIVOLTS / KIT_POT_MAX;
}
