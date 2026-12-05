// Call detail records as exported by the switch (format HTCDR, version 1).
//
// File:   "HTCDR1" 00 00                         magic
//         u32 block count, u32 record count       (big-endian)
//         blocks
// Block:  u32 stored size, u32 raw size, u32 CRC-32 of the raw bytes
//         stored bytes: the raw block, compressed (lz.h)
// Raw block, BER with definite lengths and one-octet tags:
//   61 Block {                        [APPLICATION 1]
//     80 blockNumber   INTEGER
//     81 baseTime      INTEGER         seconds since 2000-01-01 00:00:00
//     82 firstSequence INTEGER         record number of the first record
//     A3 records       SEQUENCE OF Record }
//   30 Record {
//     80 callingNumber AddressString   the subscriber's own number
//     81 startDelta    INTEGER         seconds since the previous record's
//                                      start (the base time for the first)
//     82 duration      INTEGER         seconds
//     83 calledNumber  AddressString
//     84 visited       IA5String       ISO country, only for calls made abroad }
// AddressString: one octet nature of address (0x91: international, E.164),
// then the digits in TBCD (two per octet, first digit in the low nibble,
// an odd count padded with F).
#pragma once

#include "clock.h"

#include <string>
#include <vector>

class CustomerBook;
class NumberPlan;

struct CallRecord {
    long long seq;           // record number assigned by the switch
    int block;               // block of the CDR file
    std::string customer;    // customer id, or "" when the calling number is unknown
    std::string calling;     // calling number, E.164
    Timestamp start;
    int64_t duration;        // seconds
    std::string number;      // called number, E.164
    std::string visited;     // ISO country code when the call was made abroad
};

bool load_calls(const std::string &path, const NumberPlan &plan, const CustomerBook &book,
                std::vector<CallRecord> *out, std::string *err);
