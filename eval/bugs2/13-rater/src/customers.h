// Subscriber master data (customers.csv).
#pragma once

#include <map>
#include <string>
#include <vector>

struct Customer {
    std::string id;
    std::string name;
    std::string number;                 // E.164
    std::string plan;
    std::vector<std::string> options;
    std::vector<std::string> ff;        // friends & family numbers, E.164
};

class CustomerBook {
public:
    static constexpr size_t kMaxFriends = 5;

    bool load(const std::string &path, std::string *err);

    // Index of the customer with this id, or -1.
    int find(const std::string &id) const;
    size_t size() const { return list_.size(); }
    const Customer &at(size_t i) const { return list_[i]; }
    bool is_subscriber(const std::string &e164) const { return numbers_.count(e164) != 0; }
    // Index of the customer whose own number this is, or -1.
    int find_by_number(const std::string &e164) const;

private:
    std::vector<Customer> list_;
    std::map<std::string, int> by_id_;
    std::map<std::string, int> numbers_;
};
