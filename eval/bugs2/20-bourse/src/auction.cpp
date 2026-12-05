#include "auction.h"

#include <algorithm>
#include <cstdlib>
#include <vector>

namespace {

struct Candidate {
    Price px;
    Qty buy;
    Qty sell;
    Qty exec() const { return std::min(buy, sell); }
    Qty surplus() const { return buy - sell; }
};

Qty abs_qty(Qty q)
{
    return q < 0 ? -q : q;
}

Price distance(Price a, Price b)
{
    return a > b ? a - b : b - a;
}

} // namespace

AuctionPrice determine_auction_price(const Book& book, Price ref)
{
    AuctionPrice r;
    const Qty mkt_buy = book.market_queue(Side::Buy).open;
    const Qty mkt_sell = book.market_queue(Side::Sell).open;

    // Bid and ask levels as (price, open) from best to worst.
    std::vector<std::pair<Price, Qty>> bids, asks;
    book.for_each_level(Side::Buy, [&](const Level& l) { bids.emplace_back(l.px, l.open); });
    book.for_each_level(Side::Sell, [&](const Level& l) { asks.emplace_back(l.px, l.open); });

    std::vector<Price> prices;
    for (auto& b : bids)
        prices.push_back(b.first);
    for (auto& a : asks)
        prices.push_back(a.first);
    if (prices.empty()) {
        if (mkt_buy == 0 || mkt_sell == 0 || ref == kNoPrice)
            return r;
        prices.push_back(ref);
    }
    std::sort(prices.begin(), prices.end());
    prices.erase(std::unique(prices.begin(), prices.end()), prices.end());

    // Cumulative volumes: buyers at or above p, sellers at or below p.
    std::vector<Candidate> cand(prices.size());
    {
        Qty cum = mkt_buy;
        size_t bi = 0; // bids are descending
        for (size_t i = prices.size(); i-- > 0;) {
            while (bi < bids.size() && bids[bi].first >= prices[i])
                cum += bids[bi++].second;
            cand[i].px = prices[i];
            cand[i].buy = cum;
        }
    }
    {
        Qty cum = mkt_sell;
        size_t ai = 0; // asks are ascending
        for (size_t i = 0; i < prices.size(); i++) {
            while (ai < asks.size() && asks[ai].first <= prices[i])
                cum += asks[ai++].second;
            cand[i].sell = cum;
        }
    }

    Qty best_exec = 0;
    for (auto& c : cand)
        best_exec = std::max(best_exec, c.exec());
    if (best_exec == 0)
        return r;

    std::vector<Candidate> tied;
    Qty best_surplus = -1;
    for (auto& c : cand) {
        if (c.exec() != best_exec)
            continue;
        Qty s = abs_qty(c.surplus());
        if (best_surplus < 0 || s < best_surplus) {
            best_surplus = s;
            tied.clear();
        }
        if (s == best_surplus)
            tied.push_back(c);
    }

    const Candidate* pick = &tied.front();
    if (tied.size() > 1) {
        bool all_buy = true, all_sell = true;
        for (auto& c : tied) {
            all_buy = all_buy && c.surplus() > 0;
            all_sell = all_sell && c.surplus() < 0;
        }
        if (all_buy) {
            pick = &tied.back();
        } else if (all_sell) {
            pick = &tied.front();
        } else {
            Price anchor = ref == kNoPrice ? tied.front().px : ref;
            for (auto& c : tied) {
                Price d = distance(c.px, anchor), dp = distance(pick->px, anchor);
                if (d < dp || (d == dp && c.px > pick->px))
                    pick = &c;
            }
        }
    }

    r.px = pick->px;
    r.volume = pick->exec();
    r.surplus = pick->surplus();
    r.buy_volume = pick->buy;
    r.sell_volume = pick->sell;
    return r;
}
