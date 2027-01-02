//! Days and times. "Here" is the time zone of this computer or phone.

use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

pub use jiff::civil::{Date, DateTime};
use jiff::tz::{TimeZone, TimeZoneDatabase};
use jiff::{SignedDuration, Timestamp};

/// The time zone here. jiff keeps what it found for five minutes. A laptop or
/// phone that travels shows its new time at once, so this looks each second.
fn zone() -> TimeZone {
    static FOUND: Mutex<Option<(Instant, TimeZone)>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    match &*found {
        Some((at, zone)) if at.elapsed() < Duration::from_secs(1) => zone.clone(),
        _ => {
            jiff::tz::reset_system_time_zone_cache();
            let zone = find_zone();
            *found = Some((Instant::now(), zone.clone()));
            zone
        }
    }
}

/// jiff goes by `/etc/localtime`. Where an app may not read that, the system
/// says what the zone is called, and where it may not read the system's zones
/// either, there is a copy in the app (on iOS and Windows).
fn find_zone() -> TimeZone {
    #[cfg(windows)]
    if let Some(zone) = without_summer_time() {
        return zone;
    }
    TimeZone::try_system().unwrap_or_else(|e| {
        let by_name = |name: String| TimeZone::get(&name).or_else(|_| TimeZoneDatabase::bundled().get(&name)).ok();
        let named = iana_time_zone::get_timezone().ok().and_then(by_name);
        named.unwrap_or_else(|| {
            static SAID: Once = Once::new();
            SAID.call_once(|| log::warn!("no time zone, so times are in UTC: {e}"));
            TimeZone::UTC
        })
    })
}

/// Windows can be told not to change the clock in summer. jiff only asks it
/// for the name of the zone.
#[cfg(windows)]
fn without_summer_time() -> Option<TimeZone> {
    use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation, TIME_ZONE_ID_INVALID};
    let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: it only writes to `info`, which outlives the call.
    let known = unsafe { GetDynamicTimeZoneInformation(&mut info) } != TIME_ZONE_ID_INVALID;
    if !known || !info.DynamicDaylightTimeDisabled {
        return None;
    }
    let minutes_behind = info.Bias + info.StandardBias;
    Some(TimeZone::fixed(jiff::tz::Offset::from_seconds(-minutes_behind * 60).ok()?))
}

/// What the clock says here.
pub fn now() -> DateTime {
    zone().to_datetime(Timestamp::now())
}

/// Now for the log, "2026-12-28T01:55:53Z". Not the time here, as finding the
/// zone can itself have something to log.
pub fn utc_stamp() -> String {
    format!("{:.0}", Timestamp::now())
}

pub fn today() -> Date {
    now().date()
}

/// What the clock says here at a time (Unix seconds).
pub fn at(unix: i64) -> Option<DateTime> {
    Some(zone().to_datetime(Timestamp::from_second(unix).ok()?))
}

/// The time (Unix seconds) when the clock here says `time`. Where it says so
/// twice in a night the first, and where it skips that hour the one after.
pub fn unix_at(time: DateTime) -> Option<i64> {
    Some(time.to_zoned_datetime(zone()).ok()?.timestamp().as_second())
}

/// The moment of `2026-12-20T18:54:39.1234567Z` or `...+01:00`.
pub fn moment(text: &str) -> Option<Timestamp> {
    text.parse().ok()
}

/// [`moment`] in Unix seconds.
pub fn unix(text: &str) -> Option<i64> {
    // Down, also before 1970.
    Some(moment(text)?.as_nanosecond().div_euclid(1_000_000_000) as i64)
}

/// `2026-12-20T18:54:39Z`.
pub fn text(unix: i64) -> Option<String> {
    Some(Timestamp::from_second(unix).ok()?.to_string())
}

/// The day here at the [`moment`] of `text`.
pub fn day_here(text: &str) -> Option<Date> {
    Some(at(unix(text)?)?.date())
}

/// The date part of a Jellyfin, TMDB or Seerr date
/// ("2026-12-21T00:00:00.0000000Z", "2026-12-21"). Air dates are days of the
/// calendar, so no time zone applies.
pub fn day_of(text: &str) -> Option<Date> {
    Date::strptime("%Y-%m-%d", text.get(..10)?).ok()
}

pub fn date(year: i32, month: u32, day: u32) -> Option<Date> {
    Date::new(year.try_into().ok()?, month.try_into().ok()?, day.try_into().ok()?).ok()
}

/// (year, month, day)
pub fn parts(d: Date) -> (i32, u32, u32) {
    (d.year().into(), d.month().unsigned_abs().into(), d.day().unsigned_abs().into())
}

/// How many days `to` is after `from`.
pub fn days_between(from: Date, to: Date) -> i64 {
    from.duration_until(to).as_hours() / 24
}

/// `by` days after `d`, or before it.
pub fn plus_days(d: Date, by: i32) -> Date {
    d.saturating_add(SignedDuration::from_hours(24 * i64::from(by)))
}

/// "12 Mar 2020".
pub fn long(d: Date) -> String {
    d.strftime("%-d %b %Y").to_string()
}

/// "12 March 2020", where there is room and it stands in a sentence.
pub fn full(d: Date) -> String {
    d.strftime("%-d %B %Y").to_string()
}

/// "18:05".
pub fn clock(at: DateTime) -> String {
    at.strftime("%H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u32, day: u32) -> Date {
        date(year, month, day).unwrap()
    }

    #[test]
    fn times_as_the_servers_write_them() {
        assert_eq!(unix("2026-12-21T10:00:00.1234567Z"), Some(1_797_847_200));
        assert_eq!(unix("2026-12-21T11:00:00+01:00"), Some(1_797_847_200));
        assert_eq!(unix("1969-12-31T23:59:58.5Z"), Some(-2));
        assert_eq!(unix("0001-01-01T00:00:00.0000000Z"), Some(-62_135_596_800), "Jellyfin's \"never\"");
        assert_eq!(["", "soon", "2026-12-21", "2026-02-30T00:00:00Z"].map(unix), [None; 4]);
        assert_eq!(text(1_797_847_200).as_deref(), Some("2026-12-21T10:00:00Z"));
        assert_eq!(text(i64::MAX), None);
    }

    #[test]
    fn the_day_is_what_is_written() {
        for text in ["2026-12-21", "2026-12-21T00:00:00.0000000Z", "2026-12-21T23:59:59-11:00"] {
            assert_eq!(day_of(text), Some(d(2026, 12, 21)));
        }
        assert_eq!(["", "2026", "2026-13-01", "2026-02-29", "é026-12-21"].map(day_of), [None; 5]);
        assert_eq!([date(2024, 2, 29), date(2026, 2, 29), date(99_999, 1, 1), date(2026, 300, 1)].map(|d| d.is_some()), [true, false, false, false]);
    }

    #[test]
    fn days_count_across_months_and_years() {
        assert_eq!(days_between(d(2024, 2, 28), d(2024, 3, 1)), 2);
        assert_eq!(days_between(d(2027, 1, 1), d(2026, 12, 31)), -1);
        assert_eq!((plus_days(d(2026, 12, 31), 1), plus_days(d(2024, 3, 1), -1)), (d(2027, 1, 1), d(2024, 2, 29)));
        assert_eq!((plus_days(d(2026, 1, 1), i32::MAX), plus_days(d(2026, 1, 1), i32::MIN)), (Date::MAX, Date::MIN));
    }

    /// In whatever time zone this runs.
    #[test]
    fn the_clock_here_and_back() {
        for unix in (0..2_000).map(|n| 1_700_000_000 + n * 40_000) {
            let day = at(unix).unwrap().date();
            let noon = day.at(12, 0, 0, 0);
            assert_eq!(at(unix_at(noon).unwrap()), Some(noon));
            let start = unix_at(day.at(0, 0, 0, 0)).unwrap();
            assert!((0..25 * 60 * 60).contains(&(unix - start)));
            assert_eq!(at(start).unwrap().date(), day);
        }
    }

    #[test]
    fn as_people_read_them() {
        assert_eq!((long(d(2020, 3, 2)).as_str(), clock(d(2020, 3, 2).at(8, 5, 59, 0)).as_str()), ("2 Mar 2020", "08:05"));
    }
}
