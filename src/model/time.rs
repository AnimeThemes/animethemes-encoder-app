use anyhow::{Context, Result, ensure};

pub fn parse_time(text: &str) -> Result<f64> {
    let text = text.trim();
    let value = if let Some(n) = text.strip_suffix("ms") {
        n.parse::<f64>()? / 1000.0
    } else if let Some(n) = text.strip_suffix("us") {
        n.parse::<f64>()? / 1_000_000.0
    } else {
        let parts = text.trim_end_matches('s').split(':').collect::<Vec<_>>();
        ensure!(parts.len() <= 3 && !parts.is_empty(), "Invalid time.");
        let mut seconds = 0.0;
        for (index, part) in parts.iter().enumerate() {
            let value: f64 = part.parse().context("Use seconds or HH:MM:SS.mmm.")?;
            ensure!(value >= 0.0 && (index == 0 || value < 60.0), "Invalid time.");
            ensure!(index == parts.len() - 1 || value.fract() == 0.0, "Invalid time.");
            seconds = seconds * 60.0 + value;
        }
        seconds
    };
    ensure!(value.is_finite() && value >= 0.0, "Invalid time.");
    Ok(value)
}

pub fn time_label(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub fn sequence_time(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// Time for FFmpeg commands. Minutes stop at 59 there, so hours are added when
/// needed. Rounding down keeps the start frame in and the end frame out.
pub fn command_time(seconds: f64) -> String {
    let ms = command_milliseconds(seconds);
    let time = format!("{:02}:{:02}.{:03}", ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    if ms < 3_600_000 {
        time
    } else {
        format!("{:02}:{time}", ms / 3_600_000)
    }
}

pub fn command_milliseconds(seconds: f64) -> u64 {
    (seconds.max(0.0) * 1000.0 + 0.001).floor() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_times_keep_the_selected_frames() {
        assert_eq!(command_time(1.0), "00:01.000");
        assert_eq!(command_time(24.172), "00:24.172");
        // A frame between two milliseconds.
        assert_eq!(command_time(24.190_833), "00:24.190");
        assert_eq!(command_time(3662.345), "01:01:02.345");
    }

    #[test]
    fn sequence_timestamps_round_trip() {
        assert_eq!(sequence_time(0.042), "00:00.042");
        assert_eq!(sequence_time(62.345), "01:02.345");
        assert_eq!(sequence_time(3662.345), "61:02.345");
        assert!((parse_time(&sequence_time(3662.345)).unwrap() - 3662.345).abs() < 0.001);
    }
}
