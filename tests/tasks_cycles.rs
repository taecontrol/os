use app::modules::tasks::cycles::Calendar;
use laravel::time::Timestamp;
use laravel::time::civil::date;
use laravel::time::tz::TimeZone;

fn weekly() -> Calendar {
    Calendar::new(7, TimeZone::get("Europe/Madrid").expect("a known zone"))
}

#[test]
fn weekly_cycles_run_monday_to_sunday() {
    let cycle = weekly().containing(date(2026, 12, 10));
    assert_eq!(cycle.starts_on, date(2026, 12, 7));
    assert_eq!(cycle.ends_on, date(2026, 12, 13));
    assert_eq!(weekly().containing(date(2026, 12, 13)), cycle);
    assert_eq!(weekly().containing(date(2026, 12, 14)).starts_on, date(2026, 12, 14));
}

#[test]
fn the_cycle_follows_the_configured_zone_not_utc() {
    let sunday_night_utc: Timestamp = "2026-12-13T23:30:00Z".parse().expect("a timestamp");
    assert_eq!(weekly().current(sunday_night_utc).starts_on, date(2026, 12, 14));
    let utc = Calendar::new(7, TimeZone::UTC);
    assert_eq!(utc.current(sunday_night_utc).starts_on, date(2026, 12, 7));
}

#[test]
fn longer_cycles_tile_from_the_anchor_in_both_directions() {
    let fortnight = Calendar::new(14, TimeZone::UTC);
    assert_eq!(fortnight.containing(date(2024, 1, 14)).starts_on, date(2024, 1, 1));
    assert_eq!(fortnight.containing(date(2024, 1, 15)).starts_on, date(2024, 1, 15));
    assert_eq!(fortnight.containing(date(2023, 12, 31)).starts_on, date(2023, 12, 18));
    let next = fortnight.after(fortnight.containing(date(2024, 1, 3)));
    assert_eq!((next.starts_on, next.ends_on), (date(2024, 1, 15), date(2024, 1, 28)));
}
