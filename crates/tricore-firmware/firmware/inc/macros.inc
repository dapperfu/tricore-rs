# Load a 32-bit constant or address.
    .macro ldi reg:req, value:req
    movh    %\reg, hi:\value
    addi    %\reg, %\reg, lo:\value
    .endm

    .macro la reg:req, value:req
    movh.a  %\reg, hi:\value
    lea     %\reg, [%\reg]lo:\value
    .endm

# Pin output through OMR, which leaves the other pins alone. Clobbers a15, d15.
    .macro pin_high port:req, pin:req
    la      a15, \port
    ldi     d15, (1<<\pin)
    st.w    [%a15]OMR, %d15
    .endm

    .macro pin_low port:req, pin:req
    la      a15, \port
    ldi     d15, (1<<(\pin+16))
    st.w    [%a15]OMR, %d15
    .endm

# Setting PS and PCL together toggles the pin.
    .macro pin_toggle port:req, pin:req
    la      a15, \port
    ldi     d15, ((1<<\pin)|(1<<(\pin+16)))
    st.w    [%a15]OMR, %d15
    .endm

# Mode byte of one pin, as IfxPort_setPinMode does it. Clobbers a15, d0, d1.
    .macro pin_mode port:req, pin:req, mode:req
    la      a15, \port
    ldi     d0, ((\mode)<<((\pin%4)*8))
    ldi     d1, (0xFF<<((\pin%4)*8))
    ldmst   [%a15](IOCR0+\pin/4*4), %e0
    .endm

# Write `value` to the register at `address`. Clobbers a15, d15.
    .macro reg_write address:req, value:req
    la      a15, \address
    ldi     d15, \value
    st.w    [%a15]0, %d15
    .endm

# register = register & ~clear | set. Clobbers a15, d14, d15.
    .macro reg_modify address:req, clear:req, set:req
    la      a15, \address
    ld.w    %d15, [%a15]0
    ldi     d14, \clear
    andn    %d15, %d15, %d14
    ldi     d14, \set
    or      %d15, %d15, %d14
    st.w    [%a15]0, %d15
    .endm

# Wait until a bit of a register has the given value. Clobbers a15, d15.
    .macro wait_bit address:req, bit:req, level:req
    la      a15, \address
9991:
    ld.w    %d15, [%a15]0
    extr.u  %d15, %d15, \bit, 1
    jne     %d15, \level, 9991b
    .endm

# ENDINIT protection of CPU 0 or of the safety registers. Clobbers a4, d4.
    .macro endinit_off wdt:req
    la      a4, \wdt
    mov     %d4, 0
    call    wdt_endinit
    .endm

    .macro endinit_on wdt:req
    la      a4, \wdt
    mov     %d4, 1
    call    wdt_endinit
    .endm
