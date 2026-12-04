//! The `RUSTC_WRAPPER` of recorded builds: runs rustc, then logs its arguments and CPU time.
//! A compiled program, because starting an interpreter for every crate would add to the timed build.

use std::fs::OpenOptions;
use std::io::Write;
use std::process::{exit, Command};

#[repr(C)]
struct Timeval {
    seconds: i64,
    microseconds: i64,
}

#[repr(C)]
struct Rusage {
    user: Timeval,
    system: Timeval,
    rest: [i64; 14],
}

extern "C" {
    fn getrusage(who: i32, usage: *mut Rusage) -> i32;
}

const RUSAGE_CHILDREN: i32 = -1;

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let status = Command::new(&args[0]).args(&args[1..]).status().expect("rustc did not start");
    let mut usage = Rusage {
        user: Timeval { seconds: 0, microseconds: 0 },
        system: Timeval { seconds: 0, microseconds: 0 },
        rest: [0; 14],
    };
    assert_eq!(unsafe { getrusage(RUSAGE_CHILDREN, &mut usage) }, 0);
    let seconds = |t: &Timeval| t.seconds as f64 + t.microseconds as f64 / 1e6;
    // Cargo also runs rustc to ask what it supports: those are not crates.
    if args.iter().any(|a| a == "--crate-name") && !args.iter().any(|a| a == "___") {
        let log = std::env::var("BENCH_RUSTC_LOG").expect("BENCH_RUSTC_LOG is not set");
        let args: Vec<String> = args[1..].iter().map(|a| json_string(a)).collect();
        let line = format!(
            "{{\"args\": [{}], \"cpu\": {}}}\n",
            args.join(", "),
            seconds(&usage.user) + seconds(&usage.system)
        );
        let mut file = OpenOptions::new().append(true).create(true).open(log).unwrap();
        file.write_all(line.as_bytes()).unwrap();
    }
    exit(status.code().unwrap_or(1));
}
