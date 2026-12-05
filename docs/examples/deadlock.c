// A program that hangs: two threads take two locks in opposite orders.
#include <pthread.h>
#include <stdio.h>
#include <unistd.h>

static pthread_mutex_t accounts = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t audit = PTHREAD_MUTEX_INITIALIZER;
static int balance = 100, entries;

static void *transfer(void *arg) {
    (void)arg;
    pthread_mutex_lock(&accounts);
    usleep(10000);
    pthread_mutex_lock(&audit);
    balance -= 10;
    entries++;
    pthread_mutex_unlock(&audit);
    pthread_mutex_unlock(&accounts);
    return 0;
}

static void *auditor(void *arg) {
    (void)arg;
    pthread_mutex_lock(&audit);
    usleep(10000);
    pthread_mutex_lock(&accounts);
    printf("balance %d after %d entries\n", balance, entries);
    pthread_mutex_unlock(&accounts);
    pthread_mutex_unlock(&audit);
    return 0;
}

int main(void) {
    pthread_t a, b;
    pthread_create(&a, 0, transfer, 0);
    pthread_create(&b, 0, auditor, 0);
    pthread_join(a, 0);
    pthread_join(b, 0);
    puts("done");
    return 0;
}
