// Original TopEmu test program (M-A26 DBG-6c): a frame loop and two helpers.
#define TIA_VSYNC (*(volatile unsigned char *)0x00)
#define TIA_WSYNC (*(volatile unsigned char *)0x02)
#define TIA_COLUBK (*(volatile unsigned char *)0x09)

static unsigned char frame;

__attribute__((noinline)) static void set_colour(unsigned char value) {
  TIA_COLUBK = value;
}

__attribute__((noinline)) static unsigned char next_colour(unsigned char value) {
  return (unsigned char)(value + 2);
}

int main(void) {
  unsigned char colour = 0;
  for (;;) {
    TIA_VSYNC = 2;
    TIA_WSYNC = 0;
    TIA_VSYNC = 0;
    ++frame;
    colour = next_colour(colour);
    set_colour(colour);
  }
}
