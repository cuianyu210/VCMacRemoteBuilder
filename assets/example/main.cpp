#include <iostream>
#include <string_view>

int main() {
#if defined(__APPLE__)
    constexpr std::string_view platform = "macOS";
#elif defined(_WIN32)
    constexpr std::string_view platform = "Windows";
#elif defined(__linux__)
    constexpr std::string_view platform = "Linux";
#else
    constexpr std::string_view platform = "unknown";
#endif

#if defined(__x86_64__) || defined(_M_X64)
    constexpr std::string_view arch = "x86_64";
#elif defined(__aarch64__) || defined(_M_ARM64)
    constexpr std::string_view arch = "arm64";
#else
    constexpr std::string_view arch = "unknown";
#endif

    std::cout << "hello from C++20 | platform=" << platform
              << " | arch=" << arch << '\n';
}
