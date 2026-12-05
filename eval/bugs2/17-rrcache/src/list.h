/* Intrusive circular doubly linked list with a sentinel head. */
#ifndef RRC_LIST_H
#define RRC_LIST_H

#include <stddef.h>

struct dlink {
	struct dlink *prev, *next;
};

static inline void dlist_init(struct dlink *head)
{
	head->prev = head->next = head;
}

static inline int dlist_empty(const struct dlink *head)
{
	return head->next == head;
}

static inline void dlist_insert_after(struct dlink *pos, struct dlink *e)
{
	e->prev = pos;
	e->next = pos->next;
	pos->next->prev = e;
	pos->next = e;
}

static inline void dlist_push_front(struct dlink *head, struct dlink *e)
{
	dlist_insert_after(head, e);
}

static inline void dlist_push_back(struct dlink *head, struct dlink *e)
{
	dlist_insert_after(head->prev, e);
}

static inline void dlist_del(struct dlink *e)
{
	e->prev->next = e->next;
	e->next->prev = e->prev;
	e->prev = e->next = NULL;
}

static inline struct dlink *dlist_first(const struct dlink *head)
{
	return dlist_empty(head) ? NULL : head->next;
}

static inline struct dlink *dlist_last(const struct dlink *head)
{
	return dlist_empty(head) ? NULL : head->prev;
}

static inline void dlist_move_front(struct dlink *head, struct dlink *e)
{
	e->prev->next = e->next;
	e->next->prev = e->prev;
	dlist_insert_after(head, e);
}

#endif
