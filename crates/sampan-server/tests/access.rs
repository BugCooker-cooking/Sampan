//! Only the user's own browser tab may talk to the server.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn strangers_are_turned_away() {
    let tmp = tempfile::tempdir().unwrap();
    let web = tmp.path().join("web");
    std::fs::create_dir(&web).unwrap();
    std::fs::write(web.join("index.html"), "<p>hello").unwrap();
    std::fs::write(tmp.path().join("secret"), "x").unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_sampan-server"))
        .args([
            "--exit-on-stdin-close",
            "--web",
            web.to_str().unwrap(),
            "--data",
            tmp.path().join("d").to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let mut line = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let (base, token) = line.trim().split_once("/?token=").unwrap();

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let call = |token: &str, extra: Option<(&str, &str)>| {
        let mut request = agent
            .post(format!("{base}/api/call"))
            .header("x-sampan-token", token)
            .header("content-type", "application/json");
        if let Some((name, value)) = extra {
            request = request.header(name, value);
        }
        request
            .send(r#"{"method":"settings.get"}"#)
            .unwrap()
            .status()
            .as_u16()
    };
    assert_eq!(call(token, None), 200);
    assert_eq!(call("wrong", None), 403);
    assert_eq!(call(token, Some(("origin", "http://evil.example"))), 403);
    assert_eq!(call(token, Some(("host", "evil.example"))), 403);

    let get = |path: &str| {
        agent
            .get(format!("{base}{path}"))
            .call()
            .unwrap()
            .status()
            .as_u16()
    };
    assert_eq!(get("/"), 200);
    assert_eq!(get("/api/events?token=wrong"), 403);
    assert_ne!(get("/../secret"), 200);
    assert_ne!(get("/%2e%2e/secret"), 200);
    drop(server.0.stdin.take());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            assert!(status.success(), "server exited with {status}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "server ignored EOF");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
