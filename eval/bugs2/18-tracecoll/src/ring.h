/* ring.h - single-producer, single-consumer ring of variable-length records
 *
 * The buffer size is a power of two.  Positions are byte counts since the
 * ring was created and never wrap; the offset in the buffer is pos & mask.
 * Records start on RING_ALIGN boundaries and begin with struct ring_rec.
 *
 * There is no shared head index: a record becomes visible when the writer
 * stores its length word, last of all, and the reader polls the length word
 * at its own position.  So that the reader stops after the last record, the
 * writer leaves a zero end word behind every record it commits.
 *
 * Records are contiguous in memory, so both sides use them in place.  The
 * memory given to the ring continues past the buffer (the spill area): a
 * record that would cross the end of the buffer is written on into the
 * spill area, and the part past the end is then copied to the start of the
 * buffer, where positions of the next lap expect it.
 *
 * The reader hands space back in batches (every release_every bytes and
 * when it runs dry); a writer that finds the ring full sleeps until then.
 */
#ifndef RING_H
#define RING_H

#include <pthread.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>

#define RING_ALIGN	4u
#define RING_ALIGN_UP(n) (((size_t)(n) + RING_ALIGN - 1) & ~(size_t)(RING_ALIGN - 1))
#define RING_END	4u		/* size of the end word */
#define RING_MIN_SIZE	4096u
#define RING_MAX_SIZE	(16u << 20)

/* Header of every record.  len is the record's length in bytes, header
 * included; the ring owns it.  type, aux and arg belong to the layer above
 * (type 0 is never used, so a zero word reads as "no record"). */
struct ring_rec {
	uint16_t len;
	uint8_t type;
	uint8_t aux;
	uint32_t arg;
};

#define RING_HDR	sizeof(struct ring_rec)

struct ring_wstats {
	uint64_t records;
	uint64_t bytes;		/* alignment included */
	uint64_t wraps;		/* commits that copied bytes to the start */
	uint64_t flushes;
	uint64_t stalls;	/* the ring was full */
	uint64_t sleeps;
};

struct ring_rstats {
	uint64_t records;
	uint64_t bytes;
	uint64_t releases;
	uint64_t empty;		/* polls that found nothing */
};

struct bell;

struct ring {
	unsigned char *buf;	/* size bytes, then the spill area */
	size_t size;
	size_t mask;
	size_t max_rec;		/* longest record, header included */
	struct bell *bell;

	/* Writer side. */
	_Alignas(64) uint64_t wpos;
	uint64_t tail_seen;
	size_t woff;		/* offset of the reservation in progress */
	size_t wneed;		/* its size, alignment included; 0 if none */
	size_t wlen;
	unsigned batch;		/* ring the bell every batch commits */
	unsigned since_flush;
	struct ring_wstats ws;

	/* Reader side. */
	_Alignas(64) uint64_t rpos;
	uint64_t rrel;		/* last position handed back */
	size_t release_every;
	struct ring_rstats rs;

	_Alignas(64) _Atomic uint64_t tail;	/* handed back by the reader */
	_Alignas(64) _Atomic int writer_waiting;
	pthread_mutex_t lock;
	pthread_cond_t space;
};

/* mem: zeroed, RING_ALIGN aligned; size bytes of buffer and after them the
 * spill area, which must reach as far as anything ring_commit() writes past
 * the end of the buffer for records of up to max_rec bytes. */
void ring_init(struct ring *r, void *mem, size_t size, size_t max_rec,
	       unsigned batch, struct bell *bell);
void ring_destroy(struct ring *r);

/* Writer.  ring_reserve() returns contiguous room for a record of len
 * bytes, header included; the caller fills in everything but the header's
 * len and calls ring_commit(), which publishes it. */
void *ring_reserve(struct ring *r, size_t len);
void ring_commit(struct ring *r);
void ring_flush(struct ring *r);

/* Reader.  ring_peek() returns the next record in place, or NULL if none is
 * committed yet; ring_consume() moves past it. */
const struct ring_rec *ring_peek(struct ring *r);
void ring_consume(struct ring *r, const struct ring_rec *rec);
void ring_release(struct ring *r);
int ring_readable(struct ring *r);

/* Laps completed by the writer. */
uint64_t ring_laps(const struct ring *r);

#endif
