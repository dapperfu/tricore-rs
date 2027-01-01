# Open-drain output on P02.1 with read-back. The line needs a pull-up outside. Each cycle
# releases the line, waits until it really is high (another driver may hold it low, like
# clock stretching on I2C), keeps it released for 500 us and pulls it low for 500 us.
# LED1 is lit while somebody else holds the line.
    .include "start.inc"

    .equ LINE_PIN, 1

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    pin_high P02, LINE_PIN              # released before the driver goes on
    pin_mode P02, LINE_PIN, PC_OPEN_DRAIN
    call    stm_ticks_per_ms
    sh      %d8, %d2, -1                # 500 us
    mov     %d0, 100
    div.u   %e10, %d2, %d0              # 10 us for the edge
    la      a12, od_cycles
    la      a13, P02
cycle:
    pin_high P02, LINE_PIN
    mov     %d4, %d10
    call    stm_wait
    ld.w    %d0, [%a13]IN
    jnz.t   %d0, LINE_PIN, released
    ld.w    %d0, [%a12]4                # od_held
    addi    %d0, %d0, 1
    st.w    [%a12]4, %d0
    pin_low P00, LED1_PIN
1:  ld.w    %d0, [%a13]IN
    jz.t    %d0, LINE_PIN, 1b
    pin_high P00, LED1_PIN
released:
    mov     %d4, %d8
    call    stm_wait
    ld.w    %d0, [%a13]IN
    extr.u  %d0, %d0, LINE_PIN, 1
    st.w    [%a12]8, %d0                # od_read_released
    pin_low P02, LINE_PIN
    mov     %d4, %d8
    call    stm_wait
    ld.w    %d0, [%a13]IN
    extr.u  %d0, %d0, LINE_PIN, 1
    st.w    [%a12]12, %d0               # od_read_low
    ld.w    %d0, [%a12]0
    addi    %d0, %d0, 1
    st.w    [%a12]0, %d0
    j       cycle

    .section .bss
    .p2align 2
    .globl  od_cycles, od_held, od_read_released, od_read_low
od_cycles:        .space 4
od_held:          .space 4              # cycles in which the line stayed low after release
od_read_released: .space 4              # level read at the end of the released phase
od_read_low:      .space 4              # level read at the end of the low phase
