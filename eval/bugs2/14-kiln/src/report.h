// report.h - what kiln prints before and after a build.
#pragma once

#include "console.h"
#include "executor.h"
#include "graph.h"
#include "store.h"

#include <cstdint>

namespace kiln {

// Header lines printed before the build starts.
void print_header(const Graph& g, Console& con, unsigned jobs, std::uint64_t source_bytes);

// The plan printed by -n.
void print_plan(const Graph& g, Console& con);

// Summary and the list of products with their content hashes.
void print_report(const Graph& g, const Store& store, const BuildSummary& s, Console& con,
                  bool verbose);

} // namespace kiln
