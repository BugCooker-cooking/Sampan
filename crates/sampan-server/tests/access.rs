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
            "--web",
            web.to_str().unwrap(),
            "--data",
            tmp.path().join("d").to_str().unwrap(),
        ])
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
}
