// Without ENABLE_TIMESAVER everything compiles to nothing, warning-free, and needs no #ifdef.
#define TIMESAVER_IMPLEMENTATION
#include "trace_client.hpp"

#include <cstdint>
#include <cstdio>

static int g_evaluated = 0;
// Not static: a counter that is left out must not make it an unused function either.
double Expensive();
double Expensive() { return ++g_evaluated; }

int main()
{
    const int                       drawCalls = 1250;
    static constexpr const char*    kZone     = "Physics"; // counts as used
    static constexpr const char*    kCounter  = "Draw calls";
    static constexpr std::uint8_t   kRed      = 80;
    const struct {
        unsigned load : 3;
        unsigned red : 8;
    } bits{5, 80};
    timesaver::set_program("Game", "7");
    timesaver::enable_crash_memory();
    timesaver::save_recent();
    if (timesaver::keeps_crash_memory())
        return 1;
    timesaver::disable_crash_memory();
    if (timesaver::start_live() || timesaver::start_file("never.trace") || timesaver::is_connected())
        return 1;
    timesaver::register_thread("Main");
    for (int i = 0; i < 3; ++i) {
        TS_ZONE("Update");
        TS_ZONE(kZone);
        TS_ZONE_COLOR("Render", kRed, 160, 255);
        const timesaver::ThreadScope thread(timesaver::prepare_thread("Audio"));
        TS_COUNTER("Draw calls", drawCalls);
        TS_COUNTER(kCounter, bits.load);
        TS_ZONE_COLOR("Shadows", bits.red, 160, 255);
        TS_COUNTER("Lambda", [] { return Expensive(); }());
        TS_COUNTER("Load", Expensive());
        TS_FRAME();
        TS_FRAME_NAMED("Audio block");
    }
    const timesaver::ZoneGuard guard(timesaver::intern("made at run time"));
    static_cast<void>(guard);
    if (!timesaver::finish() || g_evaluated != 0) {
        std::puts("a counter value was evaluated");
        return 1;
    }
    std::puts("ok");
    return 0;
}
