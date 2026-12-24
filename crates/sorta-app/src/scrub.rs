//! Changing the number of an age or a size by dragging beside it, while the files follow.

use sorta_core::conditions::Age;

use crate::builder::Ask;

/// How far the pointer goes for one step, in points.
pub const STEP: f32 = 6.0;

/// The number that an age or a size starts with, such as the 30 of `30 days`.
fn split(text: &str) -> Option<(f32, &str)> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    Some((number.parse().ok()?, unit))
}

pub fn number(ask: Ask, text: &str) -> Option<f32> {
    let counts = matches!(ask, Ask::OlderThan | Ask::NewerThan | Ask::Unused | Ask::LargerThan | Ask::SmallerThan);
    counts.then(|| split(text)).flatten().map(|(number, _)| number)
}

/// The next number up or down. The steps get wider as the number grows, so that 30 days and 500 MB are
/// both a short drag away, and dragging back arrives where it started.
fn next(number: f32, up: bool) -> f32 {
    // Just below a round number counts in the finer steps under it.
    let below = if up { number } else { number - 0.01 };
    let step = match below {
        n if n < 30.0 => 1.0,
        n if n < 100.0 => 5.0,
        n if n < 300.0 => 10.0,
        n if n < 1000.0 => 50.0,
        _ => 100.0,
    };
    let rung = below / step;
    let next = if up { rung.floor() + 1.0 } else { rung.floor() };
    (next * step).max(1.0).min(if up { f32::MAX } else { number })
}

/// The text with the number that is `steps` away from `from`. At no steps it is `from` again.
pub fn stepped(ask: Ask, text: &str, from: f32, steps: i32) -> Option<String> {
    let (now, unit) = split(text)?;
    let number = (0..steps.unsigned_abs()).fold(from, |number, _| next(number, steps > 0));
    if number == now {
        return None;
    }
    let changed = format!("{number}{unit}");
    // An age is written again, because "1 week" turns into "2 weeks".
    match ask {
        Ask::LargerThan | Ask::SmallerThan => Some(changed),
        _ => Some(changed.parse::<Age>().map_or(changed, |age| age.words())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(ask: Ask, text: &str, steps: i32) -> Option<String> {
        stepped(ask, text, number(ask, text)?, steps)
    }

    #[test]
    fn a_number_steps_up_and_down() {
        assert_eq!(walk(Ask::OlderThan, "30 days", 1).as_deref(), Some("35 days"));
        assert_eq!(walk(Ask::OlderThan, "30 days", -1).as_deref(), Some("29 days"));
        assert_eq!(walk(Ask::OlderThan, "1 week", 1).as_deref(), Some("2 weeks"));
        assert_eq!(walk(Ask::OlderThan, "1 week", -3), None);
        assert_eq!(walk(Ask::LargerThan, "100 MB", 2).as_deref(), Some("120 MB"));
        assert_eq!(walk(Ask::LargerThan, "100 MB", -1).as_deref(), Some("95 MB"));
        assert_eq!(walk(Ask::LargerThan, "1.5 GB", 1).as_deref(), Some("2 GB"));
        assert_eq!(walk(Ask::LargerThan, "1.5 GB", -1).as_deref(), Some("1 GB"));
        assert_eq!(walk(Ask::Name, "2024", 1), None);
        assert_eq!(walk(Ask::OlderThan, "soon", 1), None);
    }

    #[test]
    fn dragging_back_arrives_where_it_started() {
        let there = walk(Ask::OlderThan, "20 days", 30).unwrap();
        assert_eq!(stepped(Ask::OlderThan, &there, 20.0, 0).as_deref(), Some("20 days"));
    }
}
