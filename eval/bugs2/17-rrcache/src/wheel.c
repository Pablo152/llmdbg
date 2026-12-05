#include "wheel.h"
#include "util.h"

void wheel_init(struct wheel *w, uint32_t now)
{
	for (unsigned i = 0; i < WHEEL_L0; i++)
		dlist_init(&w->l0[i]);
	for (unsigned i = 0; i < WHEEL_L1; i++)
		dlist_init(&w->l1[i]);
	dlist_init(&w->far);
	w->now = now;
	w->count = 0;
	w->fired = 0;
	w->cascaded = 0;
}

static struct dlink *slot_for(struct wheel *w, uint32_t expire, uint8_t *level)
{
	uint32_t delta = expire - w->now;

	if (delta < WHEEL_L0) {
		*level = 0;
		return &w->l0[expire & (WHEEL_L0 - 1)];
	}
	if (delta < WHEEL_SPAN) {
		*level = 1;
		return &w->l1[(expire >> WHEEL_L0_BITS) & (WHEEL_L1 - 1)];
	}
	*level = 2;
	return &w->far;
}

static void place(struct wheel *w, struct wentry *e)
{
	struct dlink *slot = slot_for(w, e->expire, &e->level);

	dlist_push_back(slot, &e->link);
}

void wheel_add(struct wheel *w, struct wentry *e)
{
	if (e->expire <= w->now)
		die("wheel: entry expiring at %u added at %u", e->expire, w->now);
	place(w, e);
	w->count++;
}

void wheel_del(struct wheel *w, struct wentry *e)
{
	dlist_del(&e->link);
	w->count--;
}

/* Move every entry of list to its slot for the current time. */
static void cascade(struct wheel *w, struct dlink *list)
{
	struct dlink tmp;

	if (dlist_empty(list))
		return;
	/* detach the whole list first: place() may put entries back on it */
	tmp.next = list->next;
	tmp.prev = list->prev;
	tmp.next->prev = &tmp;
	tmp.prev->next = &tmp;
	dlist_init(list);
	while (!dlist_empty(&tmp)) {
		struct dlink *l = tmp.next;
		struct wentry *e = container_of(l, struct wentry, link);
		dlist_del(l);
		place(w, e);
		w->cascaded++;
	}
}

void wheel_advance(struct wheel *w, uint32_t to, wheel_fire_fn fire, void *arg)
{
	while (w->now < to) {
		w->now++;
		if ((w->now & (WHEEL_L0 - 1)) == 0) {
			if ((w->now & (WHEEL_SPAN - 1)) == 0)
				cascade(w, &w->far);
			cascade(w, &w->l1[(w->now >> WHEEL_L0_BITS) & (WHEEL_L1 - 1)]);
		}
		struct dlink *slot = &w->l0[w->now & (WHEEL_L0 - 1)];
		while (!dlist_empty(slot)) {
			struct wentry *e = container_of(slot->next, struct wentry, link);
			dlist_del(&e->link);
			w->count--;
			w->fired++;
			fire(e, arg);
		}
	}
}

int wheel_placed(const struct wheel *w, const struct wentry *e)
{
	uint32_t delta = e->expire - w->now;

	if (e->expire <= w->now)
		return 0;
	switch (e->level) {
	case 0:
		return delta < WHEEL_L0;
	case 1:
		return (e->expire >> WHEEL_L0_BITS) > (w->now >> WHEEL_L0_BITS) &&
		       delta < WHEEL_SPAN + WHEEL_L0;
	default:
		return e->expire >= (w->now | (WHEEL_SPAN - 1)) + 1;
	}
}
