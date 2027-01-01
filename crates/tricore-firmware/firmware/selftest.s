# CPU only. test_result: 0 = pass, otherwise the number of the first failed check, and
# 0xFFFFFFFF while running. test_actual holds the value that failed. LED1 lights on a pass.
# The expected values are worked out by hand from the definition of each operation.
    .include "start.inc"

    .set check, 0
# Clobbers d14, d15.
    .macro expect reg:req, value:req
    .set check, check+1
    mov     %d14, check
    ldi     d15, \value
    jne     %\reg, %d15, fail_\reg
    .endm

    .globl  main
main:
    pin_high P00, LED1_PIN
    pin_mode P00, LED1_PIN, PC_PUSH_PULL

# Arithmetic and flags
    ldi     d2, 0x7FFFFFFF
    addi    %d0, %d2, 1
    mfcr    %d1, $psw
    expect  d0, 0x80000000              # 1
    extr.u  %d1, %d1, 30, 1
    expect  d1, 1                       # 2: V
    mov     %d1, 1
    adds    %d0, %d2, %d1
    expect  d0, 0x7FFFFFFF              # 3: saturated
    ldi     d2, 1234
    ldi     d3, 5678
    mul     %d0, %d2, %d3
    expect  d0, 7006652                 # 4: 1234 * 5678
    ldi     d2, 0x10000
    mul     %e0, %d2, %d2
    expect  d0, 0                       # 5: 2^32
    expect  d1, 1                       # 6
    mov     %d2, -7
    mov     %d3, 2
    div     %e0, %d2, %d3
    expect  d0, -3                      # 7: toward zero
    expect  d1, -1                      # 8: remainder has the sign of the dividend
    ldi     d2, 1000000007
    ldi     d3, 1000
    div.u   %e0, %d2, %d3
    expect  d0, 1000000                 # 9
    expect  d1, 7                       # 10
    mov     %d2, 100
    mov     %d3, 7
    mov     %d4, -3
    madd    %d0, %d2, %d3, %d4
    expect  d0, 79                      # 11: 100 - 21
    mov     %d2, -8
    sha     %d0, %d2, -1
    expect  d0, -4                      # 12
    sh      %d0, %d2, -31
    expect  d0, 1                       # 13
    abs     %d0, %d2
    expect  d0, 8                       # 14
    min     %d0, %d2, %d3
    expect  d0, -8                      # 15
    max.u   %d0, %d2, %d3
    expect  d0, 0xFFFFFFF8              # 16

# Bits and packed data
    ldi     d2, 0x12345678
    extr.u  %d0, %d2, 8, 12
    expect  d0, 0x456                   # 17
    extr    %d0, %d2, 0, 4
    expect  d0, -8                      # 18: 0b1000
    mov     %d3, 0xA
    insert  %d0, %d2, %d3, 12, 4
    expect  d0, 0x1234A678              # 19
    dextr   %d0, %d2, %d2, 8
    expect  d0, 0x34567812              # 20
    ldi     d2, 0x00010000
    clz     %d0, %d2
    expect  d0, 15                      # 21
    ldi     d2, 0x0001FFFF
    ldi     d3, 0x00010001
    add.h   %d0, %d2, %d3
    expect  d0, 0x00020000              # 22: no carry between the halves

# Calls and contexts
    mfcr    %d9, $fcx
    ldi     d8, 0xCAFE0008
    mov     %d4, 5
    call    overwrite
    expect  d2, 15                      # 23: result in d2
    expect  d8, 0xCAFE0008              # 24: upper context restored
    mov     %d4, 20
    call    sum
    expect  d2, 210                     # 25: 1 + ... + 20
    ldi     d4, 0x11111111
    svlcx
    mov     %d4, 0
    rslcx
    expect  d4, 0x11111111              # 26: lower context restored
    mfcr    %d0, $fcx
    sub     %d0, %d0, %d9
    expect  d0, 0                       # 27: no context lost

# Memory
    la      a4, bytes
    ld.b    %d0, [%a4]3
    expect  d0, -127                    # 28: 0x81
    ld.bu   %d0, [%a4]3
    expect  d0, 0x81                    # 29
    ld.h    %d0, [%a4]2
    expect  d0, 0xFFFF8102              # 30: little endian
    la      a4, scratch
    ldi     d0, 0xAAAAAAAA
    st.w    [%a4]0, %d0
    ldi     d2, 0x12345678              # value
    ldi     d3, 0x0000FF00              # mask
    ldmst   [%a4]0, %e2
    ld.w    %d0, [%a4]0
    expect  d0, 0xAAAA56AA              # 31
    mov     %d2, 9
    swap.w  [%a4]0, %d2
    expect  d2, 0xAAAA56AA              # 32
    mov     %d2, 11                     # new value
    mov     %d3, 9                      # compared
    cmpswap.w [%a4]0, %e2
    expect  d2, 9                       # 33: old value
    ld.w    %d0, [%a4]0
    expect  d0, 11                      # 34

# Circular buffer of three words: a2 = base, a3 = length : index
    la      a2, circular
    la      a3, 0x000C0000
    mov     %d0, 1
    st.w    [%a2+c]4, %d0
    mov     %d0, 2
    st.w    [%a2+c]4, %d0
    mov     %d0, 3
    st.w    [%a2+c]4, %d0
    mov     %d0, 4
    st.w    [%a2+c]4, %d0               # wraps to the first word
    mov.d   %d1, %a3
    expect  d1, 0x000C0004              # 35
    la      a4, circular
    ld.w    %d0, [%a4]0
    expect  d0, 4                       # 36
    ld.w    %d0, [%a4]8
    expect  d0, 3                       # 37
    ld.w    %d0, [%a4]12
    expect  d0, 0                       # 38: nothing behind the buffer
# A negative step from index 4 - 8 wraps to 8.
    ld.w    %d0, [%a2+c]-8
    expect  d0, 2                       # 39: read at index 4 before the step
    mov.d   %d1, %a3
    expect  d1, 0x000C0008              # 40

# Bit-reversed index, 8 words: 0, 0x10, 0x08, 0x18
    la      a2, circular
    la      a3, 0x00100000
    ld.w    %d0, [%a2+r]
    ld.w    %d0, [%a2+r]
    ld.w    %d0, [%a2+r]
    mov.d   %d1, %a3
    expect  d1, 0x00100018              # 41

# LOOP runs the body once more than the count
    mov     %d0, 0
    mov.a   %a4, 9
1:  addi    %d0, %d0, 3
    loop    %a4, 1b
    expect  d0, 30                      # 42

# Floating point, IEEE 754 single precision
    ldi     d2, 0x3FC00000              # 1.5
    ldi     d3, 0x40100000              # 2.25
    add.f   %d0, %d2, %d3
    expect  d0, 0x40700000              # 43: 3.75
    ldi     d2, 0x40400000              # 3.0
    ldi     d3, 0xBF000000              # -0.5
    mul.f   %d0, %d2, %d3
    expect  d0, 0xBFC00000              # 44: -1.5
    ldi     d3, 0x3F800000              # 1.0
    div.f   %d0, %d3, %d2
    expect  d0, 0x3EAAAAAB              # 45: 1/3 rounded to nearest
    mov     %d2, 7
    itof    %d0, %d2
    expect  d0, 0x40E00000              # 46
    ldi     d2, 0xC0300000              # -2.75
    ftoiz   %d0, %d2
    expect  d0, -2                      # 47
    ldi     d2, 0x40000000              # 2.0
    ldi     d3, 0x40400000              # 3.0
    ldi     d4, 0x3F800000              # 1.0
    madd.f  %d0, %d4, %d2, %d3
    expect  d0, 0x40E00000              # 48: 1 + 2 * 3
    cmp.f   %d0, %d2, %d3
    expect  d0, 1                       # 49: less than

    la      a15, test_result
    mov     %d0, 0
    st.w    [%a15]0, %d0
    pin_low P00, LED1_PIN
    j       stop

fail_d0:
    mov     %d1, %d0
    j       fail_d1
fail_d2:
    mov     %d1, %d2
    j       fail_d1
fail_d4:
    mov     %d1, %d4
    j       fail_d1
fail_d8:
    mov     %d1, %d8
fail_d1:
    la      a15, test_actual
    st.w    [%a15]0, %d1
    la      a15, test_result
    st.w    [%a15]0, %d14
    j       stop

overwrite:                              # d2 = 3 * d4, and d8 is changed
    mov     %d8, 3
    mul     %d2, %d4, %d8
    ret

sum:                                    # d2 = d4 + sum(d4 - 1)
    mov     %d2, 0
    jeq     %d4, 0, 1f
    mov     %d8, %d4
    addi    %d4, %d4, -1
    call    sum
    add     %d2, %d2, %d8
1:  ret

    .section .data
    .p2align 2
    .globl  test_result, test_actual
test_result: .word 0xFFFFFFFF
test_actual: .word 0
bytes:       .byte 0x00, 0x01, 0x02, 0x81

    .section .bss
    .p2align 3
scratch:  .space 8
circular: .space 32
