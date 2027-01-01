# IO of the AURIX TC334 Lite Kit

All 108 pads that the `KIT_A2G_TC334_LITE` uses or leads to a connector. The chip is a TC334LP in TQFP144.

This file is made from the [board definition](../../definitions/boards/kit-a2g-tc334-lite.toml) by `make io-lists` in the root folder. **IO** in the window shows the same list with the state of each pad.

The last column has the signals of the chip at the pad. Those of GTM and CCU6 are left out: they are at most pads.

## LEDs

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| LED1 | P00.5 | 16 | green, on while low | EVADC.G9CH7, QSPI3.SLSO3 out, SENT.SPC4 out, CAN1.RXD11B in, SENT.SENT4B in |
| LED2 | P00.6 | 17 | green, on while low | EVADC.G9CH6, EVADC.EMUX10 out, SENT.SPC5 out, ASCLIN5.RXA in, SENT.SENT5B in |
| LED3 | ESR0 | | red, on while low |  |
| LED4 | 3V3 | | on with the supply of 3.3 V |  |
| LED5 | NC | | of the on-board debugger |  |
| LED6 | NC | | of the on-board debugger |  |

## Buttons and potentiometer

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| BUTTON1 | P00.7 | 18 | low while pressed | EVADC.G9CH5, ASCLIN5.TX out, EVADC.EMUX11 out, GPT120.T2INA in |
| RESET | PORST | | low while pressed |  |
| POT | AN0 | 51 | 10000 ohm, from 0 V to the reference | EVADC.G0CH0 |

## USB_UART (uart)

Virtual COM port of the on-board debugger.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| USB_UART.RXA | P14.1 | 119 | signal RXA of ASCLIN0 | ASCLIN0.TX out, ASCLIN0.RXA in, CAN0.RXD01B in, ERAY0.RXDA3 in, ERAY0.RXDB3 in, PMS.PINAWKP in, SCU.REQ3B in |
| USB_UART.TX | P14.0 | 118 | signal TX of ASCLIN0 | ASCLIN0.TX out, ERAY0.TXDA out, ERAY0.TXDB out, CAN0.TXD01 out, ASCLIN0.SCLK out |

## USB_UART_OPTION (uart)

Not fitted. Used when R44 and R45 are fitted instead of the ASCLIN0 connection.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| USB_UART_OPTION.RXA | P00.12 | 21 | signal RXA of ASCLIN4 | EVADC.G9CH0, ASCLIN3.CTSA in, ASCLIN4.RXA in |
| USB_UART_OPTION.TX | P00.9 | 20 | signal TX of ASCLIN4 | EVADC.G9CH3, QSPI3.SLSO7 out, ASCLIN3.RTS out, ASCLIN4.TX out, GPT120.T4EUDA in |

## CAN (can)

TLE9251V. STB is high by default (standby); drive it low for operation. 120 ohm termination is fitted.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| CAN.RXD00B | P20.7 | 101 | signal RXD00B of CAN0 | ASCLIN9.TX out, CAN1.TXD12 out, ASCLIN1.CTSA in, ASCLIN9.RXF in, CAN0.RXD00B in |
| CAN.TXD00 | P20.8 | 102 | signal TXD00 of CAN0 | ASCLIN1.SLSO out, QSPI0.SLSO0 out, QSPI1.SLSO0 out, CAN0.TXD00 out |
| CAN.STB | P20.9 | 103 | driven or read by software | QSPI0.SLSO1 out, QSPI1.SLSO1 out, ASCLIN1.RXC in, CAN0.RXD03E in, QSPI0.SLSIB in, SCU.REQ7A in |

## FLASH (spi)

Not fitted.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| FLASH.MRSTD | P22.1 | 75 | signal MRSTD of QSPI3 | QSPI3.MRST out, ASCLIN7.TX out, ASCLIN7.RXE in, QSPI3.MRSTD in |
| FLASH.MTSR | P22.0 | 74 | signal MTSR of QSPI3 | QSPI3.MTSR out, ASCLIN6.TX out, ASCLIN6.RXE in, QSPI3.MTSRD in |
| FLASH.SCLK | P22.3 | 77 | signal SCLK of QSPI3 | QSPI3.SCLK out, ASCLIN5.RXC in, QSPI3.SCLKD in |
| FLASH.SLSO12 | P22.2 | 76 | signal SLSO12 of QSPI3 | ASCLIN5.TX out, QSPI3.SLSO12 out |
| FLASH.INT | P11.10 | 137 | driven or read by software | QSPI0.SLSO3 out, QSPI1.SLSO3 out, ASCLIN1.RXE in, CAN0.RXD03D in, ERAY0.RXDB1 in, QSPI1.SLSIA in, SCU.REQ6D in |

## FRAM (spi)

Not fitted. P23.1 is no slave select output of QSPI3 on this device: software drives the chip select.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| FRAM.CS | P23.1 | 73 | driven or read by software | ASCLIN1.RTS out, CAN1.TXD10 out, SCU.EXTCLK0 out, ASCLIN6.SCLK out, ASCLIN6.RXF in |
| FRAM.MISO | P22.1 | 75 | driven or read by software | QSPI3.MRST out, ASCLIN7.TX out, ASCLIN7.RXE in, QSPI3.MRSTD in |
| FRAM.MOSI | P22.0 | 74 | driven or read by software | QSPI3.MTSR out, ASCLIN6.TX out, ASCLIN6.RXE in, QSPI3.MTSRD in |
| FRAM.SCK | P22.3 | 77 | driven or read by software | QSPI3.SCLK out, ASCLIN5.RXC in, QSPI3.SCLKD in |

## Connector X1

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| X1.1 | GND | | |  |
| X1.2 | 3V3 | | |  |
| X1.3 | P33.11 | 67 | | ASCLIN1.SCLK out, IOM.PIN11 in, IOM.PIN_11 in |
| X1.4 | P33.12 | 68 | | ASCLIN1.TX out, ASCLIN1.SCLK out, CAN0.RXD00D in, IOM.PIN12 in, IOM.PIN_12 in, PMS.PINBWKP in |
| X1.5 | NC | | |  |
| X1.6 | NC | | |  |
| X1.7 | P23.1 | 73 | | ASCLIN1.RTS out, CAN1.TXD10 out, SCU.EXTCLK0 out, ASCLIN6.SCLK out, ASCLIN6.RXF in |
| X1.8 | NC | | |  |
| X1.9 | NC | | |  |
| X1.10 | NC | | |  |
| X1.11 | NC | | |  |
| X1.12 | NC | | |  |
| X1.13 | P22.1 | 75 | | QSPI3.MRST out, ASCLIN7.TX out, ASCLIN7.RXE in, QSPI3.MRSTD in |
| X1.14 | P22.0 | 74 | | QSPI3.MTSR out, ASCLIN6.TX out, ASCLIN6.RXE in, QSPI3.MTSRD in |
| X1.15 | NC | | P22.4 |  |
| X1.16 | P22.2 | 76 | | ASCLIN5.TX out, QSPI3.SLSO12 out |
| X1.17 | P21.2 | 84 | | ASCLIN3.SLSO out, ASCLIN11.RXE in, SCU.EMGSTOPB in |
| X1.18 | P22.3 | 77 | | QSPI3.SCLK out, ASCLIN5.RXC in, QSPI3.SCLKD in |
| X1.19 | P21.4 | 86 | | ASCLIN11.SLSO out |
| X1.20 | P21.3 | 85 | | ASCLIN11.SCLK out |
| X1.21 | P20.11 | 105 | | QSPI0.SCLK out, QSPI0.SCLKA in |
| X1.22 | P21.5 | 87 | | ASCLIN3.SCLK out, ASCLIN11.TX out, ASCLIN11.RXF in |
| X1.23 | P20.0 | 93 | | CBS.TGO0 out, ASCLIN3.TX out, ASCLIN3.SCLK out, CAN0.RXD03C in, CBS.TGI0 in, GPT120.T6EUDA in, SCU.PAD_SYSCLK in, SCU.REQ6A in |
| X1.24 | P11.8 | 136 | | CAN1.RXD12D in |
| X1.25 | P20.3 | 95 | | ASCLIN3.TX out, QSPI0.SLSO9 out, QSPI2.SLSO9 out, CAN0.TXD03 out, ASCLIN3.RXC in, GPT120.T6INA in |
| X1.26 | ESR1 | | |  |
| X1.27 | ESR0 | | |  |
| X1.28 | P20.14 | 108 | | QSPI0.MTSR out, DMU.FDEST in, IOM.PIN15 in, IOM.PIN_15 in, QSPI0.MTSRA in |
| X1.29 | P15.5 | 114 | | ASCLIN1.TX out, QSPI2.MTSR out, ASCLIN1.RXB in, QSPI2.MTSRA in, SCU.REQ4D in |
| X1.30 | PORST | | |  |
| X1.31 | P15.4 | 113 | | ASCLIN1.TX out, QSPI2.MRST out, QSPI2.MRSTA in, SCU.REQ0A in |
| X1.32 | P11.12 | 139 | | ASCLIN1.TX out, ERAY0.TXDB out, CAN0.TXD03 out, SCU.EXTCLK1 out |
| X1.33 | P11.11 | 138 | | QSPI0.SLSO4 out, QSPI1.SLSO4 out, ERAY0.TXENB out |
| X1.34 | P11.10 | 137 | | QSPI0.SLSO3 out, QSPI1.SLSO3 out, ASCLIN1.RXE in, CAN0.RXD03D in, ERAY0.RXDB1 in, QSPI1.SLSIA in, SCU.REQ6D in |
| X1.35 | P11.9 | 135 | | QSPI1.MTSR out, ERAY0.RXDA1 in, QSPI1.MTSRB in |
| X1.36 | P11.6 | 134 | | ERAY0.TXENB out, QSPI1.SCLK out, ERAY0.TXENA out, QSPI1.SCLKB in |
| X1.37 | P11.3 | 133 | | QSPI1.MRST out, ERAY0.TXDA out, QSPI1.MRSTB in |
| X1.38 | P11.2 | 132 | | QSPI0.SLSO5 out, QSPI1.SLSO5 out |
| X1.39 | VDD_USB | | |  |
| X1.40 | GND | | |  |

## Connector X2

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| X2.1 | GND | | |  |
| X2.2 | VDD_USB | | |  |
| X2.3 | P00.0 | 11 | | ASCLIN3.SCLK out, ASCLIN3.TX out, CAN1.TXD10 out |
| X2.4 | P00.1 | 12 | | EVADC.G9CH11, ASCLIN3.TX out, SENT.SPC0 out, ASCLIN3.RXE in, CAN1.RXD10A in, SENT.SENT0B in |
| X2.5 | P00.2 | 13 | | EVADC.G9CH10, ASCLIN3.SCLK out, CAN0.TXD03 out, QSPI3.SLSO4 out, SENT.SENT1B in |
| X2.6 | P00.3 | 14 | | EVADC.G9CH9, ASCLIN3.SLSO out, SENT.SPC2 out, CAN0.RXD03A in, SENT.SENT2B in |
| X2.7 | P00.6 | 17 | | EVADC.G9CH6, EVADC.EMUX10 out, SENT.SPC5 out, ASCLIN5.RXA in, SENT.SENT5B in |
| X2.8 | P00.5 | 16 | | EVADC.G9CH7, QSPI3.SLSO3 out, SENT.SPC4 out, CAN1.RXD11B in, SENT.SENT4B in |
| X2.9 | P00.8 | 19 | | EVADC.G9CH4, QSPI3.SLSO6 out, ASCLIN10.TX out, EVADC.EMUX12 out, ASCLIN10.RXB in, GPT120.T2EUDA in |
| X2.10 | P00.7 | 18 | | EVADC.G9CH5, ASCLIN5.TX out, EVADC.EMUX11 out, GPT120.T2INA in |
| X2.11 | NC | | |  |
| X2.12 | P00.9 | 20 | | EVADC.G9CH3, QSPI3.SLSO7 out, ASCLIN3.RTS out, ASCLIN4.TX out, GPT120.T4EUDA in |
| X2.13 | P00.12 | 21 | | EVADC.G9CH0, ASCLIN3.CTSA in, ASCLIN4.RXA in |
| X2.14 | NC | | |  |
| X2.15 | VAREF | | |  |
| X2.16 | AN15 | 32 | | EVADC.G1CH7 |
| X2.17 | AN14 | 33 | | EVADC.G1CH6 |
| X2.18 | AN13 | 34 | | EVADC.G1CH5 |
| X2.19 | AN12 | 35 | | EVADC.G1CH4 |
| X2.20 | AN7 | 40 | | EVADC.G0CH7, EVADC.G8CH11 |
| X2.21 | AN6 | 45 | | EVADC.G0CH6, EVADC.G8CH10 |
| X2.22 | AN5 | 46 | | EVADC.G0CH5, EVADC.G8CH9 |
| X2.23 | AN4 | 47 | | EVADC.G0CH4, EVADC.G8CH8 |
| X2.24 | AN3 | 48 | | EVADC.G0CH3 |
| X2.25 | AN2 | 49 | | EVADC.G0CH2 |
| X2.26 | AN1 | 50 | | EVADC.G0CH1 |
| X2.27 | AN0 | 51 | | EVADC.G0CH0 |
| X2.28 | P33.0 | 56 | | ASCLIN5.TX out, IOM.PIN0 in, IOM.PIN_0 in |
| X2.29 | P33.1 | 57 | | ASCLIN3.SLSO out, QSPI2.SCLK out, EVADC.EMUX02 out, ASCLIN8.RXC in, IOM.PIN1 in, IOM.PIN_1 in |
| X2.30 | P33.2 | 58 | | ASCLIN3.SCLK out, QSPI2.SLSO10 out, EVADC.EMUX01 out, IOM.PIN2 in, IOM.PIN_2 in |
| X2.31 | P33.3 | 59 | | ASCLIN5.SCLK out, EVADC.EMUX00 out, IOM.PIN3 in, IOM.PIN_3 in |
| X2.32 | P33.4 | 60 | | ASCLIN2.RTS out, QSPI2.SLSO12 out, EVADC.EMUX12 out, CAN1.TXD13 out, ASCLIN5.RXB in, IOM.PIN4 in, IOM.PIN_4 in |
| X2.33 | P33.5 | 61 | | QSPI0.SLSO7 out, QSPI1.SLSO7 out, EVADC.EMUX11 out, ASCLIN5.SLSO out, ASCLIN2.CTSB in, CAN1.RXD13B in, GPT120.T4EUDB in, IOM.PIN5 in, IOM.PIN_5 in, SENT.SENT5C in |
| X2.34 | P33.6 | 62 | | ASCLIN2.SLSO out, QSPI2.SLSO11 out, EVADC.EMUX10 out, ASCLIN8.RXD in, GPT120.T2EUDB in, IOM.PIN6 in, IOM.PIN_6 in, SENT.SENT4C in |
| X2.35 | P33.7 | 63 | | ASCLIN2.SCLK out, ASCLIN8.TX out, CAN0.RXD00E in, GPT120.T2INB in, IOM.PIN7 in, IOM.PIN_7 in, SCU.REQ4A in |
| X2.36 | P33.8 | 64 | | SMU.FSP0 out, ASCLIN2.TX out, CAN0.TXD00 out, ASCLIN2.RXE in, IOM.PIN8 in, IOM.PIN_8 in, SCU.EMGSTOPA in, SMU.FSP_STS0 in |
| X2.37 | P33.9 | 65 | | ASCLIN2.TX out, ASCLIN2.SCLK out, CAN0.TXD01 out, ASCLIN0.TX out, IOM.PIN9 in, IOM.PIN_9 in, QSPI3.HSICINA in |
| X2.38 | P33.10 | 66 | | SMU.FSP1 out, QSPI1.SLSO6 out, ASCLIN1.SLSO out, ASCLIN0.RXD in, CAN0.RXD01D in, IOM.PIN10 in, IOM.PIN_10 in, QSPI3.HSICINB in, SMU.FSP_STS1 in |
| X2.39 | 3V3 | | |  |
| X2.40 | GND | | |  |

## Connector X301

Arduino analog inputs.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| X301.1 | P40.9 | 24 | A0 | EVADC.G8CH7, SENT.SENT3A in |
| X301.2 | P40.8 | 25 | A1 | EVADC.G8CH6, SENT.SENT2A in |
| X301.3 | P40.7 | 26 | A2 | EVADC.G8CH5, SENT.SENT1A in |
| X301.4 | P40.6 | 27 | A3 | EVADC.G8CH4, SENT.SENT0A in |
| X301.5 | P40.5 | 30 | A4 | EVADC.G8CH1, SENT.SENT5A in |
| X301.6 | P40.4 | 31 | A5 | EVADC.G8CH0, SENT.SENT4A in |

## Connector X302

Arduino power.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| X302.1 | NC | | |  |
| X302.2 | IOREF | | |  |
| X302.3 | PORST | | RESET |  |
| X302.4 | 3V3 | | |  |
| X302.5 | 5V | | |  |
| X302.6 | GND | | |  |
| X302.7 | GND | | |  |
| X302.8 | VIN | | |  |

## Connector X303

Arduino digital, upper half. The device has no I2C module: software drives SDA and SCL.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| X303.1 | P02.6 | 7 | D8 | QSPI3.MTSR out, EVADC.EMUX00 out, GPT120.T3INA in, QSPI3.MTSRA in, SENT.SENT2C in |
| X303.2 | P02.7 | 8 | D9 | QSPI3.SCLK out, EVADC.EMUX01 out, SENT.SPC1 out, GPT120.T3EUDA in, QSPI3.SCLKA in, SENT.SENT1C in |
| X303.3 | P10.5 | 143 | D10 | ASCLIN2.TX out, QSPI3.SLSO8 out, QSPI1.SLSO9 out, GPT120.T6OUT out, ASCLIN2.SLSO out, PMS.HWCFG4IN in |
| X303.4 | P10.3 | 142 | D11 | QSPI1.MTSR out, CAN0.TXD02 out, GPT120.T5INB in, QSPI1.MTSRA in, SCU.REQ3A in |
| X303.5 | P10.1 | 140 | D12 | QSPI1.MTSR out, QSPI1.MRST out, GPT120.T5EUDB in, QSPI1.MRSTA in |
| X303.6 | P10.2 | 141 | D13 | QSPI1.SCLK out, CAN0.RXD02E in, GPT120.T6INB in, QSPI1.SCLKA in, SCU.REQ2A in |
| X303.7 | GND | | |  |
| X303.8 | AREF | | |  |
| X303.9 | P13.2 | 130 | SDA | ASCLIN10.SCLK out, GPT120.CAPINA in |
| X303.10 | P13.1 | 129 | SCL | ASCLIN10.RXD in, CAN1.RXD10D in |

## Connector X304

Arduino digital, lower half.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| X304.1 | P15.3 | 112 | D0 | ASCLIN0.TX out, QSPI2.SCLK out, ASCLIN0.RXB in, CAN0.RXD01A in, QSPI2.HSICINB in, QSPI2.SCLKA in |
| X304.2 | P15.2 | 111 | D1 | ASCLIN0.TX out, QSPI2.SLSO0 out, CAN0.TXD01 out, ASCLIN0.SCLK out, QSPI2.HSICINA in, QSPI2.MRSTE in, QSPI2.SLSIA in |
| X304.3 | P02.0 | 1 | D2 | ASCLIN2.TX out, QSPI3.SLSO1 out, CAN0.TXD00 out, ERAY0.TXDA out, ASCLIN2.RXG in, SCU.REQ3C in |
| X304.4 | P02.1 | 2 | D3 | QSPI3.SLSO2 out, ASCLIN2.RXB in, CAN0.RXD00A in, ERAY0.RXDA2 in, SCU.REQ2B in |
| X304.5 | P02.2 | 3 | D4 | ASCLIN1.TX out, QSPI3.SLSO3 out, CAN0.TXD02 out, ERAY0.TXDB out |
| X304.6 | P02.3 | 4 | D5 | ASCLIN2.SLSO out, QSPI3.SLSO4 out, ASCLIN1.RXG in, CAN0.RXD02B in, ERAY0.RXDB2 in |
| X304.7 | P02.5 | 6 | D6 | CAN1.TXD11 out, QSPI3.MRST out, ERAY0.TXENB out, QSPI3.MRSTA in, SENT.SENT3C in |
| X304.8 | P02.4 | 5 | D7 | ASCLIN2.SCLK out, QSPI3.SLSO0 out, ERAY0.TXENA out, CAN1.RXD11A in, QSPI3.SLSIA in |

## Connector S2G1

Shield2Go 1.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| S2G1.1 | 5V | | |  |
| S2G1.2 | AN8 | 39 | AN1 | EVADC.G1CH0, EVADC.G8CH12 |
| S2G1.3 | AN9 | 38 | AN2 | EVADC.G1CH1, EVADC.G8CH13 |
| S2G1.4 | P13.2 | 130 | SDA | ASCLIN10.SCLK out, GPT120.CAPINA in |
| S2G1.5 | P13.1 | 129 | SCL | ASCLIN10.RXD in, CAN1.RXD10D in |
| S2G1.6 | GND | | |  |
| S2G1.7 | 3V3 | | |  |
| S2G1.8 | P00.4 | 15 | INT | EVADC.G9CH8, CAN1.TXD11 out, SENT.SPC3 out, ASCLIN10.RXA in, SCU.REQ2C in, SENT.SENT3B in |
| S2G1.9 | P11.2 | 132 | PWM | QSPI0.SLSO5 out, QSPI1.SLSO5 out |
| S2G1.10 | P33.8 | 64 | RX | SMU.FSP0 out, ASCLIN2.TX out, CAN0.TXD00 out, ASCLIN2.RXE in, IOM.PIN8 in, IOM.PIN_8 in, SCU.EMGSTOPA in, SMU.FSP_STS0 in |
| S2G1.11 | P33.9 | 65 | TX | ASCLIN2.TX out, ASCLIN2.SCLK out, CAN0.TXD01 out, ASCLIN0.TX out, IOM.PIN9 in, IOM.PIN_9 in, QSPI3.HSICINA in |
| S2G1.12 | P21.2 | 84 | RST | ASCLIN3.SLSO out, ASCLIN11.RXE in, SCU.EMGSTOPB in |
| S2G1.13 | P34.1 | 54 | GPIO1 | ASCLIN4.TX out, CAN0.TXD00 out |
| S2G1.14 | P20.13 | 107 | CS | QSPI0.SLSO2 out, QSPI1.SLSO2 out, QSPI0.SCLK out, IOM.PIN14 in, IOM.PIN_14 in, QSPI0.SLSIA in |
| S2G1.15 | P20.11 | 105 | SCLK | QSPI0.SCLK out, QSPI0.SCLKA in |
| S2G1.16 | P20.14 | 108 | MOSI | QSPI0.MTSR out, DMU.FDEST in, IOM.PIN15 in, IOM.PIN_15 in, QSPI0.MTSRA in |
| S2G1.17 | P20.12 | 106 | MISO | QSPI0.MRST out, QSPI0.MTSR out, IOM.PIN13 in, IOM.PIN_13 in, QSPI0.MRSTA in |

## Connector S2G2

Shield2Go 2.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| S2G2.1 | 5V | | |  |
| S2G2.2 | AN10 | 37 | AN1 | EVADC.G1CH2, EVADC.G8CH14 |
| S2G2.3 | AN11 | 36 | AN2 | EVADC.G1CH3, EVADC.G8CH15 |
| S2G2.4 | P13.2 | 130 | SDA | ASCLIN10.SCLK out, GPT120.CAPINA in |
| S2G2.5 | P13.1 | 129 | SCL | ASCLIN10.RXD in, CAN1.RXD10D in |
| S2G2.6 | GND | | |  |
| S2G2.7 | 3V3 | | |  |
| S2G2.8 | P15.5 | 114 | INT | ASCLIN1.TX out, QSPI2.MTSR out, ASCLIN1.RXB in, QSPI2.MTSRA in, SCU.REQ4D in |
| S2G2.9 | P11.3 | 133 | PWM | QSPI1.MRST out, ERAY0.TXDA out, QSPI1.MRSTB in |
| S2G2.10 | P20.3 | 95 | RX | ASCLIN3.TX out, QSPI0.SLSO9 out, QSPI2.SLSO9 out, CAN0.TXD03 out, ASCLIN3.RXC in, GPT120.T6INA in |
| S2G2.11 | P20.0 | 93 | TX | CBS.TGO0 out, ASCLIN3.TX out, ASCLIN3.SCLK out, CAN0.RXD03C in, CBS.TGI0 in, GPT120.T6EUDA in, SCU.PAD_SYSCLK in, SCU.REQ6A in |
| S2G2.12 | P21.3 | 85 | RST | ASCLIN11.SCLK out |
| S2G2.13 | P34.2 | 55 | GPIO1 | ASCLIN4.RXB in, CAN0.RXD00G in |
| S2G2.14 | P20.10 | 104 | CS | ASCLIN1.TX out, QSPI0.SLSO6 out, QSPI2.SLSO7 out, CAN0.TXD03 out, ASCLIN1.SCLK out |
| S2G2.15 | P20.11 | 105 | SCLK | QSPI0.SCLK out, QSPI0.SCLKA in |
| S2G2.16 | P20.14 | 108 | MOSI | QSPI0.MTSR out, DMU.FDEST in, IOM.PIN15 in, IOM.PIN_15 in, QSPI0.MTSRA in |
| S2G2.17 | P20.12 | 106 | MISO | QSPI0.MRST out, QSPI0.MTSR out, IOM.PIN13 in, IOM.PIN_13 in, QSPI0.MRSTA in |

## Connector MIKROBUS

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| MIKROBUS.1 | AN34 | 29 | AN | EVADC.G8CH2 |
| MIKROBUS.2 | P10.6 | 144 | RST | ASCLIN2.SCLK out, QSPI3.MTSR out, GPT120.T3OUT out, QSPI1.MRST out, ASCLIN2.RXD in, PMS.HWCFG5IN in, QSPI3.MTSRB in |
| MIKROBUS.3 | P20.6 | 100 | CS | ASCLIN1.RTS out, QSPI0.SLSO8 out, QSPI2.SLSO8 out, ASCLIN9.RXE in, CAN1.RXD12A in |
| MIKROBUS.4 | P15.8 | 117 | SCK | QSPI2.SCLK out, ASCLIN3.SCLK out, QSPI2.SCLKB in, SCU.REQ5A in |
| MIKROBUS.5 | P15.7 | 116 | MISO | ASCLIN3.TX out, QSPI2.MRST out, ASCLIN3.RXA in, QSPI2.MRSTB in |
| MIKROBUS.6 | P15.6 | 115 | MOSI | ASCLIN3.TX out, QSPI2.MTSR out, QSPI2.SCLK out, ASCLIN3.SCLK out, QSPI2.MTSRB in |
| MIKROBUS.7 | 3V3 | | |  |
| MIKROBUS.8 | GND | | |  |
| MIKROBUS.9 | GND | | |  |
| MIKROBUS.10 | 5V | | |  |
| MIKROBUS.11 | P13.2 | 130 | SDA | ASCLIN10.SCLK out, GPT120.CAPINA in |
| MIKROBUS.12 | P13.1 | 129 | SCL | ASCLIN10.RXD in, CAN1.RXD10D in |
| MIKROBUS.13 | P15.0 | 109 | TX | ASCLIN1.TX out, QSPI0.SLSO13 out, CAN0.TXD02 out, ASCLIN1.SCLK out |
| MIKROBUS.14 | P15.1 | 110 | RX | ASCLIN1.TX out, QSPI2.SLSO5 out, ASCLIN1.RXA in, CAN0.RXD02A in, QSPI2.SLSIB in, SCU.REQ7C in |
| MIKROBUS.15 | P15.4 | 113 | INT | ASCLIN1.TX out, QSPI2.MRST out, QSPI2.MRSTA in, SCU.REQ0A in |
| MIKROBUS.16 | P02.8 | 9 | PWM | QSPI3.SLSO5 out, ASCLIN8.SCLK out, EVADC.EMUX02 out, GPT120.T4INA in, SENT.SENT0C in |

## Connector CAN

CAN bus.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| CAN.1 | CANH | | |  |
| CAN.2 | CANL | | |  |

## Connector DAP

Debugger, 10 pins. The debug port of the device has no model.

| Part | Net | Pin | About | Signals |
|---|---|---|---|---|
| DAP.1 | 3V3 | | VREF |  |
| DAP.2 | TMS | | DAP1 |  |
| DAP.3 | GND | | |  |
| DAP.4 | TCK | | DAP0 |  |
| DAP.5 | GND | | |  |
| DAP.6 | P21.7 | 90 | DAP2 | CBS.TGO3 out, OCDS.DAP2 out, OCDS.TDO out, ASCLIN3.TX out, ASCLIN3.SCLK out, GPT120.T6OUT out, CBS.TGI3 in, GPT120.T5INA in, OCDS.DAP2 in |
| DAP.7 | GND | | KEY |  |
| DAP.8 | TRST | | DAP3 |  |
| DAP.9 | GND | | |  |
| DAP.10 | PORST | | RESET |  |
