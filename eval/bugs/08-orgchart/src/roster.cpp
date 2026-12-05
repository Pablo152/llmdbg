#include "roster.h"

Roster::Roster()
{
    staff_.reserve(64);
    byId_.reserve(64);
}

Employee& Roster::append(int id)
{
    Employee e;
    e.id = id;
    e.index = static_cast<int>(staff_.size());
    staff_.push_back(std::move(e));
    byId_[id] = staff_.back().index;
    return staff_.back();
}

Employee* Roster::find(int id)
{
    auto it = byId_.find(id);
    if (it == byId_.end())
        return nullptr;
    return &staff_[static_cast<size_t>(it->second)];
}

Employee& Roster::findOrReserve(int id)
{
    if (Employee* e = find(id))
        return *e;
    return append(id);
}

Employee& Roster::upsert(const Record& r)
{
    Employee* e = find(r.id);
    if (!e)
        e = &append(r.id);
    e->name = r.name;
    e->title = r.title;
    e->dept = r.dept;
    e->location = r.location;
    e->salary = r.salary;
    e->hired = r.hired;
    e->placeholder = false;
    return *e;
}
