// Original TopEmu test program (M-A26 DBG-6c): code in two switchable banks.
#define TIA_COLUBK (*(volatile unsigned char *)0x09)
#define TIA_WSYNC (*(volatile unsigned char *)0x02)

__attribute__((section(".rom1"), noinline)) void bank1_work(unsigned char value) {
  TIA_COLUBK = value;
  TIA_WSYNC = 0;
}

__attribute__((section(".rom2"), noinline)) void bank2_work(unsigned char value) {
  TIA_COLUBK = (unsigned char)(value + 1);
  TIA_WSYNC = 0;
}

int main(void) {
  for (;;) {
    bank1_work(2);
    bank2_work(4);
  }
}
