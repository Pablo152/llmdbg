#ifndef LOGSTAT_NORMALIZE_H
#define LOGSTAT_NORMALIZE_H

#include <stddef.h>

/*
 * Reduces a request target to the endpoint it addresses, so that requests
 * for /api/v1/users/17 and /api/v1/users/42?x=1 are counted together:
 *
 *   - the query string and fragment are dropped;
 *   - percent-escapes of unreserved characters are decoded;
 *   - repeated slashes are collapsed and a trailing slash is removed;
 *   - a path segment made only of digits becomes ":id";
 *   - a UUID or a hex string of 24 or more digits becomes ":hex".
 *
 * Writes a NUL-terminated result of at most cap-1 bytes and returns its
 * length.  An absolute-form target ("http://host/path") is reduced to its
 * path first.
 */
size_t normalize_target(const char *target, char *out, size_t cap);

#endif
