#ifndef KVSIM_LRU_H
#define KVSIM_LRU_H

#include <stddef.h>

/* Intrusive doubly linked list with a sentinel head.  The most recently
   used node sits right after the head, the least recently used one right
   before it. */
struct lru_node {
    struct lru_node *prev;
    struct lru_node *next;
};

struct lru_list {
    struct lru_node head;
    size_t len;
};

void lru_init(struct lru_list *l);
void lru_push_front(struct lru_list *l, struct lru_node *n);
void lru_unlink(struct lru_list *l, struct lru_node *n);
void lru_move_front(struct lru_list *l, struct lru_node *n);
void lru_replace(struct lru_node *old, struct lru_node *n);
struct lru_node *lru_tail(const struct lru_list *l);
int lru_check(const struct lru_list *l);

#endif
