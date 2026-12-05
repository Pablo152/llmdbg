#pragma once

#include <string>

// Paths inside a project are relative to the project root and use '/'.

// dir + "/" + rel, unless dir is empty or rel is absolute.
std::string joinPath(const std::string& dir, const std::string& rel);

// Removes "." components, empty components and "x/.." pairs. Leading ".."
// components that cannot be resolved are kept. "" and "." become ".".
std::string canonicalPath(const std::string& path);

// "lib/net.o" -> "lib", "net.o" -> "".
std::string dirName(const std::string& path);
std::string baseName(const std::string& path);

// True if root/rel names an existing regular file.
bool fileExists(const std::string& root, const std::string& rel);
