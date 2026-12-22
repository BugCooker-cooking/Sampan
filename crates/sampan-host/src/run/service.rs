//! Consume the existing output stream. Never probe a port, follow a URL or
//! send log text in an event describing the process.
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunIssue {
    AddressInUse,
    JavaVersion,
    ClassPath,
    Dependencies,
}

#[derive(Default)]
pub(super) struct Log {
    partial: String,
    skipped: bool,
}

impl Log {
    pub(super) fn push(
        &mut self,
        text: &str,
        endpoint: &mut Option<String>,
        issue: &mut Option<RunIssue>,
    ) -> bool {
        let mut changed = false;
        for part in text.split_inclusive(['\r', '\n']) {
            let complete = part.ends_with(['\r', '\n']);
            if self.skipped || self.partial.len() + part.len() > 4096 {
                self.skipped = !complete;
                self.partial.clear();
                continue;
            }
            if !complete {
                self.partial.push_str(part);
                break;
            }
            let line = if self.partial.is_empty() {
                part
            } else {
                self.partial.push_str(part);
                &self.partial
            };
            if endpoint.is_none() && (line.contains("started on port") || line.contains("Tomcat ·")) {
                *endpoint = address(line);
                changed |= endpoint.is_some();
            }
            if let Some(diagnostic) = diagnose(line) {
                // Subsequent class loading failures can follow a version mismatch.
                if issue.is_none()
                    || (*issue == Some(RunIssue::ClassPath) && diagnostic == RunIssue::JavaVersion)
                {
                    *issue = Some(diagnostic);
                    changed = true;
                }
            }
            self.partial.clear();
        }
        changed
    }
}

fn diagnose(line: &str) -> Option<RunIssue> {
    if line.contains("Address already in use")
        || line.contains("was already in use")
        || line.contains("Only one usage of each socket address")
    {
        Some(RunIssue::AddressInUse)
    } else if line.contains("UnsupportedClassVersionError")
        || line.contains("Unsupported class file major version")
        || line.contains("invalid target release:")
        || line.contains("release version") && line.contains("not supported")
    {
        Some(RunIssue::JavaVersion)
    } else if line.contains("Could not find or load main class")
        || line.contains("java.lang.ClassNotFoundException:")
        || line.contains("java.lang.NoClassDefFoundError:")
    {
        Some(RunIssue::ClassPath)
    } else if line.contains("Could not resolve dependencies")
        || line.contains("Could not resolve all files for configuration")
        || line.contains("Non-resolvable parent POM")
        || line.contains("Could not transfer artifact")
    {
        Some(RunIssue::Dependencies)
    } else {
        None
    }
}

fn address(line: &str) -> Option<String> {
    static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*m").unwrap());
    static BOOT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"\b(?:Tomcat|Jetty|Undertow|Netty) started on port(?:\(s\))?:?\s+([0-9]{1,5})\b(?: \((https?)\))?"
    ).unwrap()
    });
    let line = ANSI.replace_all(line.trim(), "");
    let (port, scheme, path) = if let Some(addr) = line.strip_prefix("Tomcat · http://127.0.0.1:") {
        let (port, path) = addr.split_at(addr.find('/')?);
        (port, "http", path)
    } else {
        let m = BOOT.captures(&line)?;
        let path = if let Some((_, tail)) = line.split_once("context path") {
            let start = tail.find('\'')? + 1;
            tail[start..].split_once('\'')?.0
        } else {
            ""
        };
        (m.get(1)?.as_str(), m.get(2).map_or("http", |s| s.as_str()), path)
    };
    let port = port.parse::<u16>().ok().filter(|&p| p != 0)?;
    if !path.is_empty()
        && (!path.starts_with('/')
            || path.starts_with("//")
            || path.len() > 512
            || path.contains(['?', '#', '\\'])
            || path.chars().any(char::is_control))
    {
        return None;
    }
    Some(format!(
        "{scheme}://127.0.0.1:{port}{}/",
        path.trim_end_matches('/')
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_only_framework_ports_and_joins_output() {
        let (mut log, mut url, mut issue) = (Log::default(), None, None);
        assert!(!log.push(
            "visit https://example.org\nTomcat started on port(s): \x1b[32m80",
            &mut url,
            &mut issue
        ));
        assert!(log.push(
            "90\x1b[0m (https) with context path '/api'\r\n",
            &mut url,
            &mut issue
        ));
        assert_eq!(url.as_deref(), Some("https://127.0.0.1:8090/api/"));
        assert_eq!(
            address("Tomcat · http://127.0.0.1:8040/sampan/\n").unwrap(),
            "http://127.0.0.1:8040/sampan/"
        );
        assert_eq!(
            address("INFO Netty started on port 80 (http)").unwrap(),
            "http://127.0.0.1:80/"
        );
        assert_eq!(
            address("Tomcat started on port 12345 (http) with context path ''").unwrap(),
            "http://127.0.0.1:12345/"
        );
        for line in [
            "Tomcat started on port 99999",
            "Tomcat started on port 0",
            "Tomcat · http://127.0.0.1:8080@other/path",
            "Jetty started on port 443 (https) with context path '//not-local'",
        ] {
            assert!(address(line).is_none());
        }
        assert!(!log.push(&"a".repeat(8000), &mut url, &mut issue));
        assert!(!log.push("Address already in use\n", &mut url, &mut issue));
        assert!(log.push(
            "Web server failed to start. Port 9090 was already in use.\n",
            &mut url,
            &mut issue
        ));
        assert_eq!(issue, Some(RunIssue::AddressInUse));
        assert!(!log.push("Address already in use\n", &mut url, &mut issue));
        assert_eq!(
            diagnose("Caused by: java.lang.UnsupportedClassVersionError:"),
            Some(RunIssue::JavaVersion)
        );
        assert_eq!(
            diagnose("Could not resolve dependencies for project"),
            Some(RunIssue::Dependencies)
        );
    }
}
