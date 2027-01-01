/*
 * The trap table of a system that uses SYSCALL.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: Let a system call change the running task.
 * Rationale: The handler of iLLD for SYSCALL can only be changed for all examples together, so CPU0 gets a
 * table of its own. It passes the seven other classes on.
 * Requirements: None
 * Plans: 43@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "TcEntry.h"
#include "IfxCpu.h"
#include "IfxScuWdt.h"

/* Each class has 32 bytes. D15 is the number of the trap, which the code of iLLD needs too. */
#define PASS_ON(class) "    j IfxCpu_Trap_vectorTable0 + 32 * " #class "\n    .balign 32\n"

__asm__(".pushsection .text.TcSystemCall_table, \"ax\", @progbits\n"
        "    .balign 256\n"
        ".global TcSystemCall_table\n"
        "TcSystemCall_table:\n"
        PASS_ON(0) PASS_ON(1) PASS_ON(2) PASS_ON(3) PASS_ON(4) PASS_ON(5)
        "    svlcx\n"
        "    mov    %d5, %d15\n"
        "    movh.a %a15, hi:TcSystemCall_execute\n"
        "    lea    %a15, [%a15] lo:TcSystemCall_execute\n"
        "    j      TcEntry_dispatch\n"
        "    .balign 32\n"
        PASS_ON(7)
        ".popsection\n");

extern const char TcSystemCall_table[];

void TcSystemCall_install(void)
{
    uint16 password = IfxScuWdt_getCpuWatchdogPassword();

    IfxScuWdt_clearCpuEndinit(password);
    __mtcr(CPU_BTV, (uint32)TcSystemCall_table);
    __isync();
    IfxScuWdt_setCpuEndinit(password);
}
