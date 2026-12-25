use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

fn format_rfc3339(dt: OffsetDateTime) -> String {
    dt.format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn offset_datetime_to_epoch_ms(dt: OffsetDateTime) -> i64 {
    let ms = dt.unix_timestamp_nanos().div_euclid(1_000_000);
    i64::try_from(ms).unwrap_or(if ms < 0 { i64::MIN } else { i64::MAX })
}

/// Returns the current UTC timestamp in Unix epoch milliseconds.
pub fn now_utc_ms() -> i64 {
    offset_datetime_to_epoch_ms(OffsetDateTime::now_utc())
}

/// Returns the current UTC timestamp formatted as RFC 3339.
pub fn now_utc_rfc3339() -> String {
    format_rfc3339(OffsetDateTime::now_utc())
}

/// Returns the current UTC timestamp as `(epoch_ms, rfc3339)`.
pub fn now_utc_ms_and_rfc3339() -> (i64, String) {
    let now = OffsetDateTime::now_utc();
    (offset_datetime_to_epoch_ms(now), format_rfc3339(now))
}

/// Formats Unix epoch milliseconds as a UTC RFC 3339 timestamp, falling back to `now_utc` if out of range.
pub fn epoch_ms_to_rfc3339(ts_ms: i64) -> String {
    let dt = i128::from(ts_ms)
        .checked_mul(1_000_000)
        .and_then(|nanos| OffsetDateTime::from_unix_timestamp_nanos(nanos).ok())
        .unwrap_or_else(OffsetDateTime::now_utc);
    format_rfc3339(dt)
}

/// Parses an RFC 3339 timestamp string into Unix epoch milliseconds.
pub fn parse_rfc3339_ms(raw: &str) -> Result<i64, time::error::Parse> {
    let dt = OffsetDateTime::parse(raw, &Rfc3339)?;
    Ok(offset_datetime_to_epoch_ms(dt))
}

/// Computes consistent lookback cutoff timestamps (`now - since_ms`) as `(rfc3339_z, epoch_s, epoch_ms)`.
pub fn lookback_utc_timestamps(since_ms: u64) -> (String, i64, i64) {
    let now = OffsetDateTime::now_utc();
    let delta_ms = i64::try_from(since_ms).unwrap_or(i64::MAX);
    let cutoff = now
        .checked_sub(Duration::milliseconds(delta_ms))
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .max(OffsetDateTime::UNIX_EPOCH);
    let cutoff_secs = cutoff.replace_nanosecond(0).unwrap_or(cutoff);
    (
        format_rfc3339(cutoff_secs),
        cutoff.unix_timestamp(),
        offset_datetime_to_epoch_ms(cutoff),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_z_and_offset_rfc3339_and_round_trips_epoch_ms() {
        let z_ms = parse_rfc3339_ms("2026-12-25T11:12:32.123Z").unwrap();
        let offset_ms = parse_rfc3339_ms("2026-12-25T12:12:32.123+01:00").unwrap();
        assert_eq!(z_ms, offset_ms);

        let formatted = epoch_ms_to_rfc3339(z_ms);
        assert!(formatted.ends_with('Z'), "expected UTC Z: {formatted}");
        assert_eq!(parse_rfc3339_ms(&formatted).unwrap(), z_ms);
    }

    #[test]
    fn lookback_clamps_to_unix_epoch_and_formats_whole_seconds() {
        let (rfc, epoch_s, epoch_ms) = lookback_utc_timestamps(u64::MAX);
        assert_eq!(rfc, "1970-01-01T00:00:00Z");
        assert_eq!(epoch_s, 0);
        assert_eq!(epoch_ms, 0);

        let (recent_rfc, recent_s, recent_ms) = lookback_utc_timestamps(1_000);
        assert!(recent_rfc.ends_with('Z'));
        assert!(
            !recent_rfc.contains('.'),
            "expected whole seconds: {recent_rfc}"
        );
        assert_eq!(parse_rfc3339_ms(&recent_rfc).unwrap(), recent_s * 1_000);
        assert!(recent_ms >= recent_s * 1_000);
    }
}
