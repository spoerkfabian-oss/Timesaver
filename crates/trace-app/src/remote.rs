//! Controls the program with lines of text and makes screenshots, all without a screen.
//!
//! It uses the standard input and output, so only the program that started it can control it.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use egui::{ColorImage, Key, Modifiers, Pos2, pos2, vec2};

use crate::headless::Headless;
use crate::output;

const HELP: &str = "\
size WIDTH HEIGHT [SCALE] | click \"BUTTON\" | move X Y | click X Y | double-click X Y | \
drag X1 Y1 X2 Y2 | scroll X Y STEPS [SIDEWAYS] | key [Ctrl+|Shift+]NAME | type TEXT | open FILE | before FILE | wait | state | \
save FILE | screenshot FILE.png | quit";

/// The largest side of a screenshot in pixels.
const MAX_SIDE: f32 = 8_192.0;

/// Reads commands until the end or `quit`. Answers each with one line that begins with "ok" or
/// "error".
pub(crate) fn run(input: impl BufRead, mut output: impl Write) -> Result<()> {
    let mut program = Headless::new(vec2(1280.0, 720.0), 1.0);
    for line in input.lines() {
        let line = line.context("the command could not be read")?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "quit" {
            writeln!(output, "ok")?;
            break;
        }
        match execute(&mut program, line) {
            Ok(answer) => writeln!(output, "{}", format!("ok {answer}").trim_end())?,
            Err(error) => {
                let text = format!("{error:#}").replace(['\n', '\r'], " ");
                writeln!(output, "error {text}")?;
            }
        }
        output.flush()?;
    }
    Ok(())
}

fn execute(program: &mut Headless, line: &str) -> Result<String> {
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    match command {
        "help" => return Ok(HELP.to_owned()),
        "size" => {
            let (width, height, scale) = match numbers(rest)?[..] {
                [width, height] => (width, height, 1.0),
                [width, height, scale] => (width, height, scale),
                _ => bail!("size needs a width and a height"),
            };
            let pixels = vec2(width, height) * scale;
            let allowed = 1.0..=MAX_SIDE;
            if scale <= 0.0 || !allowed.contains(&pixels.x) || !allowed.contains(&pixels.y) {
                bail!("the picture must be between 1 and {MAX_SIDE} pixels wide and high");
            }
            program.resize(vec2(width, height), scale);
        }
        "click" if rest.starts_with('"') => {
            let label = rest.trim_matches('"');
            let button = program.button(label);
            let button = button.with_context(|| format!("there is no button \"{label}\""))?;
            program.click(button, 1);
        }
        "click" => program.click(position(rest)?, 1),
        "double-click" => program.click(position(rest)?, 2),
        "move" => program.move_to(position(rest)?),
        "drag" => match numbers(rest)?[..] {
            [x1, y1, x2, y2] => program.drag(pos2(x1, y1), pos2(x2, y2)),
            _ => bail!("drag needs four numbers"),
        },
        "scroll" => match numbers(rest)?[..] {
            [x, y, steps] => program.scroll(pos2(x, y), vec2(0.0, steps)),
            [x, y, steps, sideways] => program.scroll(pos2(x, y), vec2(sideways, steps)),
            _ => bail!("scroll needs a position and a number of steps"),
        },
        "key" => {
            let (modifiers, name) = match rest.split_once('+') {
                Some(("Ctrl", name)) => (Modifiers::CTRL | Modifiers::COMMAND, name),
                Some(("Shift", name)) => (Modifiers::SHIFT, name),
                _ => (Modifiers::NONE, rest),
            };
            let key = Key::from_name(name).with_context(|| format!("unknown key \"{rest}\""))?;
            program.key(modifiers, key);
        }
        "type" => program.write(rest),
        "open" if !rest.is_empty() => {
            program.drop_file(PathBuf::from(rest));
            program.wait();
            if let Some(error) = &program.app.state.error {
                bail!("{error}");
            }
        }
        "before" if !rest.is_empty() => {
            program.app.open_before(PathBuf::from(rest));
            program.wait();
            if let Some(error) = &program.app.state.error {
                bail!("{error}");
            }
        }
        "wait" => program.wait(),
        "save" if !rest.is_empty() => {
            program.app.save(PathBuf::from(rest));
            program.wait();
            if let Some(error) = &program.app.state.error {
                bail!("{error}");
            }
        }
        "state" => return Ok(describe(program)),
        "screenshot" if !rest.is_empty() => save(&program.screenshot(), Path::new(rest))?,
        "open" | "before" | "save" | "screenshot" => bail!("the file name is missing"),
        _ => bail!("unknown command \"{command}\"; send \"help\" to list all"),
    }
    Ok(String::new())
}

fn numbers(text: &str) -> Result<Vec<f32>> {
    let numbers = text.split_whitespace().map(|word| {
        // Larger ones make no sense on a screen, and calculating with them ends at infinity.
        let number = word.parse().ok().filter(|number: &f32| number.abs() <= 1e6);
        number.with_context(|| format!("\"{word}\" is not a number"))
    });
    numbers.collect()
}

fn position(text: &str) -> Result<Pos2> {
    match numbers(text)?[..] {
        [x, y] => Ok(pos2(x, y)),
        _ => bail!("a position needs two numbers, or a button name in quotes"),
    }
}

fn describe(program: &Headless) -> String {
    let state = &program.app.state;
    let title = state.document.as_ref().map(|document| &*document.title);
    let pinned = state.document.as_ref().zip(state.pinned);
    let pinned = pinned.and_then(|(document, id)| {
        let (_, zone) = document.zone(id)?;
        Some(&*document.label(zone.name).text)
    });
    format!(
        "trace={title:?} start_ns={:.0} ns_per_px={:.3} scroll={:.0} pinned={pinned:?} error={:?}",
        state.view.start_ns, state.view.ns_per_px, state.scroll, state.error
    )
}

fn save(image: &ColorImage, path: &Path) -> Result<()> {
    output::create_file(path, true, |file| {
        let [width, height] = image.resolution();
        let mut encoder = png::Encoder::new(file, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        // The picture has no transparent parts, so the kind of transparency does not matter.
        writer.write_image_data(image.as_raw())?;
        writer.finish()?;
        Ok(())
    })
}
