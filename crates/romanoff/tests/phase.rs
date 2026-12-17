use std::process::Command;

fn profile() -> Option<String> {
    match std::env::var("ROMANOFF_C45_PROFILE") {
        Ok(dir) => Some(dir),
        Err(std::env::VarError::NotPresent) => {
            eprintln!("Skipping phase check: ROMANOFF_C45_PROFILE is unset.");
            None
        }
        Err(e) => panic!("Invalid ROMANOFF_C45_PROFILE: {e}"),
    }
}

fn run(args: &[&str], expected: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_romphase"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(expected), "{args:?}: {output:?}");
    if expected == 2 {
        assert!(
            output.stderr.starts_with(b"usage: romphase "),
            "{args:?}: {output:?}"
        );
    }
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn default_grid_passes() {
    let Some(dir) = profile() else { return };
    let stdout = run(&["--data", &dir], 0);
    assert!(stdout.starts_with("S2026c = 141020067608644857/288230376151711744 "));
    assert!(stdout.contains("joint contribution = 2124651384951487622816174855168024877413846632877583/7385239333408817356251508687822340956503265471319636967424 "));
    assert!(stdout.contains("reduction lower bound = 78072331529551348989524609603002945698886533408807697/8688516862833902772060598456261577595886194672140749373440 "));
    assert!(stdout.contains("C45 upper bound = 4250879969546636766919072000412742703541805544230532752623/8688516862833902772060598456261577595886194672140749373440 "));
    assert_eq!(stdout.lines().last(), Some("PASS"));
}

#[test]
fn no_joint_reproduces_original_default() {
    let Some(dir) = profile() else { return };
    let stdout = run(&["--no-joint", "--data", &dir, "--grid", "32768"], 0);
    assert!(!stdout.contains("joint contribution"));
    assert!(stdout.contains("reduction lower bound = 183533801186191882909370695163955654190399162184597027/21100683809739478160718596250920974161437901346627534192640 "));
    assert!(stdout.contains("C45 upper bound = 10323571710760074866768097190073389902958320361264530620893/21100683809739478160718596250920974161437901346627534192640 "));
    assert_eq!(stdout.lines().last(), Some("PASS"));
}

#[test]
fn inflated_joint_fails_before_bound() {
    let Some(dir) = profile() else { return };
    let stdout = run(&["--data", &dir, "--control", "inflate-joint"], 1);
    assert!(!stdout.contains("C45 upper bound"));
    assert_eq!(stdout.lines().last(), Some("FAIL"));
}

#[test]
fn invalid_joint_options() {
    run(&["--data", ".", "--no-joint", "--no-joint"], 2);
    run(
        &["--data", ".", "--no-joint", "--control", "inflate-joint"],
        2,
    );
    run(&["--data", ".", "--control", "drop-joint-weight"], 2);
}

#[test]
fn drop331_fails() {
    let Some(dir) = profile() else { return };
    let stdout = run(&["--data", &dir, "--control", "drop331"], 1);
    assert_eq!(stdout.lines().last(), Some("FAIL"));
}

#[test]
fn unknown_option() {
    run(&["--data", ".", "--unknown", "value"], 2);
}

#[test]
fn missing_data() {
    run(&[], 2);
    run(&["--data"], 2);
}

#[test]
fn invalid_grid() {
    for grid in ["15", "131073", "+16", "16.0", ""] {
        run(&["--data", ".", "--grid", grid], 2);
    }
    run(&["--data", ".", "--grid", "16", "--grid", "16"], 2);
}
