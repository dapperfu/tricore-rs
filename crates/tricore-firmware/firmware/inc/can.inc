# CAN0 node 0 sends one frame (identifier 0x777, 8 bytes, 500 kbit/s) and node 1 receives it
# in receive buffer 0. LED1 lights when identifier and data arrived unchanged.
# Sequence of MCMCAN_1_KIT_TC375_LK and IfxCan_Can_initNode. With CAN_PADS the nodes are on
# pins, otherwise on the bus inside the module.
    .include "start.inc"
    .include "clock.inc"

    .equ CAN_RAM,     0xF0200000
    .equ CAN_CLC,     0xF0208000
    .equ CAN_MCR,     0xF0208030
    .equ NODE0,       0xF0208100
    .equ NODE1,       0xF0208500
    .equ NPCR,        0x40
    .equ CCCR,        0x118
    .equ NBTP,        0x11C
    .equ CAN_IR,      0x150
    .equ GFC,         0x180
    .equ SIDFC,       0x184
    .equ NDAT1,       0x198
    .equ RX_BC,       0x1AC
    .equ RX_ESC,      0x1BC
    .equ TX_BC,       0x1C0
    .equ TX_ESC,      0x1C8
    .equ TX_BAR,      0x1D0
    .equ TX_BTO,      0x1D8

# Message RAM: byte offsets
    .equ FILTER,      0x000
    .equ RX_BUFFER,   0x300
    .equ TX_BUFFER,   0x440

    .equ FRAME_ID,    0x777
    .equ DATA_LOW,    0xC0CAC01A
    .equ DATA_HIGH,   0xBA5EBA11
# 80 MHz / 8 / (1 + 15 + 4) = 500 kbit/s, sampled at 80 %, resynchronization by up to 4
    .equ BIT_TIMING,  (3<<25)|(7<<16)|(14<<8)|3

# a4 = node, d4 = bit number in CCCR, d5 = value. Sets it and waits until it reads back.
can_cccr:
    lea     %a15, [%a4]CCCR
    ld.w    %d0, [%a15]0
    mov     %d1, 1
    sh      %d1, %d1, %d4
    andn    %d0, %d0, %d1
    sh      %d1, %d5, %d4
    or      %d0, %d0, %d1
    st.w    [%a15]0, %d0
1:  ld.w    %d0, [%a15]0
    xor     %d0, %d0, %d1
    extr.u  %d0, %d0, %d4, 1
    jne     %d0, 0, 1b
    ret

# a4 = node. INIT, then CCE, then what both nodes have in common. d6 = NPCR.
can_open:
    mov     %d4, 0
    mov     %d5, 1
    call    can_cccr
    mov     %d4, 1
    mov     %d5, 1
    call    can_cccr
    ldi     d0, BIT_TIMING
    st.w    [%a4]NBTP, %d0
    st.w    [%a4]NPCR, %d6
    ret

# a4 = node. Leaves CCE, then INIT: the node joins the bus after 11 recessive bits.
can_close:
    mov     %d4, 1
    mov     %d5, 0
    call    can_cccr
    mov     %d4, 0
    mov     %d5, 0
    call    can_cccr
    ret

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    call    clock_init
    endinit_off SCU_WDTCPU0
    reg_write CAN_CLC, 0
    ld.w    %d15, [%a15]0
    endinit_on SCU_WDTCPU0
    wait_bit CAN_CLC, 1, 0                      # DISS
# Clocks of nodes 0 and 1: MCR takes them while CCCE and CI are set.
    reg_modify CAN_MCR, 0, 0xC0000000
    reg_modify CAN_MCR, 0, 0x0000000F
    reg_modify CAN_MCR, 0xC0000000, 0

    .ifdef CAN_PADS
# TXD00 P20.8 and TXD01 P14.0 as alternate output 5, RXD00B P20.7 and RXD01B P14.1.
    pin_low P20, 6                              # transceiver out of standby
    pin_mode P20, 6, PC_PUSH_PULL
    pin_mode P20, 8, (PC_PUSH_PULL+PC_ALT5)
    pin_mode P14, 0, (PC_PUSH_PULL+PC_ALT5)
    pin_mode P20, 7, PC_PULL_UP
    pin_mode P14, 1, PC_PULL_UP
    mov     %d6, 1                              # RXSEL = B
    .else
    ldi     d6, 0x100                           # LBM: the bus inside the module
    .endif

    la      a12, NODE0
    la      a13, NODE1
    la      a14, CAN_RAM
    mov.aa  %a4, %a12
    call    can_open
    ldi     d0, ((1<<16)|TX_BUFFER)             # one dedicated transmit buffer
    st.w    [%a12]TX_BC, %d0
    mov     %d0, 0
    st.w    [%a12]TX_ESC, %d0                   # 8 byte elements
    mov.aa  %a4, %a13
    call    can_open
    ldi     d0, ((1<<16)|FILTER)                # one standard filter
    st.w    [%a13]SIDFC, %d0
    ldi     d0, 0x2A                            # reject what no filter takes
    st.w    [%a13]GFC, %d0
    ldi     d0, RX_BUFFER
    st.w    [%a13]RX_BC, %d0
    mov     %d0, 0
    st.w    [%a13]RX_ESC, %d0
    ldi     d0, ((7<<27)|(FRAME_ID<<16))        # identifier into receive buffer 0
    st.w    [%a14]FILTER, %d0
    mov.aa  %a4, %a13
    call    can_close
    mov.aa  %a4, %a12
    call    can_close

    lea     %a15, [%a14]TX_BUFFER
    ldi     d0, (FRAME_ID<<18)
    st.w    [%a15]0, %d0
    ldi     d0, (8<<16)
    st.w    [%a15]4, %d0
    ldi     d0, DATA_LOW
    st.w    [%a15]8, %d0
    ldi     d0, DATA_HIGH
    st.w    [%a15]12, %d0
    mov     %d0, 1
    st.w    [%a12]TX_BAR, %d0

1:  ld.w    %d0, [%a13]NDAT1                    # new data in receive buffer 0
    jz.t    %d0, 0, 1b
    lea     %a15, [%a14]RX_BUFFER
    la      a4, can_rx_id
    ld.w    %d8, [%a15]0
    extr.u  %d8, %d8, 18, 11
    st.w    [%a4]0, %d8
    ld.w    %d9, [%a15]4
    extr.u  %d9, %d9, 16, 4
    st.w    [%a4]4, %d9
    ld.w    %d10, [%a15]8
    st.w    [%a4]8, %d10
    ld.w    %d11, [%a15]12
    st.w    [%a4]12, %d11
    mov     %d0, 1
    st.w    [%a13]NDAT1, %d0                    # buffer free again
2:  ld.w    %d0, [%a12]TX_BTO                   # the sender saw the acknowledge
    jz.t    %d0, 0, 2b
    ldi     d0, FRAME_ID
    jne     %d8, %d0, stop
    mov     %d0, 8
    jne     %d9, %d0, stop
    ldi     d0, DATA_LOW
    jne     %d10, %d0, stop
    ldi     d0, DATA_HIGH
    jne     %d11, %d0, stop
    mov     %d0, 1
    st.w    [%a4]16, %d0
    pin_low P00, LED1_PIN
    j       stop

    .section .bss
    .p2align 2
    .globl  can_rx_id, can_rx_dlc, can_rx_data, can_ok
can_rx_id:   .space 4
can_rx_dlc:  .space 4
can_rx_data: .space 8
can_ok:      .space 4                           # 1 when everything matched
