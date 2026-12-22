unsigned char ticks;

void step(void)
{
    ++ticks;
}

void main(void)
{
    for (;;) {
        step();
    }
}
