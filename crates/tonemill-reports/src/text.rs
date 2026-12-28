//! How numbers are written in a text.

use crate::signal::db_of_power;

/// With a true minus sign.
pub(crate) fn signed(value: f64, digits: usize) -> String {
    let text = format!("{:.digits$}", value.abs());
    let is_zero = text.bytes().all(|digit| matches!(digit, b'0' | b'.'));
    if value < 0.0 && !is_zero {
        format!("−{text}")
    } else {
        text
    }
}

/// Whole decibels.
pub(crate) fn level(value: f64) -> String {
    format!("{} dB", signed(value, 0))
}

/// Whole decibels against full scale, for the mean power of a sound. A sine at full scale has 0.
pub(crate) fn whole_level(power: f64) -> String {
    format!("{} dBFS", signed(db_of_power(2.0 * power), 0))
}

/// Decibels up to the next hundredth, as a limit has to be.
pub(crate) fn at_most(value: f64) -> String {
    format!("{} dB", signed((value * 100.0).ceil() / 100.0, 2))
}

/// A share with two digits that say something.
pub(crate) fn percent(value: f64) -> String {
    let digits = if value < 0.1 { 3 } else { 2 };
    format!("{value:.digits$}%")
}

pub(crate) fn milliseconds(value: f64) -> String {
    format!("{value:.0} ms")
}

pub(crate) fn kilohertz(hertz: f64, digits: usize) -> String {
    format!("{:.digits$} kHz", hertz / 1_000.0)
}

pub(crate) fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
