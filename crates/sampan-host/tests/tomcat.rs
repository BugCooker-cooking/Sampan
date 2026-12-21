//! Set SAMPAN_TEST_TOMCAT to a distribution to exercise both launch paths.
mod common;

use common::World;
use sampan_host::{ErrorCode, Event, run::RunState};
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

#[test]
fn keeps_tomcat_options_and_checks_artifacts_before_start() {
    let world = World::open();
    let list = json!([{"kind":"tomcat","id":"web","port":8082,"tomcatHome":"/not-installed","artifact":"../app.war","contextPath":"/demo"}]);
    let configs = world
        .call("run.configure", json!({"list":list,"selected":"web"}))
        .unwrap();
    assert_eq!(configs["list"][0]["contextPath"], "/demo");
    assert_eq!(configs["list"][0]["name"], "Tomcat :8082");
    assert_eq!(
        world.call("run.start", json!({"id":"web"})).unwrap_err().code,
        ErrorCode::Invalid
    );
    assert_eq!(world.call("run.list", json!({})).unwrap(), json!([]));
}

#[test]
fn serves_an_application_and_removes_the_base_after_stop() {
    let Ok(home) = std::env::var("SAMPAN_TEST_TOMCAT") else {
        return;
    };
    let mut world = World::with(&[("app/web & app/index.html", "Sampan from Tomcat")]);
    for debug in [false, true] {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let list = json!([{"kind":"tomcat","id":"web","port":port,"tomcatHome":home,"artifact":"app/web & app","contextPath":"/shop/site"}]);
        world
            .call("run.configure", json!({"list":list,"selected":"web"}))
            .unwrap();
        let run = world
            .call("run.start", json!({"id":"web","debug":debug}))
            .unwrap();
        let id = run["id"].as_u64().unwrap() as u32;
        let end = Instant::now() + Duration::from_secs(25);
        let mut response = String::new();
        while Instant::now() < end {
            if let Ok(mut socket) = TcpStream::connect(("127.0.0.1", port)) {
                socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                socket
                    .write_all(b"GET /shop/site/index.html HTTP/1.0\r\nHost: localhost\r\n\r\n")
                    .unwrap();
                response.clear();
                let _ = socket.read_to_string(&mut response);
                if response.contains("Sampan from Tomcat") {
                    break;
                }
            }
            let runs = world.call("run.list", json!({})).unwrap();
            if runs
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == id && r["state"] == "exited")
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        world.call("run.stop", json!({"run":id})).unwrap();
        world.wait(|e| matches!(e, Event::RunChanged {run} if run.id == id && run.state == RunState::Exited));
        let output = world.call("run.output", json!({"run":id})).unwrap();
        assert!(response.contains("Sampan from Tomcat"), "{response} {output}");
        assert_eq!(
            world.tmp.path().join("cache/tomcat").read_dir().unwrap().count(),
            0
        );
        assert!(!world.root.join("logs").exists());
    }
}
