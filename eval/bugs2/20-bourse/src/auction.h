// Auction price determination for call phases.
#pragma once

#include "book.h"

struct AuctionPrice {
    Price px = kNoPrice;
    Qty volume = 0;  // executable at px
    Qty surplus = 0; // buy volume minus sell volume at px
    Qty buy_volume = 0;
    Qty sell_volume = 0;
};

// The price that maximises executable volume; ties are broken by the
// smallest surplus, then by market pressure (highest price if every
// candidate leaves buyers over, lowest if every one leaves sellers over),
// then by the distance to the reference price, then the higher price.
// volume == 0 if the book does not cross.
AuctionPrice determine_auction_price(const Book& book, Price ref);

// Indicative price published during the call phase.
inline AuctionPrice indicative_price(const Book& book, Price ref)
{
    return determine_auction_price(book, ref);
}
