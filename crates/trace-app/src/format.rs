//! Numbers as text for the user.

use crate::language::{decimal, tr, trf};

/// Nanoseconds in a unit that is easy to read.
pub(crate) fn duration(nanoseconds: u64) -> String {
    let value = nanoseconds as f64;
    match nanoseconds {
        0..1_000 => format!("{nanoseconds} ns"),
        1_000..1_000_000 => decimal(format!("{:.1} µs", value / 1e3)),
        1_000_000..1_000_000_000 => decimal(format!("{:.2} ms", value / 1e6)),
        _ => decimal(format!("{:.2} s", value / 1e9)),
    }
}

/// How long ago something was, roughly.
pub(crate) fn ago(seconds: u64) -> String {
    let (count, unit) = match seconds {
        0..60 => return tr!("just now", "gerade eben").to_owned(),
        60..3_600 => (
            seconds / 60,
            tr!(["minute", "minutes"], ["Minute", "Minuten"]),
        ),
        3_600..86_400 => (
            seconds / 3_600,
            tr!(["hour", "hours"], ["Stunde", "Stunden"]),
        ),
        _ => (seconds / 86_400, tr!(["day", "days"], ["Tag", "Tagen"])),
    };
    let unit = if count == 1 { unit[0] } else { unit[1] };
    trf!("{count} {unit} ago", "vor {count} {unit}")
}

/// The size of a file.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        _ => decimal(format!("{:.1} MB", bytes as f64 / 1e6)),
    }
}

/// Names come from other programs. A letter that a terminal would take as a command, or that turns
/// the text around it, becomes a space.
pub(crate) fn harmless(letter: char) -> char {
    match letter {
        '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
        letter if letter.is_control() => ' ',
        letter => letter,
    }
}

/// A name that fits into one line: without line breaks and not endless. The middle is left out,
/// because long names often differ only at the end.
pub(crate) fn one_line(text: &str) -> String {
    const END_CHARS: usize = 60;
    let count = text.chars().count();
    if count <= 2 * END_CHARS {
        return text.chars().map(harmless).collect();
    }
    let start = text.chars().take(END_CHARS);
    let end = text.chars().skip(count - END_CHARS);
    start.chain(['…']).chain(end).map(harmless).collect()
}

/// A counter value: whole numbers without decimals.
pub(crate) fn value(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else if value.abs() >= 0.01 && value.abs() < 1e9 {
        decimal(format!("{value:.2}"))
    } else {
        decimal(format!("{value:.2e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_easy_to_read() {
        let texts = [999, 1_500, 16_670_000, 2_500_000_000].map(duration);
        assert_eq!(texts, ["999 ns", "1.5 µs", "16.67 ms", "2.50 s"]);
    }

    #[test]
    fn ages_and_sizes_are_rough() {
        let texts = [59, 60, 3_599, 3_600, 86_399, 200_000].map(ago);
        let expected = [
            "just now",
            "1 minute ago",
            "59 minutes ago",
            "1 hour ago",
            "23 hours ago",
            "2 days ago",
        ];
        assert_eq!(texts, expected);
        assert_eq!([0, 1, 5_260_000].map(size), ["0 KB", "1 KB", "5.3 MB"]);
    }

    #[test]
    fn names_become_one_short_line() {
        assert_eq!(one_line("Load\nTexture"), "Load Texture");
        assert_eq!(one_line(&"ä".repeat(120)), "ä".repeat(120));
        let long = one_line(&format!("{}Solver", "ä".repeat(1_000)));
        assert_eq!(long.chars().count(), 121);
        assert!(long.ends_with("Solver"));
    }

    #[test]
    fn values_are_short() {
        let texts = [1250.0, -3.0, 30.55, 0.000_12, 1e300].map(value);
        assert_eq!(texts, ["1250", "-3", "30.55", "1.20e-4", "1.00e300"]);
    }
}
