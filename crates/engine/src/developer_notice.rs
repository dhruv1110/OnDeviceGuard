use std::sync::atomic::{AtomicBool, Ordering};

const NOTICE: &str = concat!(
    "[OnDeviceGuard] We'd love to hear how OnDeviceGuard has helped you!\n",
    "  Share your experience or a testimonial: https://tinyurl.com/ondeviceguard-feedback\n",
    "  Bugs and feature requests: https://github.com/dhruv1110/OnDeviceGuard/issues\n",
    "  Contributions welcome: https://github.com/dhruv1110/OnDeviceGuard\n",
    "  Participation is optional. Please keep confidential details in email."
);

static CLAIMED: AtomicBool = AtomicBool::new(false);

/// Returns the fixed developer notice once per process when the host is in debug mode.
///
/// Language adapters supply their host build mode, independently of the prebuilt
/// Rust binary's profile. False never consumes the notice. This function does not
/// print, access caller content, persist state, or open any URL.
pub fn take_developer_notice(debug_enabled: bool) -> Option<&'static str> {
    claim(debug_enabled, &CLAIMED)
}

fn claim(debug_enabled: bool, claimed: &AtomicBool) -> Option<&'static str> {
    (debug_enabled && !claimed.swap(true, Ordering::Relaxed)).then_some(NOTICE)
}

#[cfg(debug_assertions)]
pub(crate) fn print_once() {
    use std::io::Write;
    if let Some(notice) = take_developer_notice(true) {
        // A closed stderr must not turn an informational notice into SDK failure.
        let _ = writeln!(std::io::stderr().lock(), "{notice}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_hosts_do_not_consume_the_notice() {
        let claimed = AtomicBool::new(false);
        assert_eq!(claim(false, &claimed), None);
        assert_eq!(claim(true, &claimed), Some(NOTICE));
        assert_eq!(claim(true, &claimed), None);
    }

    #[test]
    fn concurrent_initialization_claims_exactly_once() {
        let claimed = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let attempts: Vec<_> = (0..32)
                .map(|_| scope.spawn(|| claim(true, &claimed).is_some()))
                .collect();
            assert_eq!(
                attempts
                    .into_iter()
                    .map(|t| t.join().unwrap())
                    .filter(|shown| *shown)
                    .count(),
                1
            );
        });
    }
}
