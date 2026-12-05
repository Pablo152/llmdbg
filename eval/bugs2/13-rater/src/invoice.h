// Monthly invoices: per-customer totals by bucket, monthly caps, and the
// itemised call list.
#pragma once

#include "../lib/bytecode.h"
#include "calls.h"
#include "customers.h"
#include "money.h"
#include "numplan.h"
#include "rating.h"

#include <cstdio>
#include <string>
#include <vector>

struct BucketLine {
    std::string name;
    int calls = 0;
    int64_t seconds = 0;
    Money charged = 0;
    Money cap = -1;          // -1: no cap for this plan and bucket
    Money billed = 0;
};

struct Invoice {
    int customer = -1;
    std::vector<BucketLine> buckets;   // by name
    std::vector<size_t> items;         // indexes into RatingRun::rated, by start time
    int calls = 0;
    int64_t seconds = 0;
    Money charged = 0;
    Money billed = 0;
};

struct InvoiceContext {
    const trl::Program &prog;
    const trl::StrPool &pool;
    const CustomerBook &book;
    const std::vector<CallRecord> &calls;
    const RatingRun &run;
    NumberPlan &plan;
};

// One invoice per customer in book order.
std::vector<Invoice> build_invoices(const InvoiceContext &ctx);

void print_header(FILE *out, const InvoiceContext &ctx, const std::string &period,
                  size_t calls_read);
void print_summary(FILE *out, const InvoiceContext &ctx, const std::vector<Invoice> &invoices);
void print_itemised(FILE *out, const InvoiceContext &ctx, const Invoice &inv);
