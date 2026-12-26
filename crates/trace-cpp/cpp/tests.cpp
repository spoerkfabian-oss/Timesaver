// C++ test program, run by crates/trace-cpp/tests/cpp.rs:
//   tests encode PATH     fixed definitions and events through the encoder only
//   tests record PATH     four threads with zones and frame marks into a file
//   tests second PATH     a second start_file must not touch the file of the running session
//   tests lost -          threads registered while the output breaks are all let go
//   tests overflow PATH   a buffer of 16 events overflows; zones must stay balanced
//   tests noalloc PATH    recording neither allocates nor frees (file and waiting live session)
//   tests live PORT       streams to a viewer at 127.0.0.1:PORT once it is connected
//   tests reconnect PORT  keeps recording while the viewer hangs up and comes back
//   tests adopt PATH      threads that the program does not start itself use a prepared buffer
//   tests exit PATH       ends without finish(), writes PATH-ü.trace
//   tests crash DIR       dies with crash memory in DIR-ü, after saving a copy of it
//   tests rotate DIR      dies after it has begun many parts
//   tests memory DIR      keeps crash memory without allocating, and ends as it should
//   tests restart PORT    finish() on one thread while another starts the next session
#define TIMESAVER_IMPLEMENTATION
#include "trace_client.hpp"

#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <memory>
#include <new>
#include <string>
#include <thread>
#include <vector>

// ---- Allocation counter ------------------------------------------------------------------------

namespace {
thread_local bool         t_counting = false;
std::atomic<std::size_t>  g_allocations{0};
std::atomic<std::size_t>  g_frees{0};
} // namespace

void* operator new(std::size_t size)
{
    if (t_counting)
        g_allocations.fetch_add(1);
    if (void* p = std::malloc(size == 0 ? 1 : size))
        return p;
    throw std::bad_alloc();
}
void operator delete(void* p) noexcept
{
    if (t_counting && p != nullptr)
        g_frees.fetch_add(1);
    std::free(p);
}
void operator delete(void* p, std::size_t) noexcept { operator delete(p); }

namespace {

int Fail(const char* what)
{
    std::fprintf(stderr, "FAILED: %s\n", what);
    return 1;
}

// ---- encode ------------------------------------------------------------------------------------

class FileOut final : public timesaver::detail::Output {
public:
    explicit FileOut(std::FILE* file) : m_file(file) {}
    bool Write(const std::uint8_t* data, std::size_t size) override
    {
        return std::fwrite(data, 1, size, m_file) == size;
    }

private:
    std::FILE* m_file;
};

std::FILE* Open(const char* path)
{
#if defined(_MSC_VER)
    std::FILE* file = nullptr;
    return fopen_s(&file, path, "wb") == 0 ? file : nullptr;
#else
    return std::fopen(path, "wb");
#endif
}

int Encode(const char* path)
{
    using namespace timesaver::detail;
    std::FILE* file = Open(path);
    if (file == nullptr)
        return Fail("cannot create the file");
    FileOut out(file);
    Encoder encoder(out);
    std::string long_text;
    for (int i = 0; i < 3000; ++i)
        long_text += "\xC3\xBC"; // ü: 6000 bytes, cut at 4096 without splitting a character
    const StringDef strings[] = {
        {0, "Frame", 0},
        {1, "Render", 0x01000000u | (80u << 16) | (160u << 8) | 255u},
        {2, long_text, 0},
    };
    const ThreadDef threads[] = {{0, "Main"}, {1, "Audio"}};
    const Event first[] = {
        {100, kKindZoneBegin, 1, 0.0},
        {150, kKindCounter, 0, 2.5},
        {90, kKindZoneEnd, 0, 0.0}, // out of order
        {1000, kKindFrameMark, 0, 0.0},
    };
    std::vector<Event> many;
    for (std::uint64_t i = 0; i < 100001; ++i)
        many.push_back(Event{2000 + i * 3, kKindFrameMark, 0, 0.0});
    const bool ok = encoder.WriteProgram({long_text, "7"}) && encoder.WriteStrings(strings, 3) && encoder.WriteThreads(threads, 2) &&
                    encoder.WriteEvents(0, 3, first, 4) && encoder.WriteEvents(1, 5, nullptr, 0) &&
                    encoder.WriteEvents(0, 0, many.data(), many.size()) && encoder.Finish(500000);
    std::fclose(file);
    return ok ? 0 : Fail("writing failed");
}

// ---- record ------------------------------------------------------------------------------------

int Record(const char* path)
{
    timesaver::set_program("Never seen");
    timesaver::set_program("Gr\xC3\xBC\xC3\x9F" "e", "1.4");
    if (!timesaver::start_file(path))
        return Fail("start_file");
    if (timesaver::start_file(path))
        return Fail("a second session started");
    std::vector<std::thread> workers;
    for (int worker = 0; worker < 4; ++worker)
        workers.emplace_back([worker] {
            const std::string name = "Worker " + std::to_string(worker);
            timesaver::register_thread(name.c_str());
            const timesaver::Name* job = timesaver::intern(("Job " + std::to_string(worker)).c_str());
            for (int i = 0; i < 10000; ++i) {
                const timesaver::ZoneGuard zone(job);
                TS_FRAME();
            }
        });
    for (std::thread& worker : workers)
        worker.join();
    timesaver::register_thread("Main");
    {
        TS_ZONE_COLOR("Open at the end", 1, 2, 3);
        TS_COUNTER("Load", 0.5);
        if (!timesaver::finish())
            return Fail("finish");
    }
    return 0;
}

// ---- second ------------------------------------------------------------------------------------

long Size(const char* path)
{
    // Not by opening it: Windows does not let two open the file.
    std::error_code error;
    const auto      size = std::filesystem::file_size(path, error);
    return error ? -1 : static_cast<long>(size);
}

int Second(const char* path)
{
    if (!timesaver::start_file(path))
        return Fail("start_file");
    timesaver::register_thread("Main");
    // Until a part of the trace is in the file.
    const auto give_up = std::chrono::steady_clock::now() + std::chrono::seconds(30);
    while (Size(path) < 1) {
        if (std::chrono::steady_clock::now() > give_up)
            return Fail("nothing was written");
        TS_ZONE("Update");
    }
    if (timesaver::start_file(path))
        return Fail("a second session started");
    if (Size(path) < 1)
        return Fail("the second start emptied the file");
    return timesaver::finish() ? 0 : Fail("finish");
}

// ---- lost --------------------------------------------------------------------------------------

/// Takes the header of a trace and a program without a name, and nothing else.
class BrokenOut final : public timesaver::detail::Output {
public:
    bool Write(const std::uint8_t*, std::size_t size) override { return size <= 18; }
};

int Lost()
{
    using namespace timesaver::detail;
    Drainer drainer(std::make_unique<BrokenOut>(), 0, Program{}, [] {});
    Ring*   rings[] = {new Ring(16, 1, 0, "First"), new Ring(16, 1, 1, "Second"), new Ring(16, 1, 2, "Third")};
    for (Ring* ring : rings)
        drainer.Add(ring);
    drainer.Pump(false, std::chrono::steady_clock::now());
    bool all = drainer.Failed();
    for (Ring* ring : rings) {
        // Only this test still owns it; a forgotten thread would still have two owners.
        all = all && ring->refs.load() == 1;
        ring->Release();
    }
    return all ? 0 : Fail("a thread was forgotten");
}

// ---- overflow ----------------------------------------------------------------------------------

int Overflow(const char* path)
{
    timesaver::Config config;
    config.events_per_thread = 16;
    if (!timesaver::start_file(path, config))
        return Fail("start_file");
    timesaver::register_thread("Main");
    for (int i = 0; i < 200000; ++i) {
        TS_ZONE("outer");
        TS_ZONE("middle");
        TS_FRAME();
        TS_ZONE("inner");
    }
    return timesaver::finish() ? 0 : Fail("finish");
}

// ---- noalloc -----------------------------------------------------------------------------------

void RecordALot()
{
    for (int i = 0; i < 1000; ++i) {
        TS_ZONE("Frame work");
        {
            TS_ZONE_COLOR("Physics", 80, 160, 255);
            TS_COUNTER("Load", i);
        }
        TS_FRAME();
    }
}

bool Measure(const char* situation)
{
    g_allocations = 0;
    g_frees       = 0;
    t_counting    = true;
    RecordALot();
    t_counting = false;
    if (g_allocations != 0 || g_frees != 0) {
        std::fprintf(stderr, "FAILED: %s: %zu allocations, %zu frees\n", situation, g_allocations.load(),
                     g_frees.load());
        return false;
    }
    return true;
}

int NoAlloc(const char* path, const char* free_port)
{
    // The counter itself works.
    // `volatile` keeps the compiler from leaving the allocation out, which it may do otherwise.
    t_counting = true;
    int* volatile probe = new int(1);
    delete probe;
    t_counting = false;
    if (g_allocations != 1 || g_frees != 1)
        return Fail("the allocation counter does not count");
    if (!Measure("no session"))
        return 1;
    if (!timesaver::start_file(path))
        return Fail("start_file");
    timesaver::register_thread("Test");
    if (!Measure("recording") || !timesaver::finish() || !Measure("after the session"))
        return 1;
    timesaver::Config small;
    small.events_per_thread = 16;
    if (!timesaver::start_file(path, small))
        return Fail("start_file small");
    timesaver::register_thread("Test");
    if (!Measure("full buffer") || !timesaver::finish())
        return 1;
    if (!timesaver::start_live(static_cast<std::uint16_t>(std::atoi(free_port))))
        return Fail("start_live");
    timesaver::register_thread("Test");
    if (!Measure("waiting for a viewer") || !timesaver::finish())
        return 1;
    return 0;
}

// ---- live --------------------------------------------------------------------------------------

int Live(const char* port)
{
    if (!timesaver::start_live(static_cast<std::uint16_t>(std::atoi(port))))
        return Fail("start_live");
    timesaver::register_thread("Main");
    const auto give_up = std::chrono::steady_clock::now() + std::chrono::seconds(30);
    while (!timesaver::is_connected()) {
        if (std::chrono::steady_clock::now() > give_up)
            return Fail("never connected");
        std::this_thread::yield();
    }
    for (int i = 0; i < 1000; ++i) {
        TS_ZONE("Update");
        TS_ZONE(__func__);
        TS_COUNTER("Voices", 3);
        TS_FRAME();
    }
    return timesaver::finish() ? 0 : Fail("finish");
}

int Reconnect(const char* port)
{
    if (!timesaver::start_live(static_cast<std::uint16_t>(std::atoi(port))))
        return Fail("start_live");
    timesaver::register_thread("Main");
    const auto give_up = std::chrono::steady_clock::now() + std::chrono::seconds(60);
    while (!timesaver::is_connected()) {
        if (std::chrono::steady_clock::now() > give_up)
            return Fail("never connected");
        std::this_thread::yield();
    }
    // The viewer hangs up, then it is back; a long zone begun for the first spans all of it.
    int  seen = 1;
    bool was  = true;
    {
        TS_ZONE("Spans the reconnect");
        while (seen < 3) {
            if (std::chrono::steady_clock::now() > give_up)
                return Fail("no reconnect");
            const bool now = timesaver::is_connected();
            if (now != was) {
                ++seen;
                was = now;
            }
            TS_ZONE("Update");
            TS_FRAME();
            std::this_thread::yield();
        }
    }
    for (int i = 0; i < 100; ++i) {
        TS_ZONE("After");
        TS_FRAME();
    }
    return timesaver::finish() ? 0 : Fail("finish");
}

// ---- adopt -------------------------------------------------------------------------------------

int Adopt(const char* path)
{
    if (timesaver::prepare_thread("Too early") != nullptr)
        return Fail("a token without a session");
    // A session before, so that this thread still holds a buffer that nobody else needs.
    if (!timesaver::start_file(path))
        return Fail("start_file");
    timesaver::register_thread("Main");
    if (!timesaver::finish())
        return Fail("finish");
    g_allocations = 0;
    g_frees       = 0;
    timesaver::Config small; // the buffer of "Tight" overflows below
    small.events_per_thread = 1024;
    if (!timesaver::start_file(path, small))
        return Fail("start_file");
    timesaver::ThreadToken* const token = timesaver::prepare_thread("Audio");
    timesaver::ThreadToken* const other = timesaver::prepare_thread("Tight");
    if (token == nullptr || other == nullptr)
        return Fail("no token");
    const auto callback = [token] {
        const timesaver::ThreadScope thread(token);
        TS_ZONE("Audio block");
        TS_FRAME_NAMED("Audio");
    };
    t_counting = true;
    callback();
    t_counting = false;
    // The sound system may move its callback between threads that go on with other work.
    std::atomic<int> turn{0};
    const auto pool_thread = [&](int self) {
        t_counting = true;
        for (int block = 0; block < 100; ++block) {
            while (turn.load() != self)
                std::this_thread::yield();
            callback();
            turn.store(1 - self);
            TS_ZONE("Not registered"); // outside the callback: recorded nowhere
        }
        t_counting = false;
    };
    std::thread first(pool_thread, 0);
    std::thread second(pool_thread, 1);
    first.join();
    second.join();
    // A registered thread that runs the callback itself goes on under its own name.
    timesaver::register_thread("Main");
    {
        TS_ZONE("Offline");
        t_counting = true;
        callback();
        const timesaver::ThreadScope nothing(nullptr);
        TS_ZONE("Still main");
        t_counting = false;
    }
    if (g_allocations != 0 || g_frees != 0)
        return Fail("adopting allocates or frees");
    {
        // One token inside itself: the end of the outer zone still has its place kept free.
        const timesaver::ThreadScope outer(other);
        TS_ZONE("Outer");
        const timesaver::ThreadScope between(token);
        const timesaver::ThreadScope inner(other);
        for (int i = 0; i < 100000; ++i)
            TS_FRAME();
    }
    return timesaver::finish() ? 0 : Fail("finish");
}

// ---- exit --------------------------------------------------------------------------------------

int ExitWithoutFinish(const char* path)
{
    const std::string file = std::string(path) + "-\xC3\xBC.trace"; // ü: paths are UTF-8 everywhere
    if (!timesaver::start_file(file.c_str()))
        return Fail("start_file");
    timesaver::register_thread("Main");
    TS_FRAME();
    return 0;
}

// ---- crash memory ------------------------------------------------------------------------------

/// How many files with this ending there are, for example ".lock".
std::size_t Files(const char* dir, const char* ending)
{
    std::size_t     count = 0;
    std::error_code error;
    for (const auto& entry : std::filesystem::directory_iterator(timesaver::detail::Utf8Path(dir), error))
        count += entry.path().extension() == ending ? 1u : 0u;
    return count;
}

/// Without a viewer: nobody listens at port 1.
bool StartKeeping(const char* dir)
{
    timesaver::set_program("Crashing", "1");
    timesaver::enable_crash_memory(dir);
    return timesaver::start_live(1) && timesaver::keeps_crash_memory() && timesaver::is_connected();
}

int Crash(const char* start)
{
    // ü as UTF-8: the arguments of a program are not UTF-8 on Windows.
    const std::string folder = std::string(start) + "-\xC3\xBC";
    const char* const dir    = folder.c_str();
    if (!StartKeeping(dir))
        return Fail("no crash memory");
    timesaver::register_thread("Main");
    {
        TS_ZONE("Before");
    }
    TS_ZONE("Hanging");
    timesaver::save_recent();
    // The events are on disk as soon as the copy is there.
    while (Files(dir, ".lock") < 2 || Files(dir, ".trace") < 3)
        std::this_thread::yield();
    std::_Exit(3);
}

int Rotate(const char* dir)
{
    timesaver::detail::g_memoryLimits.span = 1; // every write begins a new part
    if (!StartKeeping(dir))
        return Fail("no crash memory");
    timesaver::register_thread("Main");
    TS_ZONE("Outer");
    const auto part = [&](const char* number) {
        for (const auto& entry : std::filesystem::directory_iterator(timesaver::detail::Utf8Path(dir)))
            if (entry.path().stem().extension() == number)
                return true;
        return false;
    };
    while (!part(".6")) {
        TS_ZONE("Inner");
        std::this_thread::yield();
    }
    std::_Exit(3);
}

int Memory(const char* dir)
{
    if (!StartKeeping(dir))
        return Fail("no crash memory");
    timesaver::register_thread("Main");
    t_counting = true;
    timesaver::save_recent();
    for (int i = 0; i < 1000; ++i) {
        TS_ZONE("Work");
    }
    t_counting = false;
    if (g_allocations != 0 || g_frees != 0)
        return Fail("the hot path allocates or frees");
    // The test looks at the folder now.
    std::puts("running");
    std::fflush(stdout);
    if (std::getchar() == EOF)
        return Fail("no answer");
    if (!timesaver::finish() || timesaver::keeps_crash_memory())
        return Fail("finish");
    timesaver::disable_crash_memory();
    if (!timesaver::start_live(1) || timesaver::keeps_crash_memory() || timesaver::is_connected())
        return Fail("still on");
    if (!timesaver::finish())
        return Fail("finish");
    // Out of memory: the files must outlast the crash that is likely now, but not a proper end.
    const std::size_t          before = Files(dir, ".lock");
    timesaver::detail::Drainer drainer(nullptr, 1, {}, [] {});
    if (!drainer.KeepIn(timesaver::detail::Utf8Path(dir), 1024))
        return Fail("KeepIn");
    drainer.MarkFailed();
    if (Files(dir, ".lock") != before + 1)
        return Fail("lost with the memory");
    drainer.Finish(0);
    return Files(dir, ".lock") == before ? 0 : Fail("left behind");
}

// ---- restart -----------------------------------------------------------------------------------

int Restart(const char* viewer_port)
{
    const auto port = static_cast<std::uint16_t>(std::atoi(viewer_port));
    if (!timesaver::start_live(port))
        return Fail("start_live");
    for (int i = 0; i < 300; ++i) {
        std::thread other([] { timesaver::finish(); });
        // Refused until the old session is finished. Without a pause, to come as early as possible.
        while (!timesaver::start_live(port)) {
        }
        other.join();
        using namespace timesaver::detail;
        if (Phase(g_state.load()) == kFinished)
            return Fail("the new session was finished by the old one");
    }
    return timesaver::finish() ? 0 : Fail("finish");
}

} // namespace

int main(int argc, char** argv)
{
    if (argc < 3)
        return Fail("usage: tests encode|record|second|lost|overflow|noalloc|live|reconnect|adopt|exit|crash|rotate|memory|restart ARG [ARG]");
    const std::string mode = argv[1];
    if (mode == "encode")
        return Encode(argv[2]);
    if (mode == "record")
        return Record(argv[2]);
    if (mode == "second")
        return Second(argv[2]);
    if (mode == "lost")
        return Lost();
    if (mode == "overflow")
        return Overflow(argv[2]);
    if (mode == "noalloc" && argc >= 4)
        return NoAlloc(argv[2], argv[3]);
    if (mode == "live")
        return Live(argv[2]);
    if (mode == "reconnect")
        return Reconnect(argv[2]);
    if (mode == "adopt")
        return Adopt(argv[2]);
    if (mode == "exit")
        return ExitWithoutFinish(argv[2]);
    if (mode == "crash")
        return Crash(argv[2]);
    if (mode == "rotate")
        return Rotate(argv[2]);
    if (mode == "memory")
        return Memory(argv[2]);
    if (mode == "restart")
        return Restart(argv[2]);
    return Fail("unknown mode");
}
