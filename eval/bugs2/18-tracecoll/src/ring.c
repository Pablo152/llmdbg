/* ring.c - single-producer, single-consumer ring of variable-length records */
#include "ring.h"

#include <string.h>

#include "bell.h"
#include "util.h"

#define RING_SPINS	256

static uint16_t load_len(const unsigned char *p, int order)
{
	return __atomic_load_n((const uint16_t *)(const void *)p, order);
}

static void store_len(unsigned char *p, uint16_t len)
{
	/* Sequentially consistent: pairs with the reader's check in
	 * bell_wait() via ring_readable(). */
	__atomic_store_n((uint16_t *)(void *)p, len, __ATOMIC_SEQ_CST);
}

void ring_init(struct ring *r, void *mem, size_t size, size_t max_rec,
	       unsigned batch, struct bell *bell)
{
	if (!is_pow2(size) || size < RING_MIN_SIZE || size > RING_MAX_SIZE)
		die("ring: size %zu is not a power of two between %u and %u",
		    size, RING_MIN_SIZE, RING_MAX_SIZE);
	if (max_rec < RING_HDR || max_rec > 0xffff || max_rec > size / 4)
		die("ring: bad record limit %zu for a ring of %zu", max_rec, size);
	if (((uintptr_t)mem & (RING_ALIGN - 1)) != 0)
		die("ring: misaligned memory");
	memset(r, 0, sizeof(*r));
	r->buf = mem;
	r->size = size;
	r->mask = size - 1;
	r->max_rec = max_rec;
	r->bell = bell;
	r->batch = batch ? batch : 1;
	r->release_every = size / 8;
	atomic_init(&r->tail, 0);
	atomic_init(&r->writer_waiting, 0);
	if (pthread_mutex_init(&r->lock, NULL) != 0 ||
	    pthread_cond_init(&r->space, NULL) != 0)
		die("ring: cannot initialise mutex or condition variable");
}

void ring_destroy(struct ring *r)
{
	pthread_cond_destroy(&r->space);
	pthread_mutex_destroy(&r->lock);
	r->buf = NULL;
}

uint64_t ring_laps(const struct ring *r)
{
	return r->wpos / r->size;
}

/* ---- writer ---- */

void ring_flush(struct ring *r)
{
	r->since_flush = 0;
	r->ws.flushes++;
	if (r->bell != NULL)
		bell_ring(r->bell);
}

static int have_space(const struct ring *r, size_t n)
{
	return r->wpos + n - r->tail_seen <= r->size;
}

static void wait_space(struct ring *r, size_t n)
{
	unsigned spins;

	r->ws.stalls++;
	/* The reader may be asleep with everything consumed. */
	ring_flush(r);
	for (spins = 0; spins < RING_SPINS; spins++) {
		r->tail_seen = atomic_load_explicit(&r->tail, memory_order_acquire);
		if (have_space(r, n))
			return;
		cpu_relax();
	}
	pthread_mutex_lock(&r->lock);
	atomic_store(&r->writer_waiting, 1);
	r->tail_seen = atomic_load(&r->tail);
	while (!have_space(r, n)) {
		r->ws.sleeps++;
		pthread_cond_wait(&r->space, &r->lock);
		r->tail_seen = atomic_load(&r->tail);
	}
	atomic_store(&r->writer_waiting, 0);
	pthread_mutex_unlock(&r->lock);
}

void *ring_reserve(struct ring *r, size_t len)
{
	size_t need = RING_ALIGN_UP(len);

	if (len < RING_HDR || len > r->max_rec)
		die("ring: record of %zu bytes (limit %zu)", len, r->max_rec);
	if (r->wneed != 0)
		die("ring: reservation already in progress");
	/* The record and the end word behind it. */
	if (!have_space(r, need + RING_END)) {
		r->tail_seen = atomic_load_explicit(&r->tail, memory_order_acquire);
		if (!have_space(r, need + RING_END))
			wait_space(r, need + RING_END);
	}
	r->woff = r->wpos & r->mask;
	r->wneed = need;
	r->wlen = len;
	return r->buf + r->woff;
}

void ring_commit(struct ring *r)
{
	unsigned char *p = r->buf + r->woff;
	size_t end = r->woff + r->wneed;

	if (r->wneed == 0)
		die("ring: commit without a reservation");
	memset(p + r->wneed, 0, RING_END);
	if (end + RING_END > r->size) {
		/* Whatever went past the end of the buffer belongs at its
		 * start. */
		memcpy(r->buf, r->buf + r->size, end + RING_END - r->size);
		r->ws.wraps++;
	}
	store_len(p, (uint16_t)r->wlen);
	r->wpos += r->wneed;
	r->ws.records++;
	r->ws.bytes += r->wneed;
	r->wneed = 0;
	if (++r->since_flush >= r->batch)
		ring_flush(r);
}

/* ---- reader ---- */

void ring_release(struct ring *r)
{
	if (r->rrel == r->rpos)
		return;
	r->rrel = r->rpos;
	r->rs.releases++;
	/* Sequentially consistent: pairs with writer_waiting in wait_space(). */
	atomic_store(&r->tail, r->rpos);
	if (atomic_load(&r->writer_waiting) != 0) {
		pthread_mutex_lock(&r->lock);
		pthread_cond_signal(&r->space);
		pthread_mutex_unlock(&r->lock);
	}
}

int ring_readable(struct ring *r)
{
	return load_len(r->buf + (r->rpos & r->mask), __ATOMIC_SEQ_CST) != 0;
}

const struct ring_rec *ring_peek(struct ring *r)
{
	size_t off = r->rpos & r->mask;
	uint16_t len = load_len(r->buf + off, __ATOMIC_ACQUIRE);

	if (len == 0) {
		r->rs.empty++;
		return NULL;
	}
	if (len < RING_HDR || len > r->max_rec)
		die("ring: bad record length %u at offset %zu", len, off);
	return (const struct ring_rec *)(const void *)(r->buf + off);
}

void ring_consume(struct ring *r, const struct ring_rec *rec)
{
	size_t n = RING_ALIGN_UP(rec->len);

	r->rpos += n;
	r->rs.records++;
	r->rs.bytes += n;
	if (r->rpos - r->rrel >= r->release_every)
		ring_release(r);
}
