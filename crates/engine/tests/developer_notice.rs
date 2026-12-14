use ondevice_guard_core::{GuardEngine, Limits, take_developer_notice};
use std::process::Command;

// A fresh process exercises the real constructor, stderr sink and shared claim.
// Run this test in both dev and release profiles.
#[test]
fn constructor_output_obeys_profile_and_process_lifetime() {
    const CHILD: &str = "ONDEVICE_GUARD_NOTICE_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        assert!(take_developer_notice(false).is_none());
        std::thread::scope(|scope| {
            for _ in 0..16 {
                scope.spawn(|| {
                    let engine = GuardEngine::new(Limits::default()).unwrap();
                    drop(engine);
                });
            }
        });
        return;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "constructor_output_obeys_profile_and_process_lifetime",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        stderr.matches("[OnDeviceGuard]").count(),
        usize::from(cfg!(debug_assertions)),
        "{stderr}"
    );
    if cfg!(debug_assertions) {
        assert!(stderr.contains("https://tinyurl.com/ondeviceguard-feedback"));
        assert!(stderr.contains("https://github.com/dhruv1110/OnDeviceGuard/issues"));
        assert!(stderr.contains("Participation is optional."));
    } else {
        assert!(stderr.is_empty(), "{stderr}");
    }
}

#[test]
fn opt_out_suppresses_developer_notice_even_in_debug() {
    const CHILD: &str = "ONDEVICE_GUARD_NOTICE_OPTOUT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let engine = GuardEngine::new_with_options(
            Limits::default(),
            ondevice_guard_core::EngineOptions {
                show_developer_notice: false,
            },
        )
        .unwrap();
        drop(engine);
        return;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "opt_out_suppresses_developer_notice_even_in_debug",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.is_empty(), "{stderr}");
}
