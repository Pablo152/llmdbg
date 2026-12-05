// Dense table of records addressed by a small integer id.
//
// Records are kept contiguous so that the per-tick sweeps over all records
// (throttle accounting, end-of-day processing) walk one array. Lookup by id
// goes through an index; add and remove are O(1).
#pragma once

#include <cstddef>
#include <cstdint>
#include <unordered_map>
#include <utility>
#include <vector>

template <class T>
class IdTable {
public:
    using Id = uint32_t;

    explicit IdTable(size_t capacity)
    {
        items_.reserve(capacity);
        ids_.reserve(capacity);
        index_.reserve(capacity);
    }
    IdTable(const IdTable&) = delete;
    IdTable& operator=(const IdTable&) = delete;

    template <class... Args>
    T& add(Id id, Args&&... args)
    {
        index_[id] = items_.size();
        ids_.push_back(id);
        items_.emplace_back(std::forward<Args>(args)...);
        return items_.back();
    }

    T* find(Id id)
    {
        auto it = index_.find(id);
        return it == index_.end() ? nullptr : &items_[it->second];
    }
    const T* find(Id id) const
    {
        auto it = index_.find(id);
        return it == index_.end() ? nullptr : &items_[it->second];
    }
    bool contains(Id id) const { return index_.count(id) != 0; }

    bool remove(Id id)
    {
        auto it = index_.find(id);
        if (it == index_.end())
            return false;
        size_t slot = it->second;
        size_t last = items_.size() - 1;
        index_.erase(it);
        if (slot != last) {
            items_[slot] = std::move(items_[last]);
            ids_[slot] = ids_[last];
            index_[ids_[slot]] = slot;
        }
        items_.pop_back();
        ids_.pop_back();
        return true;
    }

    void clear()
    {
        items_.clear();
        ids_.clear();
        index_.clear();
    }

    size_t size() const { return items_.size(); }
    bool empty() const { return items_.empty(); }
    size_t capacity() const { return items_.capacity(); }
    Id id_at(size_t i) const { return ids_[i]; }
    T& at(size_t i) { return items_[i]; }
    const T& at(size_t i) const { return items_[i]; }

    typename std::vector<T>::iterator begin() { return items_.begin(); }
    typename std::vector<T>::iterator end() { return items_.end(); }
    typename std::vector<T>::const_iterator begin() const { return items_.begin(); }
    typename std::vector<T>::const_iterator end() const { return items_.end(); }

private:
    std::vector<T> items_;
    std::vector<Id> ids_;
    std::unordered_map<Id, size_t> index_;
};
