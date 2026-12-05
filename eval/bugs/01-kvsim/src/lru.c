#include "lru.h"

void lru_init(struct lru_list *l)
{
    l->head.prev = &l->head;
    l->head.next = &l->head;
    l->len = 0;
}

void lru_push_front(struct lru_list *l, struct lru_node *n)
{
    n->prev = &l->head;
    n->next = l->head.next;
    l->head.next->prev = n;
    l->head.next = n;
    l->len++;
}

void lru_unlink(struct lru_list *l, struct lru_node *n)
{
    n->prev->next = n->next;
    n->next->prev = n->prev;
    n->prev = n->next = NULL;
    l->len--;
}

void lru_move_front(struct lru_list *l, struct lru_node *n)
{
    if (l->head.next == n)
        return;
    n->prev->next = n->next;
    n->next->prev = n->prev;
    n->prev = &l->head;
    n->next = l->head.next;
    l->head.next->prev = n;
    l->head.next = n;
}

/* Put n where old is.  The list length does not change. */
void lru_replace(struct lru_node *old, struct lru_node *n)
{
    n->prev = old->prev;
    n->next = old->next;
    n->prev->next = n;
    n->next->prev = n;
    old->prev = old->next = NULL;
}

struct lru_node *lru_tail(const struct lru_list *l)
{
    if (l->head.prev == &l->head)
        return NULL;
    return l->head.prev;
}

/* Walks the list both ways; returns 0 if the links and length agree. */
int lru_check(const struct lru_list *l)
{
    size_t n = 0;
    const struct lru_node *p;

    for (p = l->head.next; p != &l->head; p = p->next) {
        if (p->next->prev != p)
            return -1;
        if (++n > l->len)
            return -1;
    }
    return n == l->len ? 0 : -1;
}
