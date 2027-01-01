//! The texts of the book. A name in quotes is a button or a page of the window; a test checks that
//! it exists.

use super::pictures::{self, Picture};

pub(super) struct Chapter {
    pub(super) title: &'static str,
    pub(super) blocks: &'static [Block],
}

/// A part of a chapter.
pub(super) enum Block {
    Text(&'static str),
    Title(&'static str),
    Steps(&'static [&'static str]),
    Points(&'static [&'static str]),
    Table(&'static [(&'static str, &'static str)]),
    Code(&'static str),
    Picture(&'static Picture),
    /// A button that does what the chapter is about.
    Try(Try),
}

pub(super) enum Try {
    Demo,
    Live,
    Recordings,
}

use Block::{Code, Picture as Show, Points, Steps, Table, Text, Title};

pub(super) const CHAPTERS: &[Chapter] = &[
    Chapter {
        title: "First steps",
        blocks: &[
            Text(
                "Timesaver shows what a program does with its time. A game has about 16 \
                 milliseconds for each picture. If something takes longer, you see a stutter. \
                 Here you find out what it was.",
            ),
            Show(&pictures::TIMELINE),
            Points(&[
                "Time goes from left to right. The ruler at the top shows it.",
                "Each bar is a piece of work. A wide bar took long, a narrow one was quick.",
                "A bar below another one is a part of it: Shadows belongs to Render.",
                "Every thread has its own rows. Threads work at the same time.",
            ]),
            Title("Try it"),
            Steps(&[
                "Click \"Load demo\". You see a pretend game with a few stutters.",
                "Move the mouse over a bar. You see its name and how long it took.",
                "Turn the mouse wheel to zoom, and drag to move.",
                "Click a bar to keep its details at the bottom. Esc lets it go.",
            ]),
            Block::Try(Try::Demo),
        ],
    },
    Chapter {
        title: "Look around",
        blocks: &[
            Table(&[
                ("Mouse wheel", "Zooms around the pointer"),
                ("Drag", "Moves; up and down scrolls the threads"),
                ("Shift + wheel", "Moves to the side"),
                ("Double-click a bar", "Zooms to it"),
                ("Home key", "Shows everything, like \"Show all\""),
            ]),
            Text(
                "A dimmed bar stands for several short ones that would be too narrow to see. \
                 Zoom in and they come apart.",
            ),
            Title("Find something by its name"),
            Steps(&[
                "Click \"Search\", or press Ctrl + F.",
                "Type a part of the name. Everything else fades.",
                "Press Enter for the next hit, Shift + Enter for the one before.",
                "\"Clear\" ends the search, or Esc while you type.",
            ]),
            Title("Make it fit you"),
            Text(
                "\"Settings\" changes the size of everything, how much time the live view shows, \
                 and more. Ctrl and + or − changes the size too.",
            ),
        ],
    },
    Chapter {
        title: "Find a stutter",
        blocks: &[
            Text(
                "The chart at the top has a column for each frame, which is one picture of the \
                 game. All should be about equally high. A red one took much longer than usual: \
                 a stutter.",
            ),
            Show(&pictures::STUTTER),
            Steps(&[
                "Click a red column. The timeline jumps to that frame.",
                "Read the line at the bottom. It says what took longer than in the frames around it.",
                "Click \"Show the cause\" to see that bar.",
                "Click \"Top 10\" to see which work took the most time in this frame.",
                "Hold Shift and click a normal column. Then \"Compare\" shows what was different.",
            ]),
            Title("Set your own limit"),
            Text(
                "\"Limit\" lists every frame that took longer than you allow, also while the \
                 program runs. A game with 60 pictures per second needs 16.7 ms, one with 144 \
                 needs 6.9 ms. Click a row to see that frame.",
            ),
        ],
    },
    Chapter {
        title: "Where the time goes",
        blocks: &[
            Text(
                "These pages are about the selected frame, or the time that you have measured. \
                 With nothing selected they are about the whole recording.",
            ),
            Title("Flame graph"),
            Show(&pictures::FLAME),
            Text(
                "\"Flame graph\" adds up all work with the same name in the same place. The widest bars are worth \
                 a look first. Click one to enlarge it; \"Show everything\" goes back.",
            ),
            Title("Top 10"),
            Text(
                "\"Top 10\" lists the ten names that need the most time themselves. Time that \
                 is spent in the bars below them does not count. So this is where work on the \
                 program pays off.",
            ),
        ],
    },
    Chapter {
        title: "Measure and mark",
        blocks: &[
            Show(&pictures::MARKER),
            Title("Measure"),
            Text(
                "Drag on the ruler, or anywhere with the right mouse button. You see how long \
                 that time is. A click on the ruler or Esc removes it.",
            ),
            Title("Mark a place"),
            Steps(&[
                "Move the mouse to the place and press M.",
                "Type a name and press Enter.",
                "The page \"Markers\" lists all of them. \"Show\" goes to one.",
            ]),
            Text(
                "If you have measured a time or clicked a bar before, M marks all of it. A click \
                 on the coloured box changes the colour.",
            ),
            Text(
                "The markers of a file are kept by themselves, in a small list next to it. Give \
                 both files to somebody who shall see them. \"Save list…\" makes a copy for Excel.",
            ),
        ],
    },
    Chapter {
        title: "Before and after",
        blocks: &[
            Text("Did a change make the program faster? Compare two recordings of it."),
            Show(&pictures::COMPARE),
            Steps(&[
                "Open the newer recording and click \"Before/After\".",
                "Click \"Open earlier recording…\" and choose the older one.",
                "Green became faster, red became slower. Grey is too little to matter.",
            ]),
            Text(
                "It also works the other way round: \"Keep to compare\" remembers what you see \
                 now. Then open or record the newer one.",
            ),
            Points(&[
                "Do the same thing in both recordings, for example walk the same way.",
                "They need not be equally long, because the times are averages.",
            ]),
        ],
    },
    Chapter {
        title: "Watch a program live",
        blocks: &[
            Text(
                "Some programs can show what they do while they run. The program must be built \
                 for that, see the chapter \u{201c}Measure your program\u{201d}.",
            ),
            Show(&pictures::LIVE),
            Steps(&[
                "Click \"Live\". Timesaver waits.",
                "Start your program. It appears by itself.",
                "Click or drag to look at something. The program goes on.",
                "\"Follow\" goes back to the newest moment.",
                "\"Save…\" keeps the recording in a file, \"Stop live\" ends it.",
            ]),
            Text(
                "Are several programs running? Then \"Programs\" lists them, and a click shows \
                 another one. Everything stays on this computer.",
            ),
            Block::Try(Try::Live),
        ],
    },
    Chapter {
        title: "After a crash",
        blocks: &[
            Text(
                "A program can always keep its last 30 to 60 seconds on the disk, even while \
                 Timesaver is closed. If it crashes, you can see what it did last.",
            ),
            Show(&pictures::CRASH),
            Steps(&[
                "Click \"Recordings\". You see which program crashed, and when.",
                "Click a row. The moment before the crash is at the right edge; zoom in there.",
                "\"Save…\" keeps it for good. \"Delete\" removes it.",
            ]),
            Text(
                "The newest 20 crashes stay, older ones go by themselves. Is the list empty? \
                 Then nothing has crashed, or the program does not have this memory switched on.",
            ),
            Block::Try(Try::Recordings),
        ],
    },
    Chapter {
        title: "Measure your program",
        blocks: &[
            Text(
                "This chapter is for whoever writes the program. It has to say what it does: \
                 where a piece of work begins and ends. One such note costs less than a \
                 ten-thousandth of a millisecond.",
            ),
            Title("Rust"),
            Code(
                "trace_client::set_program(\"My game\", \"1.4\");\n\
                 trace_client::enable_crash_memory();\n\
                 let session = trace_client::Session::live()?;\n\
                 session.handle().register_thread(\"Main\");\n\
                 // in the loop:\n\
                 { trace_client::zone!(\"Physics\"); /* work */ }\n\
                 trace_client::frame_mark!();\n\
                 // at the end:\n\
                 session.finish()?;",
            ),
            Title("C++"),
            Code(
                "timesaver::set_program(\"My game\", \"1.4\");\n\
                 timesaver::enable_crash_memory();\n\
                 timesaver::start_live();\n\
                 timesaver::register_thread(\"Main\");\n\
                 // in the loop:\n\
                 { TS_ZONE(\"Physics\"); /* work */ }\n\
                 TS_FRAME();\n\
                 // at the end:\n\
                 timesaver::finish();",
            ),
            Points(&[
                "Always finish at the end. Otherwise it looks like a crash.",
                "C++ records only if ENABLE_TIMESAVER is defined, see cpp/README.md.",
                "Register each thread once, before its loop.",
                "Give your users a switch for the crash memory.",
            ]),
            Text(
                "The whole guide is in the files docs/GUIDE.md and cpp/README.md at \
                 github.com/spoerkfabian-oss/Timesaver.",
            ),
        ],
    },
    Chapter {
        title: "Words",
        blocks: &[Table(&[
            ("Frame", "One picture of a game. 60 per second look smooth."),
            (
                "Audio block",
                "A short piece of sound. If it is late, you hear a click.",
            ),
            ("Zone", "A piece of work with a name. It is one bar."),
            (
                "Thread",
                "A worker in the program. Several work at the same time.",
            ),
            (
                "Counter",
                "A number that changes, for example the memory in use.",
            ),
            ("Own time", "The time of a bar without the bars below it."),
            (
                "Typical",
                "Half of all frames are faster than this, half are slower.",
            ),
            ("Trace", "A recording in a file. Its name ends with .trace."),
            ("ms", "Millisecond. A second has 1000 of them."),
            ("µs", "Microsecond. A millisecond has 1000 of them."),
            ("ns", "Nanosecond. A microsecond has 1000 of them."),
        ])],
    },
    Chapter {
        title: "All keys",
        blocks: &[Table(&[
            ("F1", "This book"),
            ("Home", "Show everything"),
            ("+ and −", "Zoom"),
            ("Arrow keys", "Move; here: turn the pages"),
            ("M", "Mark a place"),
            ("Ctrl + F", "Search"),
            (
                "Enter, Shift + Enter",
                "Next and previous hit of the search",
            ),
            (
                "Esc",
                "Let go of the bar, then of the measured time; close this book",
            ),
            (
                "Shift + click a column",
                "Compare that frame with the selected one",
            ),
        ])],
    },
];
