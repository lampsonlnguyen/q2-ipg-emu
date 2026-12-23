//! A stand-in for the `log` crate: the macros the emulator uses, sent to
//! stderr. Off below `Warn` unless `set_max_level` raises it.
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(usize)]
pub enum Level { Error = 1, Warn, Info, Debug, Trace }

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Debug::fmt(self, f) }
}

static MAX: AtomicUsize = AtomicUsize::new(Level::Warn as usize);
/// Lines still allowed: a game that warns every frame must not fill the card.
static LEFT: AtomicUsize = AtomicUsize::new(4000);

pub fn set_max_level(level: Level) { MAX.store(level as usize, Ordering::Relaxed); }
#[inline(always)]
pub fn enabled(level: Level) -> bool { level as usize <= MAX.load(Ordering::Relaxed) }
#[cold]
pub fn write(level: Level, target: &str, args: fmt::Arguments<'_>) {
    if LEFT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok() {
        eprintln!("{level} {target}: {args}");
    }
}

#[macro_export]
macro_rules! log_enabled {
    (target: $t:expr, $l:expr) => { $crate::enabled($l) };
    ($l:expr) => { $crate::enabled($l) };
}
#[macro_export]
macro_rules! log {
    (target: $t:expr, $l:expr, $($a:tt)+) => {{ let l = $l; if $crate::enabled(l) { $crate::write(l, $t, format_args!($($a)+)) } }};
    ($l:expr, $($a:tt)+) => { $crate::log!(target: module_path!(), $l, $($a)+) };
}
#[macro_export]
macro_rules! error { (target: $t:expr, $($a:tt)+) => { $crate::log!(target: $t, $crate::Level::Error, $($a)+) }; ($($a:tt)+) => { $crate::log!($crate::Level::Error, $($a)+) }; }
#[macro_export]
macro_rules! warn { (target: $t:expr, $($a:tt)+) => { $crate::log!(target: $t, $crate::Level::Warn, $($a)+) }; ($($a:tt)+) => { $crate::log!($crate::Level::Warn, $($a)+) }; }
#[macro_export]
macro_rules! info { (target: $t:expr, $($a:tt)+) => { $crate::log!(target: $t, $crate::Level::Info, $($a)+) }; ($($a:tt)+) => { $crate::log!($crate::Level::Info, $($a)+) }; }
#[macro_export]
macro_rules! debug { (target: $t:expr, $($a:tt)+) => { $crate::log!(target: $t, $crate::Level::Debug, $($a)+) }; ($($a:tt)+) => { $crate::log!($crate::Level::Debug, $($a)+) }; }
#[macro_export]
macro_rules! trace { (target: $t:expr, $($a:tt)+) => { $crate::log!(target: $t, $crate::Level::Trace, $($a)+) }; ($($a:tt)+) => { $crate::log!($crate::Level::Trace, $($a)+) }; }
