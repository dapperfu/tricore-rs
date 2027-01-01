/*
 * The work of each benchmark. Every step changes the result, so a wrong instruction shows.
 * KERNEL selects one, and ROUNDS in start.S says how often it runs.
 *
 * Requirements: None
 * Plans: 34@plans/20270101_173157_benchmarks-and-style.md
 */
typedef unsigned int u32;

#define WORDS 1024
#define EMPTY 0
#define INTEGER 1
#define MEMORY 2
#define CALLS 3
#define FLOAT 4
#define BRANCHES 5
#define PAD 6

#if KERNEL == EMPTY
u32 kernel(u32 rounds) { return rounds; }

#elif KERNEL == INTEGER
/* Arithmetic in registers only. */
u32 kernel(u32 rounds)
{
    u32 x = 1, sum = 0;
    while (rounds--) {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        sum = sum * 1103515245u + x;
    }
    return sum ^ sum >> 16;
}

#elif KERNEL == MEMORY
/* One load and one store for each word. */
static u32 words[WORDS];
u32 kernel(u32 rounds)
{
    u32 sum = 0;
    for (u32 i = 0; i < WORDS; i++)
        words[i] = i * 2654435761u;
    while (rounds--)
        for (u32 i = 0; i < WORDS; i++) {
            sum += words[i];
            words[i] = sum;
        }
    return sum ^ sum >> 16;
}

#elif KERNEL == CALLS
/* Each call saves a context of 16 words, and each return loads it. */
static u32 __attribute__((noinline)) fibonacci(u32 n)
{
    return n < 2 ? n : fibonacci(n - 1) + fibonacci(n - 2);
}
u32 kernel(u32 rounds)
{
    u32 sum = 0;
    while (rounds--)
        sum = sum * 3 + fibonacci(20);
    return sum ^ sum >> 16;
}

#elif KERNEL == FLOAT
/* Single precision: the logistic map. */
u32 kernel(u32 rounds)
{
    float x = 0.3f, sum = 0.0f;
    while (rounds--) {
        x = 3.75f * x * (1.0f - x);
        sum = sum * 0.5f + x;
    }
    union { float f; u32 u; } bits = { sum };
    return bits.u ^ bits.u >> 16;
}

#elif KERNEL == BRANCHES
/* Insertion sort: short loops whose length depends on the data. */
static u32 words[64];
u32 kernel(u32 rounds)
{
    u32 x = 1, sum = 0;
    while (rounds--) {
        for (u32 i = 0; i < 64; i++) {
            x = x * 1103515245u + 12345u;
            u32 value = x >> 8, at = i;
            for (; at > 0 && words[at - 1] > value; at--)
                words[at] = words[at - 1];
            words[at] = value;
        }
        sum = sum * 3 + words[31];
    }
    return sum ^ sum >> 16;
}

#elif KERNEL == PAD
/* Polls one register: the input register of port 00, or the test device of QEMU. */
u32 kernel(u32 rounds)
{
    volatile u32 *in = (volatile u32 *)REGISTER;
    u32 seen = 0;
    while (rounds--)
        seen |= *in & 0x80;
    return seen;
}
#endif
