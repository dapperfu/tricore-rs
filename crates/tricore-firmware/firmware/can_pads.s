# CAN frame from node 0 to node 1 through pads. Outside, both RX pins (P20.7, P14.1) must see
# the AND of both TX pins (P20.8, P14.0), as two transceivers on one bus do it.
    .equ CAN_PADS, 1
    .include "can.inc"
