use std::{
    env, fs,
    io::{self, BufRead},
    path::PathBuf,
    thread,
    time::Duration,
};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    match args[0].as_str() {
        "app-server" => codex(&args[1..]),
        "file" => print!("{}", fs::read_to_string(&args[1]).unwrap()),
        "oversize" => print!("{}", "x".repeat(256 * 1024 + 1)),
        "sleep" => thread::sleep(Duration::from_secs(60)),
        "crash" => std::process::exit(9),
        _ => panic!("unexpected fixture mode"),
    }
}

fn codex(args: &[String]) {
    assert_eq!(args, ["-c", r#"cli_auth_credentials_store="file""#]);
    assert!(env::var_os("PATH").is_none());
    assert!(env::var_os("OPENAI_API_KEY").is_none());
    assert!(env::var_os("USERPROFILE").is_none());
    let profile = PathBuf::from(env::var_os("CODEX_HOME").unwrap());
    let payload = fs::read_to_string(profile.join("fixture.json")).unwrap();

    let mut input = io::stdin().lock().lines();
    let init = input.next().unwrap().unwrap();
    assert!(init.contains(r#""id":1"#));
    assert!(init.contains(r#""method":"initialize""#));
    assert!(init.contains(r#""name":"ai-quota-dashboard""#));
    assert!(init.contains(r#""version":"0.1.0""#));
    println!(r#"{{"id":1,"result":{{"userAgent":"fixture"}}}}"#);
    assert!(input
        .next()
        .unwrap()
        .unwrap()
        .contains(r#""method":"initialized""#));
    let read = input.next().unwrap().unwrap();
    assert!(read.contains(r#""id":2"#));
    assert!(read.contains(r#""method":"account/rateLimits/read""#));
    println!(r#"{{"method":"unrelated/notification","params":{{}}}}"#);
    if payload == "auth" {
        println!(
            r#"{{"id":2,"error":{{"code":-32600,"message":"codex account authentication required to read rate limits"}}}}"#
        );
    } else {
        println!(r#"{{"id":2,"result":{payload}}}"#);
    }
    thread::sleep(Duration::from_secs(60));
}
