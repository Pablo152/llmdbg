#include "cardreg.h"
#include "crc32.h"

#include <stdlib.h>
#include <string.h>

/*
 * Card numbers are entered by hand and come with or without blanks and
 * dashes, in either case.  The register uses the bare upper-case form.
 */
int card_normalise(const char *card, char *out, size_t n)
{
    size_t k = 0;

    for (; *card != '\0'; card++) {
        char ch = *card;

        if (ch == ' ' || ch == '-')
            continue;
        if (ch >= 'a' && ch <= 'z')
            ch = (char)(ch - 'a' + 'A');
        if (!((ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9')))
            return -1;
        if (k + 1 >= n)
            return -1;
        out[k++] = ch;
    }
    out[k] = '\0';
    return k >= 8 ? 0 : -1;
}

uint32_t card_key(const char *norm)
{
    return crc32_of(norm, strlen(norm));
}

static int entry_cmp(const void *k, const void *e)
{
    uint32_t key = *(const uint32_t *)k;
    const struct cardreg_entry *ent = e;

    if (key < ent->key)
        return -1;
    return key > ent->key;
}

/*
 * Customers with several premises have their accounts next to each other,
 * so the same card is often looked up twice in a row.
 */
static uint32_t last_key;
static const struct cardreg_entry *last_entry;
static int have_last;

const struct cardreg_entry *cardreg_find(uint32_t key)
{
    if (have_last && key == last_key)
        return last_entry;
    last_entry = bsearch(&key, cardreg_table, (size_t)cardreg_count, sizeof cardreg_table[0],
                         entry_cmp);
    last_key = key;
    have_last = 1;
    return last_entry;
}

/*
 * Look a card up in the register and say whether it counts for period p,
 * i.e. whether it can be used on the first day of the period.  A card still
 * counts for CARD_GRACE_DAYS after its expiry date so that customers have
 * time to renew; a card that only becomes valid during the period counts
 * from the next one.  *w is filled in for every card in the register.
 */
int cardreg_check(const char *card, int cls, const struct period *p, struct card_window *w)
{
    char norm[CARD_LEN];
    const struct cardreg_entry *e;

    if (card_normalise(card, norm, sizeof norm) < 0)
        return CV_UNKNOWN;
    e = cardreg_find(card_key(norm));
    if (e == NULL || e->cls != cls)
        return CV_UNKNOWN;
    w->from = e->from;
    w->valid_to = e->to;
    w->end = e->to + 1 + CARD_GRACE_DAYS;
    if (e->state == CS_CANCELLED)
        return CV_CANCELLED;
    if (p->from < w->from)
        return CV_NOT_YET;
    if (p->from >= w->end)
        return CV_EXPIRED;
    return CV_OK;
}

const char *cover_status_name(int status)
{
    static const char *const names[CV_NSTATUS] = {
        "none", "valid", "not yet valid", "expired", "cancelled", "not in register",
    };

    return status >= 0 && status < CV_NSTATUS ? names[status] : "?";
}
