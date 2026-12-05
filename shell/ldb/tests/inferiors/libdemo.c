// Shared library of the ldb end-to-end tests.
#define NOINLINE __attribute__((noinline))
volatile int lib_sink;
NOINLINE static int lib_helper(int x) { lib_sink = x; return x * 2; }
NOINLINE int lib_compute(int x) { return lib_helper(x) + 1; }
NOINLINE int lib_crash(int *p) { lib_sink = 1; return *p; }
