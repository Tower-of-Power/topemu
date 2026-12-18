/* TopEmu debugger fixture, cc65 C. Original program for this repository. */
#define COLUBK (*(volatile unsigned char *)0x09)
#define WSYNC  (*(volatile unsigned char *)0x02)

static unsigned char frame;

static void paint(void)
{
    COLUBK = frame;
    WSYNC = 0;
}

void kernel(void)
{
    for (;;) {
        paint();
        ++frame;
    }
}
