# Reads the ID of MSC0, which has no model.
    .include "start.inc"
    .globl  main
main:
    la      a15, 0xF0002608
    .globl  access
access:
    ld.w    %d8, [%a15]0
    la      a15, result
    st.w    [%a15]0, %d8
    mov     %d0, 1
    st.w    [%a15]4, %d0
1:  j       1b
    .section .bss
    .p2align 2
    .globl  result, done
result: .space 4
done:   .space 4
