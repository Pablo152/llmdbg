#include "builder.h"
#include "csv.h"
#include "record.h"
#include "report.h"
#include "roster.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

namespace {

void usage()
{
    std::fprintf(stderr,
                 "usage: orgchart [--depth N] [--top N] [--as-of YYYY-MM-DD] EXPORT.csv\n"
                 "\n"
                 "Builds the reporting tree from an HR export and prints an organisation\n"
                 "report. Exit status: 0 ok, 1 usage, 2 bad input, 3 self-check failed.\n");
}

bool parseInt(const char* s, int& out)
{
    char* end = nullptr;
    long v = std::strtol(s, &end, 10);
    if (*s == '\0' || *end != '\0' || v < 0 || v > 1000)
        return false;
    out = static_cast<int>(v);
    return true;
}

void heading(const char* title)
{
    std::printf("\n%s\n", title);
    for (size_t i = 0; i < std::strlen(title); ++i)
        std::putchar('-');
    std::putchar('\n');
}

int load(const char* path, Roster& roster)
{
    std::ifstream in(path, std::ios::binary);
    if (!in) {
        std::fprintf(stderr, "orgchart: cannot open %s\n", path);
        return 2;
    }

    CsvReader csv(in);
    RecordParser parser;
    OrgBuilder builder(roster);
    std::vector<std::string> fields;
    std::string err;
    int rows = 0;

    if (!csv.next(fields) || !parser.setHeader(fields, err)) {
        std::fprintf(stderr, "orgchart: %s: bad header: %s\n", path,
                     err.empty() ? "empty file" : err.c_str());
        return 2;
    }

    while (csv.next(fields)) {
        if (!csv.error().empty()) {
            std::fprintf(stderr, "orgchart: %s:%d: %s\n", path, csv.line(), csv.error().c_str());
            return 2;
        }
        Record rec;
        if (!parser.parse(fields, csv.line(), rec, err) || !builder.add(rec, err)) {
            std::fprintf(stderr, "orgchart: %s:%d: %s\n", path, csv.line(), err.c_str());
            return 2;
        }
        ++rows;
    }

    if (!builder.finish(err)) {
        std::fprintf(stderr, "orgchart: %s: %s\n", path, err.c_str());
        return 2;
    }
    std::printf("Loaded %d rows from %s\n", rows, path);
    return 0;
}

} // namespace

int main(int argc, char** argv)
{
    ReportOptions opts;
    const char* path = nullptr;

    for (int i = 1; i < argc; ++i) {
        const char* a = argv[i];
        if (std::strcmp(a, "--depth") == 0 && i + 1 < argc) {
            if (!parseInt(argv[++i], opts.treeDepth)) {
                usage();
                return 1;
            }
        } else if (std::strcmp(a, "--top") == 0 && i + 1 < argc) {
            if (!parseInt(argv[++i], opts.topManagers)) {
                usage();
                return 1;
            }
        } else if (std::strcmp(a, "--as-of") == 0 && i + 1 < argc) {
            if (!Date::parse(argv[++i], opts.asOf)) {
                std::fprintf(stderr, "orgchart: bad date '%s'\n", argv[i]);
                return 1;
            }
        } else if (a[0] == '-' && a[1] != '\0') {
            usage();
            return 1;
        } else if (!path) {
            path = a;
        } else {
            usage();
            return 1;
        }
    }
    if (!path) {
        usage();
        return 1;
    }

    Roster roster;
    if (int rc = load(path, roster))
        return rc;

    if (!opts.asOf.valid()) {
        // Default to the most recent hire date in the file so that reruns of
        // the same export give the same tenure figures.
        for (const Employee& e : roster.all())
            if (e.hired.valid() && (!opts.asOf.valid() || opts.asOf < e.hired))
                opts.asOf = e.hired;
    }

    Report report(roster, opts);

    heading("Summary");
    report.summary(stdout);
    heading("Organisation");
    report.tree(stdout);
    heading("Departments");
    report.departments(stdout);
    heading("Span of control");
    report.spans(stdout);
    std::printf("\n");
    bool ok = report.selfCheck(stdout);
    std::fflush(stdout);
    return ok ? 0 : 3;
}
