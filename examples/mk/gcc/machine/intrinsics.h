/*
 * The core register and system call intrinsics that iLLD expects from <machine/intrinsics.h>. The
 * newlib of GCC 11.3.0 for TriCore does not have this header. It is searched last, so a compiler that
 * brings its own one uses that.
 *
 * Part of tricore-rs, see LICENSE.
 */
#ifndef MACHINE_INTRINSICS_H
#define MACHINE_INTRINSICS_H

/* The register is its offset in the core register space, a constant. */
#define __mfcr(offset) \
    __extension__({ \
        int value_; \
        __asm__ volatile("mfcr %0, %1" : "=d"(value_) : "i"(offset) : "memory"); \
        value_; \
    })

/* A write takes effect for the instructions after the isync. */
#define __mtcr(offset, value) \
    __asm__ volatile("mtcr %0, %1\n\tisync" : : "i"(offset), "d"(value) : "memory")

#define __bisr(priority)  __asm__ volatile("bisr %0" : : "i"(priority) : "memory")
#define __syscall(number) __asm__ volatile("syscall %0" : : "i"(number) : "memory")

#endif
