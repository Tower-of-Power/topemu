/* SPDX-License-Identifier: MPL-2.0 */
volatile unsigned total;

static void add(unsigned amount)
{
    total += amount;
}

__attribute__((aligned(32))) void entry(void)
{

    add(1);
    add(2);
    for (;;)
        total++;
}
