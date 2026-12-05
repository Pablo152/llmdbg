/* dict.h - word dictionary for payload text
 *
 * Text payloads are coded as a sequence of operations:
 *
 *   0x00-0x7f  LIT  (op + 1) bytes follow, copied as they are
 *   0x80-0xbf  NEW  ((op & 0x3f) + 1) bytes follow: a word, which is also
 *                   entered into the dictionary
 *   0xc0-0xff  REF  the word in dictionary entry ((op & 0x3f) << 8 | next byte)
 *
 * Writer and reader each keep a dictionary and enter the same words in the
 * same order, so their entries stay the same without ever being sent.  New
 * words go into the entries in turn, the oldest being replaced once all are
 * in use.
 */
#ifndef DICT_H
#define DICT_H

#include <stddef.h>
#include <stdint.h>

#define DICT_SIZE	256u
#define DICT_HASH	512u
#define DICT_WORD_MIN	3u
#define DICT_WORD_MAX	24u
#define DICT_NONE	0xffffu

struct dict {
	uint32_t next;			/* entry the next new word goes into */
	uint32_t filled;		/* entries in use */
	uint64_t words;			/* words entered so far */
	uint16_t head[DICT_HASH];	/* per hash: most recent entry, chained */
	uint16_t chain[DICT_SIZE];
	uint8_t len[DICT_SIZE];
	char text[DICT_SIZE][DICT_WORD_MAX];

	uint16_t recent;		/* writer: entry of the last word found */

	uint64_t refs;			/* writer statistics */
	uint64_t news;
	uint64_t literal_bytes;
};

void dict_init(struct dict *d);
int dict_find(const struct dict *d, const char *w, size_t n);
unsigned dict_enter(struct dict *d, const char *w, size_t n);

/* Worst-case coded size of n bytes. */
size_t dict_bound(size_t n);

/* Code n bytes of text into out (dict_bound(n) bytes); returns the coded
 * length. */
size_t dict_encode(struct dict *d, const unsigned char *in, size_t n,
		   unsigned char *out);

/* Decode; returns the decoded length, or -1 if the coded data is damaged or
 * does not fit in cap bytes. */
long dict_decode(struct dict *d, const unsigned char *in, size_t n,
		 unsigned char *out, size_t cap);

#endif
