//! Wall-clock helpers shared by every shell and crate.

use crate::insights::LocalDate;

/// Unix time in ms; 0 if the clock is before 1970.
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// `2026-10-23T12:34:56.789Z` (UTC) from Unix milliseconds.
pub fn iso8601_ms(ms: u64) -> String {
    let (y, m, d) = LocalDate((ms / 86_400_000) as i64).ymd();
    let sod = ms / 1000 % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        sod / 3600,
        (sod / 60) % 60,
        sod % 60,
        ms % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_ms_is_utc_with_millis() {
        assert_eq!(iso8601_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601_ms(1_761_222_896_789), "2025-10-23T12:34:56.789Z");
        assert_eq!(iso8601_ms(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso8601_ms(1_793_096_130_123), "2026-10-27T10:15:30.123Z");
    }
}
