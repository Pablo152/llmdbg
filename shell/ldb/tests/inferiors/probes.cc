// C++ inferior of the experiment tests: a method called 60 times on objects with a
// std::string member. w = 1 + i % 4 (15 each of 1..4), names cycle square, wide, tall.
#include <cstdio>
#include <string>
#include <vector>

struct Shape {
    std::string name;
    int w, h;
    __attribute__((noinline)) int area() const { return w * h; }
};

int main() {
    std::vector<Shape> v;
    const char *names[] = {"square", "wide", "tall"};
    for (int i = 0; i < 60; i++)
        v.push_back(Shape{names[i % 3], 1 + i % 4, 2});
    long sum = 0;
    for (auto &s : v)
        sum += s.area();
    std::printf("sum %ld\n", sum);
    return 0;
}
