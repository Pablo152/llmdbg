/*
 * decode.c - record bodies converted to host structures.
 *
 * Each decoder copies the fixed part of the body into the wire structure,
 * converts it to host order if needed and checks it before using it.
 * Return values: 0 = ok, -1 = record unusable.
 */
#include <inttypes.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

#include "decode.h"
#include "gnss.h"
#include "gtime.h"

/* Plausible ranges */
#define MIN_WEEK 2000		/* 2018 */
#define MAX_WEEK 2600		/* 2029 */
#define MIN_PR 1.5e7
#define MAX_PR 5.0e7

static int check_time(u16 week, u32 tow_ms)
{
	return week >= MIN_WEEK && week <= MAX_WEEK && tow_ms < WEEK_MS;
}

int decode_station(const struct xrb_rec *rec, struct station_info *si)
{
	struct xrb_station w;
	int i;

	if (rec->partial || rec->len < sizeof w)
		return -1;
	memcpy(&w, rec->body, sizeof w);
	if (rec->swapped)
		xrb_station_swap(&w);
	if (!check_time(w.week, w.tow_start_ms) || w.interval_ms == 0)
		return -1;

	memset(si, 0, sizeof *si);
	field_str(si->marker, sizeof si->marker, w.marker, sizeof w.marker);
	field_str(si->number, sizeof si->number, w.number, sizeof w.number);
	field_str(si->receiver, sizeof si->receiver, w.receiver, sizeof w.receiver);
	field_str(si->rx_serial, sizeof si->rx_serial, w.rx_serial, sizeof w.rx_serial);
	field_str(si->firmware, sizeof si->firmware, w.firmware, sizeof w.firmware);
	field_str(si->antenna, sizeof si->antenna, w.antenna, sizeof w.antenna);
	field_str(si->radome, sizeof si->radome, w.radome, sizeof w.radome);
	for (i = 0; i < 3; i++) {
		si->approx[i] = w.approx[i];
		si->ant_delta[i] = w.ant_delta[i];
	}
	si->interval_ms = w.interval_ms;
	si->week = w.week;
	si->tow_start_ms = w.tow_start_ms;
	si->duration_s = w.duration_s;
	si->systems = w.systems;
	si->elev_mask = w.elev_mask;
	return 0;
}

void epoch_init(struct epoch *ep)
{
	memset(ep, 0, sizeof *ep);
}

void epoch_free(struct epoch *ep)
{
	free(ep->obs);
	epoch_init(ep);
}

static int obs_valid(const struct xrb_obs *o)
{
	const struct sys_info *si = sys_get(o->sys);

	if (!si || !sat_valid(o->sys, o->prn) || o->sig >= si->nsig)
		return 0;
	if ((o->flags & XRB_OF_PR) && (o->pr < MIN_PR || o->pr > MAX_PR))
		return 0;
	return 1;
}

/*
 * A partial epoch record still holds valid observations: every whole
 * observation item in the part we have is decoded.
 */
int decode_epoch(const struct xrb_rec *rec, struct epoch *ep)
{
	struct xrb_epoch h;
	struct xrb_obs o;
	const u8 *p;
	u32 avail, n, i, j;
	u8 seen[NSAT_ALL];

	if (rec->len < sizeof h)
		return -1;
	memcpy(&h, rec->body, sizeof h);
	if (rec->swapped)
		xrb_epoch_swap(&h);
	if (!check_time(h.week, h.tow_ms))
		return -1;
	if (rec->full_len != sizeof h + (u32)h.nobs * sizeof o)
		return -1;

	avail = (rec->len - (u32)sizeof h) / (u32)sizeof o;
	n = MIN((u32)h.nobs, avail);
	if (n > ep->cap) {
		ep->cap = MAX(n, 2 * ep->cap);
		ep->obs = xrealloc(ep->obs, ep->cap * sizeof *ep->obs);
	}

	ep->t = gps_ms(h.week, h.tow_ms);
	ep->flags = h.flags;
	ep->nsat = h.nsat;
	ep->nobs_rec = h.nobs;
	ep->partial = rec->partial;
	ep->clk_bias = h.clk_bias;
	ep->clk_drift = h.clk_drift;
	ep->dropped = 0;

	memset(seen, 0, sizeof seen);
	p = rec->body + sizeof h;
	for (i = j = 0; i < n; i++, p += sizeof o) {
		struct obs *d = &ep->obs[j];
		int idx;

		memcpy(&o, p, sizeof o);
		if (rec->swapped)
			xrb_obs_swap(&o);
		if (!obs_valid(&o)) {
			ep->dropped++;
			continue;
		}
		/* one observation per satellite and signal */
		idx = sat_index(o.sys, o.prn);
		if (seen[idx] & (1u << o.sig)) {
			ep->dropped++;
			continue;
		}
		seen[idx] |= (u8)(1u << o.sig);

		d->sys = o.sys;
		d->prn = o.prn;
		d->sig = o.sig;
		d->flags = o.flags;
		d->cn0 = o.cn0 / 100.0;
		d->lock = o.lock;
		d->pr = (o.flags & XRB_OF_PR) ? o.pr : 0.0;
		d->cp = (o.flags & XRB_OF_CP) ? o.cp / 1000.0 : 0.0;
		j++;
	}
	ep->nobs = (u16)j;
	return 0;
}

int decode_pvt(const struct xrb_rec *rec, struct pvt_fix *fx)
{
	struct xrb_pvt w;
	int i;

	if (rec->partial || rec->len < sizeof w)
		return -1;
	memcpy(&w, rec->body, sizeof w);
	if (rec->swapped)
		xrb_pvt_swap(&w);
	if (!check_time(w.week, w.tow_ms) || w.fix > XRB_FIX_RTK_FIXED)
		return -1;

	fx->t = gps_ms(w.week, w.tow_ms);
	fx->fix = w.fix;
	fx->nsv = w.nsv;
	for (i = 0; i < 3; i++) {
		fx->pos[i] = w.pos[i];
		fx->vel[i] = w.vel[i];
	}
	fx->clk_bias = w.clk_bias;
	fx->pdop = w.pdop / 100.0;
	fx->hacc = w.hacc / 100.0;
	fx->vacc = w.vacc / 100.0;
	if (fx->fix != XRB_FIX_NONE) {
		double r = sqrt(fx->pos[0] * fx->pos[0] + fx->pos[1] * fx->pos[1] +
				fx->pos[2] * fx->pos[2]);

		if (!isfinite(r) || r < 6.2e6 || r > 6.5e6)
			return -1;
	}
	return 0;
}

int decode_status(const struct xrb_rec *rec, struct rx_status *st)
{
	struct xrb_status w;
	int i;

	if (rec->partial || rec->len < sizeof w)
		return -1;
	memcpy(&w, rec->body, sizeof w);
	if (rec->swapped)
		xrb_status_swap(&w);
	if (!check_time(w.week, w.tow_ms))
		return -1;

	st->t = gps_ms(w.week, w.tow_ms);
	st->temp = w.temp / 10.0;
	st->supply = w.supply / 1000.0;
	st->uptime = w.uptime;
	st->ant_current = w.ant_current;
	st->cpu = w.cpu;
	st->flags = w.flags;
	for (i = 0; i < XRB_NSYS; i++) {
		st->ntrk[i] = w.ntrk[i];
		st->trk_mask[i] = w.trk_mask[i];
	}
	return 0;
}

int decode_event(const struct xrb_rec *rec, struct rx_event *ev)
{
	struct xrb_event w;
	u32 n;

	if (rec->partial || rec->len < sizeof w)
		return -1;
	memcpy(&w, rec->body, sizeof w);
	if (rec->swapped)
		xrb_event_swap(&w);
	if (!check_time(w.week, w.tow_ms) || sizeof w + w.text_len > rec->len)
		return -1;

	ev->t = gps_ms(w.week, w.tow_ms);
	ev->code = w.code;
	ev->arg = w.arg;
	n = MIN((u32)w.text_len, (u32)sizeof ev->text - 1);
	field_str(ev->text, sizeof ev->text, (const char *)rec->body + sizeof w, n);
	return 0;
}

void summary_init(struct rx_summary *sum)
{
	memset(sum, 0, sizeof *sum);
	vec_init(&sum->ent, sizeof(struct sum_entry));
}

void summary_free(struct rx_summary *sum)
{
	vec_free(&sum->ent);
}

/* Entries of a partial summary are kept as far as they go. */
int decode_summary(const struct xrb_rec *rec, struct rx_summary *sum)
{
	struct xrb_summary h;
	struct xrb_sument e;
	const u8 *p;
	u32 i, n;

	if (rec->len < sizeof h)
		return -1;
	memcpy(&h, rec->body, sizeof h);
	if (rec->swapped)
		xrb_summary_swap(&h);
	if (!check_time(h.week, h.tow_first_ms) || h.tow_last_ms < h.tow_first_ms)
		return -1;
	if (rec->full_len != sizeof h + (u32)h.nent * sizeof e)
		return -1;

	sum->t_first = gps_ms(h.week, h.tow_first_ms);
	sum->t_last = gps_ms(h.week, h.tow_last_ms);
	sum->nepochs = h.nepochs;
	sum->nobs = h.nobs;
	sum->nent = h.nent;
	sum->partial = rec->partial;
	sum->ent.n = 0;

	n = MIN((u32)h.nent, (rec->len - (u32)sizeof h) / (u32)sizeof e);
	p = rec->body + sizeof h;
	for (i = 0; i < n; i++, p += sizeof e) {
		struct sum_entry *d;

		memcpy(&e, p, sizeof e);
		if (rec->swapped)
			xrb_sument_swap(&e);
		if (!sat_valid(e.sys, e.prn) || !sig_lookup(e.sys, e.sig))
			continue;
		d = vec_push(&sum->ent);
		d->sys = e.sys;
		d->prn = e.prn;
		d->sig = e.sig;
		d->nobs = e.nobs;
	}
	return 0;
}
