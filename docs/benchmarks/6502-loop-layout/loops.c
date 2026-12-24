/* Native Atari target. Keep the software stack below the flag array. */
#pragma section(startup, 0)
#pragma region(startup, 0x2000, 0x2080, , , {startup})
#pragma region(main, 0x2080, 0x7800, , , {code, data, bss, heap, stack})
#include <string.h>

typedef unsigned char byte;
typedef unsigned int word;
#define flags ((byte *)0x8000)
#define table ((byte *)0x8000)
#define result (*(volatile word *)0x0608)

__noinline void bsort(void) {
    byte i, size, value;
    for (i = 0; i < 255; ++i)
        table[i] = 255 - i;
    for (size = 254; size != 0; --size)
        for (i = 0; i < 254; ++i)
            if (table[i+1] < table[i]) {
                value = table[i+1];
                table[i+1] = table[i];
                table[i] = value;
            }
}

__noinline void sieve1028(void) {
    byte pass, prime;
    word index, count;
    for (pass = 10; pass != 0; --pass) {
        count = 0;
        memset(flags, 1, 8192);
        for (prime = 2; prime <= 91; ++prime)
            if (flags[prime]) {
                index = (word)prime << 1;
                while (index <= 8191) {
                    flags[index] = 0;
                    index += prime;
                }
            }
    }
    for (index = 2; index <= 8191; ++index)
        if (flags[index])
            ++count;
    result = count;
}

__noinline void sieve1899(void) {
    byte pass;
    word count, index, multiple, prime;
    for (pass = 10; pass != 0; --pass) {
        memset(flags, 1, 8192);
        index = 0;
        count = 0;
        while (index <= 8191) {
            if (flags[index]) {
                prime = index * 2 + 3;
                multiple = prime + index;
                while (multiple <= 8191) {
                    flags[multiple] = 0;
                    multiple += prime;
                }
                ++count;
            }
            ++index;
        }
    }
    result = count;
}

int main(void) {
    bsort();
    sieve1028();
    sieve1899();
    return 0;
}
