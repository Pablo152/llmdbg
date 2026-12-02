/* Runs byte sequences on this machine's processor (test oracle for
   tests/hardware.rs). Each sequence is copied into an executable page and
   called; it must end in `ret`. Prints rax for each, or "signal N" if the
   child running it was killed. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <signal.h>
#include <unistd.h>
#include <sys/mman.h>
#include <sys/wait.h>

int main(int argc, char **argv) {
    for (int i = 1; i < argc; i++) {
        unsigned char code[64];
        size_t n = strlen(argv[i]) / 2;
        for (size_t k = 0; k < n && k < sizeof code; k++) {
            unsigned v;
            sscanf(argv[i] + 2 * k, "%2x", &v);
            code[k] = (unsigned char)v;
        }
        int fd[2];
        if (pipe(fd)) return 1;
        pid_t p = fork();
        if (p == 0) {
            unsigned char *m = mmap(0, 4096, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
            memcpy(m, code, n);
            unsigned long r = ((unsigned long (*)(void))m)();
            if (write(fd[1], &r, sizeof r) != sizeof r) _exit(2);
            _exit(0);
        }
        int st;
        waitpid(p, &st, 0);
        if (WIFSIGNALED(st)) {
            printf("signal %d\n", WTERMSIG(st));
        } else {
            unsigned long r;
            if (read(fd[0], &r, sizeof r) != sizeof r) return 1;
            printf("%#lx\n", r);
        }
        close(fd[0]);
        close(fd[1]);
    }
    return 0;
}
