# Register addresses of the TC375, from the TC37x register headers of the iLLD
# (Infra/Sfr/TC37x/Ifx*_reg.h). Only what the firmware uses.

# SCU: clock and watchdogs (IfxScu_reg.h)
    .equ SCU_OSCCON,     0xF0036010
    .equ SCU_SYSPLLSTAT, 0xF0036014
    .equ SCU_SYSPLLCON0, 0xF0036018
    .equ SCU_SYSPLLCON1, 0xF003601C
    .equ SCU_PERPLLSTAT, 0xF0036024
    .equ SCU_PERPLLCON0, 0xF0036028
    .equ SCU_PERPLLCON1, 0xF003602C
    .equ SCU_CCUCON0,    0xF0036030
    .equ SCU_CCUCON1,    0xF0036034
    .equ SCU_CCUCON2,    0xF0036040
    .equ SCU_CCUCON5,    0xF003604C
    .equ SCU_CCUCON6,    0xF0036080
    .equ SCU_CCUCON7,    0xF0036084
    .equ SCU_CCUCON8,    0xF0036088
# CON0; CON1 is the next word.
    .equ SCU_WDTCPU0,    0xF003624C
    .equ SCU_WDTCPU1,    0xF0036258
    .equ SCU_WDTCPU2,    0xF0036264
    .equ SCU_WDTS,       0xF00362A8

# SMU: PLL lock alarms (IfxSmu_reg.h)
    .equ SMU_CMD,        0xF0036820
    .equ SMU_KEYS,       0xF0036834
    .equ SMU_AG8CF0,     0xF0036960
    .equ SMU_AG8,        0xF00369E0

# Ports: base addresses and offsets (IfxPort_reg.h)
    .equ P00,            0xF003A000
    .equ P02,            0xF003A200
    .equ P14,            0xF003AE00
    .equ P20,            0xF003B400
    .equ OMR,            0x04
    .equ IOCR0,          0x10
    .equ IN,             0x24
# IOCR.PCx shifted to its byte (IfxPort_Mode)
    .equ PC_INPUT,       0x00
    .equ PC_PULL_UP,     0x10
    .equ PC_PUSH_PULL,   0x80
    .equ PC_OPEN_DRAIN,  0xC0
    .equ PC_ALT1,        0x08
    .equ PC_ALT2,        0x10
    .equ PC_ALT5,        0x28

# System timers (IfxStm_reg.h). Instances are 0x100 apart.
    .equ STM0,           0xF0001000
    .equ STM1,           0xF0001100
    .equ STM2,           0xF0001200
    .equ STM_TIM0,       0x10
    .equ STM_CMP0,       0x30
    .equ STM_CMCON,      0x38
    .equ STM_ICR,        0x3C
    .equ STM_ISCR,       0x40
    .equ SRC_STM0SR0,    0xF0038300

# CPU registers seen from another core (IfxCpu_reg.h)
    .equ CPU1_CSFR,      0xF8830000
    .equ CPU2_CSFR,      0xF8850000
    .equ CPU_SYSCON,     0xFE14
    .equ CPU_PC,         0xFE08

# Board: LEDs light and the button reads 0 when the pin is low
# (KIT_A2G_TC375_LITE user manual, pin mapping)
    .equ LED1_PIN,       5
    .equ LED2_PIN,       6
    .equ BUTTON_PIN,     7
    .equ XTAL_KHZ,       20000
    .equ BACKUP_KHZ,     100000
