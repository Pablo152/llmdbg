#include "stats.h"

static const uint32_t ttl_limits[TTL_BUCKETS - 1] = {
	60, 300, 900, 3600, 21600, 86400,
};

static const char *const ttl_labels[TTL_BUCKETS] = {
	"<1m", "1-5m", "5-15m", "15-60m", "1-6h", "6-24h", ">1d",
};

void stats_count_ttl(struct cache_stats *st, uint32_t ttl)
{
	unsigned b = 0;

	while (b < TTL_BUCKETS - 1 && ttl >= ttl_limits[b])
		b++;
	st->ttl_hist[b]++;
}

const char *stats_ttl_label(unsigned bucket)
{
	return bucket < TTL_BUCKETS ? ttl_labels[bucket] : "?";
}
