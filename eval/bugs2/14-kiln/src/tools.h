// tools.h - "-t TOOL": inspection commands that do not build anything.
#pragma once

#include "console.h"
#include "graph.h"

#include <string>
#include <vector>

namespace kiln {

// Returns the process exit status.
int run_tool(const std::string& name, const std::vector<std::string>& args, const Graph& g,
             Console& con);

} // namespace kiln
