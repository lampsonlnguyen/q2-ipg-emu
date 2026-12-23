//! Wall-clock time in the device's zone, from the C library.
use std::os::raw::{c_char, c_int, c_long};

#[repr(C)]
struct Tm {
    sec: c_int,
    min: c_int,
    hour: c_int,
    mday: c_int,
    mon: c_int,
    year: c_int,
    wday: c_int,
    yday: c_int,
    isdst: c_int,
    gmtoff: c_long,
    zone: *const c_char,
}

extern "C" {
    fn localtime_r(time: *const c_long, out: *mut Tm) -> *mut Tm; // time_t is a long on glibc
}

/// `sec, min, hour, mday, mon0, year_since_1900` of `secs` since 1970.
pub fn fields(secs: u64) -> [u32; 6] {
    let time = secs as c_long;
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime_r(&time, &mut tm) }.is_null() {
        return [0, 0, 0, 1, 0, 70];
    }
    [tm.sec, tm.min, tm.hour, tm.mday, tm.mon, tm.year].map(|v| v as u32)
}

#[test]
fn known_day() {
    let f = fields(1_766_448_000 + 12 * 3600); // 2025-12-23 12:00 UTC, give or take a zone
    assert_eq!((f[4], f[5]), (11, 125));
}
