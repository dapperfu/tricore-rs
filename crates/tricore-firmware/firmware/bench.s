# Fixed work for speed measurements: `bench_rounds` rounds over an array of 256 words.
# Each round fills the array from a linear congruential generator, folds it with rotate and
# xor, and calls a small function. bench_result depends on every step.
    .include "start.inc"

    .equ WORDS, 256

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL
    la      a12, bench_rounds
    ld.w    %d8, [%a12]0
    la      a13, array
    ldi     d9, 1103515245
    ldi     d10, 12345
    mov     %d2, 1                      # generator
    mov     %d3, 0                      # fold
    .globl  bench_start
bench_start:
round:
    mov.aa  %a4, %a13
    lea     %a5, WORDS-1
1:  madd    %d2, %d10, %d2, %d9         # x = x * 1103515245 + 12345
    st.w    [%a4+]4, %d2
    loop    %a5, 1b
    mov.aa  %a4, %a13
    lea     %a5, WORDS-1
2:  ld.w    %d0, [%a4+]4
    dextr   %d3, %d3, %d3, 5            # rotate left by 5
    xor     %d3, %d3, %d0
    loop    %a5, 2b
    call    mix
    addi    %d8, %d8, -1
    jne     %d8, 0, round
    .globl  bench_end
bench_end:
    la      a15, bench_result
    st.w    [%a15]0, %d3
    mov     %d0, 1
    st.w    [%a15]4, %d0
    pin_low P00, LED1_PIN
    j       stop

mix:
    add     %d3, %d3, %d2
    ret

    .section .data
    .p2align 2
    .globl  bench_rounds
bench_rounds: .word 2000

    .section .bss
    .p2align 2
    .globl  array, bench_result, bench_done
array:        .space 4*WORDS
bench_result: .space 4
bench_done:   .space 4
