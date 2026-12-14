//! Exit-code contract of the CLI: 0 PASS, 1 FAIL, 2 bad options or input.
use std::process::Command;

fn run(args: &[&str]) -> i32 {
    Command::new(env!("CARGO_BIN_EXE_sunflower"))
        .args(args)
        .output()
        .unwrap()
        .status
        .code()
        .unwrap()
}

#[test]
fn exit_codes() {
    assert_eq!(run(&["check", "--q", "1.570435863839853"]), 0);
    assert_eq!(run(&["check", "--q", "1.570435863839854"]), 1);
    assert_eq!(run(&["check", "--q", "2.0"]), 1);
    for bad in [
        vec!["check", "--q=2.0"],
        vec!["check", "--q", "2.0_0"],
        vec!["check", "--q", "1.5", "--q", "1.0"],
        vec!["check", "--period", "12", "--q", "2.0"],
        vec!["check", "--nbits", "3"],
        vec!["check", "--bogus", "1"],
        vec!["nonsense"],
    ] {
        assert_eq!(run(&bad), 2, "{bad:?}");
    }
    let dir = std::env::temp_dir().join(format!("sf49a-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dup = dir.join("dup.txt");
    std::fs::write(&dup, "5\n5\n").unwrap();
    assert_eq!(run(&["check", "--masks", dup.to_str().unwrap()]), 2);
    let big = dir.join("big.txt");
    std::fs::write(&big, "99999999\n").unwrap();
    assert_eq!(run(&["check", "--masks", big.to_str().unwrap()]), 2);
    std::fs::remove_dir_all(&dir).ok();
}
