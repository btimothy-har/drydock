//! The day a plan names a pin by.

use drydock::toolchain_pin::date_of;

#[test]
fn a_pin_is_named_by_the_day_and_month_of_its_packages_in_utc() {
    for (seconds, day) in [
        (0, "1 Jan"),
        (1_798_761_599, "31 Dec"),
        (1_835_308_800, "28 Feb"),
        (1_835_395_200, "29 Feb"),
        (1_835_481_600, "1 Mar"),
    ] {
        assert_eq!(date_of(seconds), day, "{seconds}");
    }
}
