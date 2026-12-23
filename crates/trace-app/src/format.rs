//! Numbers as text for the user.

/// Nanoseconds in a unit that is easy to read.
pub(crate) fn duration(nanoseconds: u64) -> String {
    let value = nanoseconds as f64;
    match nanoseconds {
        0..1_000 => format!("{nanoseconds} ns"),
        1_000..1_000_000 => format!("{:.1} µs", value / 1e3),
        1_000_000..1_000_000_000 => format!("{:.2} ms", value / 1e6),
        _ => format!("{:.2} s", value / 1e9),
    }
}

/// A name that fits into one line: without line breaks and not endless. The middle is left out,
/// because long names often differ only at the end.
pub(crate) fn one_line(text: &str) -> String {
    const END_CHARS: usize = 60;
    let clean = |c: char| if c.is_control() { ' ' } else { c };
    let count = text.chars().count();
    if count <= 2 * END_CHARS {
        return text.chars().map(clean).collect();
    }
    let start = text.chars().take(END_CHARS);
    let end = text.chars().skip(count - END_CHARS);
    start.chain(['…']).chain(end).map(clean).collect()
}

/// A counter value: whole numbers without decimals.
pub(crate) fn value(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else if value.abs() >= 0.01 && value.abs() < 1e9 {
        format!("{value:.2}")
    } else {
        format!("{value:.2e}")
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
