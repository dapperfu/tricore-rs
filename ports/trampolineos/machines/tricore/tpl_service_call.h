/*
 * A function of the Trampoline API is a SYSCALL with the number of its service. The arguments stay in
 * their registers. goil writes one SERVICE line for each function.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef TPL_SERVICE_CALL_H
#define TPL_SERVICE_CALL_H

#define SERVICE_TEXT(x)  #x
#define SERVICE_VALUE(x) SERVICE_TEXT(x)
#define SERVICE(name, number)                          \
  __asm__(".pushsection .text." #name ", \"ax\"\n"     \
          ".global " #name "\n"                        \
          ".type " #name ", @function\n"               \
          #name ":\n"                                  \
          "  syscall " SERVICE_VALUE(number) "\n"      \
          "  ret\n"                                    \
          ".size " #name ", . - " #name "\n"           \
          ".popsection\n")

#endif
