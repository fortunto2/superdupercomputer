// smsg's main.cpp (SMS 0f53aae) compiled as a function, so `j13 smsg ARGS` runs it in the j13 process.
#define main sms_main_impl
#include "main.cpp"
#undef main
extern "C" int sms_main(int argc, char const **argv) { return sms_main_impl(argc, argv); }
