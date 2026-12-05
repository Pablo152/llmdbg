// Block decompression for CDR files.  The format is the LZ4 block format:
// a sequence of tokens, each
//
//   token byte     high nibble: literal count, low nibble: match length - 4
//                  (15 in either nibble: more length bytes follow, each added,
//                  until one is not 255)
//   literals
//   offset         2 bytes, little-endian, distance back into the output
//   (more match length bytes)
//
// The last token has only literals.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

// Decompresses |len| bytes at |in| into |*out|, which must come out exactly
// |raw_size| bytes long.  Returns false with a message on malformed input.
bool lz_decompress(const uint8_t *in, size_t len, size_t raw_size, std::vector<uint8_t> *out,
                   std::string *err);
