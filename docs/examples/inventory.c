// A small buggy program for the crash-triage transcript: an inventory kept in a hash
// table of linked lists. `restock` frees an item that is still referenced by the
// "recent" cache, and `report` later walks the cache.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct item {
    char name[24];
    int count;
    struct item *next;
};

#define BUCKETS 8
static struct item *table[BUCKETS];
static struct item *recent[4];
static int nrecent;

static unsigned hash(const char *s) {
    unsigned h = 5381;
    while (*s) h = h * 33 + (unsigned char)*s++;
    return h % BUCKETS;
}

static struct item *find(const char *name) {
    for (struct item *it = table[hash(name)]; it; it = it->next)
        if (!strcmp(it->name, name)) return it;
    return NULL;
}

static void add(const char *name, int count) {
    struct item *it = calloc(1, sizeof *it);
    strncpy(it->name, name, sizeof it->name - 1);
    it->count = count;
    unsigned h = hash(name);
    it->next = table[h];
    table[h] = it;
    recent[nrecent++ % 4] = it;
}

// Fills freed memory with a pattern, as a hardened allocator does.
static void poison(void *p, size_t n) {
    volatile unsigned char *b = p;
    while (n--) *b++ = 0xdd;
}

// Replaces an item by a fresh copy; the old one is freed but stays in `recent`.
static void restock(const char *name, int count) {
    struct item **pp = &table[hash(name)];
    while (*pp && strcmp((*pp)->name, name)) pp = &(*pp)->next;
    if (!*pp) return;
    struct item *old = *pp;
    *pp = old->next;
    add(name, count);
    poison(old, sizeof *old);
    free(old);
}

// Sums the counts of the chains starting at items[0..n).
__attribute__((noinline)) static int total(struct item *const *items, int n) {
    int sum = 0;
    for (int i = 0; i < n; i++)
        for (struct item *it = items[i]; it; it = it->next) sum += it->count;
    return sum;
}

static void report(const char *title) {
    printf("%s: %d\n", title, total(recent, nrecent < 4 ? nrecent : 4));
}

// The stock at start-up.
static const struct {
    const char *name;
    int count;
} initial[] = {
    {"anchors", 40},  {"brackets", 64}, {"cables", 12},   {"dowels", 500},  {"eyebolts", 30},
    {"fuses", 90},    {"gaskets", 25},  {"hinges", 48},   {"insulators", 7}, {"jacks", 3},
    {"keys", 16},     {"latches", 22},  {"magnets", 60},  {"nuts", 300},    {"o-rings", 150},
    {"pins", 900},    {"rivets", 1200}, {"springs", 80},  {"bolts", 120},   {"washers", 75},
};

int main(void) {
    for (size_t i = 0; i < sizeof initial / sizeof initial[0]; i++) add(initial[i].name, initial[i].count);
    printf("nuts: %d\n", find("nuts")->count);
    restock("bolts", 200);
    report("recent total");
    return 0;
}
