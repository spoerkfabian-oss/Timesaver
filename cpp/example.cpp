// A pretend game that streams its trace. Start `trace-app live`, then this program
// (built with -DTIMESAVER_ENABLE=ON). Every 3 seconds one frame is slow.
#include "trace_client.hpp"

#include <chrono>
#include <cstdio>
#include <thread>

static void Busy(std::chrono::microseconds duration)
{
    const auto end = std::chrono::steady_clock::now() + duration;
    while (std::chrono::steady_clock::now() < end) {
    }
}

int main()
{
    if (!timesaver::start_live())
        std::puts("Built without ENABLE_TIMESAVER: nothing is recorded.");
    timesaver::register_thread("Main");
    for (int frame = 0; frame < 60 * 20; ++frame) {
        const auto start = std::chrono::steady_clock::now();
        {
            TS_ZONE("Update");
            Busy(std::chrono::milliseconds(2));
        }
        {
            TS_ZONE_COLOR("Render", 80, 160, 255);
            Busy(std::chrono::milliseconds(frame % 180 == 179 ? 40 : 6));
        }
        TS_COUNTER("Draw calls", 1200 + frame % 100);
        TS_FRAME();
        std::this_thread::sleep_until(start + std::chrono::milliseconds(16));
    }
    timesaver::finish();
}
