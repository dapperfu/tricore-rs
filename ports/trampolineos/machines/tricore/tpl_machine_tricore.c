/*
 * Trampoline on the AURIX TC3xx, with GCC and iLLD.
 *
 * Part of tricore-rs, see LICENSE.
 *
 * Purpose: The part of Trampoline that depends on the CPU.
 * Rationale: Trampoline keeps its kernel behind system calls, and TriCore has an instruction for them. The
 * trap saves all registers, so the arguments of the caller can be read from its context, and the result
 * goes back the same way.
 * Constraints: One CPU, and no ISR objects.
 * Requirements: None
 * Plans: 46@plans/20270101_184050_rtos-ports-and-xcp-blink.md
 */
#include "tpl_compiler.h"
#include "tpl_machine.h"
#include "tpl_machine_interface.h"
#include "tpl_os_application_def.h"
#include "tpl_os_definitions.h"
#include "tpl_os_kernel.h"
#include "tpl_dispatch_table.h"
#include "TcEntry.h"
#include "TcTick.h"

#define TICK_FREQUENCY 1000 /* Hz */

tpl_stack_word idle_stack[IDLE_STACK_SIZE / sizeof(tpl_stack_word)];
TcContext      idle_context;

/* The process that the kernel works for. */
static TcContext stopped_process;

/* Pointers are in A4 to A7 and numbers in D4 to D7, whatever their order is. So this fits every service. */
typedef uint32 (*service)(uint32 *, uint32 *, uint32 *, uint32 *, uint32, uint32, uint32, uint32);

/* Service of the kernel for a task that ends without TerminateTask. */
extern FUNC(void, OS_CODE) CallTerminateTask(void);

static uint32 call_service(uint32 number, const uint32_t *lower)
{
  const uint32_t *a = &lower[TcLower_a4];
  const uint32_t *d = &lower[TcLower_d4];

  return ((service)tpl_dispatch_table[number])((uint32 *)a[0], (uint32 *)a[1], (uint32 *)a[2], (uint32 *)a[3],
                                               d[0], d[1], d[2], d[3]);
}

/* The context to go on with after the kernel has done its work. */
static TcContext leave_kernel(TcContext stopped)
{
  const uint8        need = tpl_kern.need_switch;
  const tpl_context *old;

  if (need == NO_NEED_SWITCH)
  {
    return stopped;
  }
  tpl_kern.need_switch = NO_NEED_SWITCH;
  old = tpl_run_elected((need & NEED_SAVE) != 0);
  if (old != NULL)
  {
    **old = stopped;
  }
  else
  {
    /* It has ended, or it is main. */
    TcContext_free(stopped);
  }
  return *tpl_kern.s_running->context;
}

TcContext TcSystemCall_execute(TcContext caller, uint32_t number)
{
  uint32_t *lower = TcContext_area(caller);

  stopped_process   = caller;
  lower[TcLower_d2] = call_service(number, lower);
  return leave_kernel(caller);
}

TC_ENTRY(tpl_tick_entry, TC_TICK_PRIORITY, TcEntry_dispatch);
__attribute__((used)) TcContext tpl_tick_entry(TcContext stopped)
{
  stopped_process = stopped;
  TcTick_acknowledge();
  tpl_count_counters();
  return leave_kernel(stopped);
}

static void run_process(void (*entry)(void), void (*end)(void))
{
  entry();
  /* OSEK wants TerminateTask at the end of a task. This is for one that forgot it. */
  end();
  while (1)
  {
  }
}

FUNC(void, OS_CODE) tpl_init_context(CONST(tpl_proc_id, AUTOMATIC) proc_id)
{
  const tpl_proc_static *process = tpl_stat_proc_table[proc_id];
  const uint8           *stack   = (const uint8 *)process->stack.stack_zone;

  *process->context = TcContext_create((void *)(stack + process->stack.stack_size), (void *)run_process,
                                       (const void *)process->entry, (const void *)CallTerminateTask);
}

/* First part of StartOS, in main. Interrupts are off until the first process runs. */
FUNC(void, OS_CODE) tpl_init_machine(void)
{
  __asm__ volatile("disable" ::: "memory");
  TcSystemCall_install();
  TcTick_start(TICK_FREQUENCY);
}

/* The kernel itself always runs with interrupts off. These change what its caller gets back. */
FUNC(void, OS_CODE) tpl_enable_interrupts(void)
{
  TcContext_area(stopped_process)[0] |= TC_CONTEXT_PIE;
}

FUNC(void, OS_CODE) tpl_disable_interrupts(void)
{
  TcContext_area(stopped_process)[0] &= ~TC_CONTEXT_PIE;
}

FUNC(void, OS_CODE) tpl_enable_os_interrupts(void)
{
  tpl_enable_interrupts();
}

FUNC(void, OS_CODE) tpl_disable_os_interrupts(void)
{
  tpl_disable_interrupts();
}

FUNC(void, OS_CODE) tpl_get_task_lock(void)
{
}

FUNC(void, OS_CODE) tpl_release_task_lock(void)
{
}

FUNC(void, OS_CODE) idle_function(void)
{
  while (1)
  {
    TcContext_idle();
  }
}

FUNC(void, OS_CODE) tpl_shutdown(void)
{
  __asm__ volatile("disable" ::: "memory");
  while (1)
  {
  }
}
