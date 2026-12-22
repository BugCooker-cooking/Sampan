//! A request is sent only by spring.request, after an explicit user action.
//! Do not share cookies, proxies or connections with anything else in the IDE.
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::{Duration, Instant};
use ts_rs::TS;
use ureq::http::{Request, header::HeaderName};
use ureq::{Agent, Error};

const MAX_BODY: usize = 1024 * 1024;
const MAX_HEADERS: usize = 32 * 1024;

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SpringRequest {
    method: String,
    url: String,
    headers: String,
    body: String,
    confirmed: bool,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SpringResponse {
    elapsed_ms: u32,
    result: SpringExchange,
}

#[derive(Debug, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
enum SpringExchange {
    Received {
        status: u16,
        headers: String,
        body: String,
        binary: bool,
        truncated: bool,
    },
    Failed {
        reason: SpringFailure,
    },
}

// Never send server-provided error messages, request headers or credentials
// in the URL to the notification/log path.
#[derive(Debug, Serialize, TS, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
enum SpringFailure {
    Url,
    Method,
    Confirmation,
    Header,
    TooLarge,
    Timeout,
    Host,
    Connection,
    Tls,
    Read,
}

impl From<Error> for SpringFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::Timeout(_) => Self::Timeout,
            Error::HostNotFound => Self::Host,
            Error::Tls(_) | Error::Rustls(_) => Self::Tls,
            Error::BadUri(_) => Self::Url,
            _ => Self::Connection,
        }
    }
}

impl SpringRequest {
    pub fn send(self) -> SpringResponse {
        let started = Instant::now();
        let result = self
            .exchange()
            .unwrap_or_else(|reason| SpringExchange::Failed { reason });
        SpringResponse {
            elapsed_ms: started.elapsed().as_millis() as u32,
            result,
        }
    }

    fn prepare(&self) -> Result<Request<()>, SpringFailure> {
        use SpringFailure::*;
        if self.body.len() > MAX_BODY || self.headers.len() > MAX_HEADERS || self.url.len() > 8192 {
            return Err(TooLarge);
        }
        if self.url.chars().any(char::is_control)
            || self.url.contains(['{', '}', '\\'])
            || !(self.url.starts_with("http://") || self.url.starts_with("https://"))
        {
            return Err(Url);
        }
        let url = url::Url::parse(&self.url).map_err(|_| Url)?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.port() == Some(0)
            || url.host().is_none()
        {
            return Err(Url);
        }
        let local = match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        let safe = matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS");
        if (safe && !self.body.is_empty())
            || (!safe && !matches!(self.method.as_str(), "POST" | "PUT" | "PATCH" | "DELETE"))
        {
            return Err(Method);
        }
        if !self.confirmed && !(safe && local) {
            return Err(Confirmation);
        }
        if !self.confirmed
            && url
                .query_pairs()
                .any(|(key, _)| super::properties::sensitive(&key))
        {
            return Err(Confirmation);
        }
        let mut req = Request::builder().method(self.method.as_str()).uri(url.as_str());
        for line in self.headers.lines().filter(|s| !s.trim().is_empty()) {
            let (name, value) = line.split_once(':').ok_or(Header)?;
            let key = HeaderName::from_bytes(name.as_bytes()).map_err(|_| Header)?;
            // Framing and destination must be exactly the ones the user sees.
            if matches!(
                key.as_str(),
                "host"
                    | "content-length"
                    | "transfer-encoding"
                    | "connection"
                    | "proxy-connection"
                    | "proxy-authorization"
                    | "upgrade"
                    | "te"
                    | "trailer"
                    | "expect"
            ) || value.contains(['\r', '\0'])
            {
                return Err(Header);
            }
            if !self.confirmed && super::properties::sensitive(key.as_str()) {
                return Err(Confirmation);
            }
            req = req.header(key, value.trim());
        }
        req.body(()).map_err(|_| Header)
    }

    fn exchange(self) -> Result<SpringExchange, SpringFailure> {
        let request = self.prepare()?;
        let agent: Agent = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .max_response_header_size(MAX_HEADERS)
            .timeout_global(Some(Duration::from_secs(12)))
            .timeout_connect(Some(Duration::from_secs(5)))
            .build()
            .into();
        let mut response = if self.body.is_empty() {
            agent.run(request)?
        } else {
            agent.run(request.map(|_| self.body))?
        };
        let mut headers = String::new();
        for (name, value) in response.headers() {
            let name = name.as_str();
            let value = if matches!(
                name,
                "set-cookie"
                    | "set-cookie2"
                    | "authorization"
                    | "proxy-authorization"
                    | "authentication-info"
                    | "proxy-authentication-info"
            ) || super::properties::sensitive(name)
            {
                "••••••"
            } else {
                value.to_str().unwrap_or("…")
            };
            headers.push_str(&format!("{name}: {value}\n"));
        }
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take((MAX_BODY + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::TimedOut {
                    SpringFailure::Timeout
                } else {
                    SpringFailure::Read
                }
            })?;
        let truncated = bytes.len() > MAX_BODY;
        bytes.truncate(MAX_BODY);
        let binary = bytes.contains(&0)
            || std::str::from_utf8(&bytes).is_err_and(|err| !(truncated && err.error_len().is_none()));
        let body = if binary {
            String::new()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        Ok(SpringExchange::Received {
            status: response.status().as_u16(),
            headers,
            body,
            binary,
            truncated,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local() -> SpringRequest {
        SpringRequest {
            method: "GET".into(),
            url: "http://127.0.0.1:8090/orders/12".into(),
            body: String::new(),
            headers: "Accept: application/json".into(),
            confirmed: false,
        }
    }

    #[test]
    fn request_validation_is_local_and_refuses_unconfirmed_writes_or_remote_targets() {
        let mut r = local();
        assert_eq!(r.prepare().unwrap().headers()["accept"], "application/json");
        r.method = "POST".into();
        assert_eq!(r.prepare().unwrap_err(), SpringFailure::Confirmation);
        r.confirmed = true;
        assert!(r.prepare().is_ok());
        r = local();
        r.url = "https://example.org/path".into();
        assert_eq!(r.prepare().unwrap_err(), SpringFailure::Confirmation);
        r.confirmed = true;
        assert!(r.prepare().is_ok());
        for url in [
            "http://alice:secret@example.org",
            "file:///tmp/no",
            "http://a:b@127.0.0.1",
            "http://127.0.0.1:8080/{id}",
            "https://example.org\n/path",
            "http://example.org/#x",
        ] {
            r.url = url.into();
            assert_eq!(r.prepare().unwrap_err(), SpringFailure::Url, "{url}");
        }
    }

    #[test]
    fn even_a_local_read_must_confirm_named_credentials() {
        let mut r = local();
        for header in ["Authorization: Bearer abc", "Cookie: abc", "X-API-Key: abc"] {
            r.headers = header.into();
            assert_eq!(r.prepare().unwrap_err(), SpringFailure::Confirmation);
            r.confirmed = true;
            assert!(r.prepare().is_ok());
            r.confirmed = false;
        }
        r = local();
        r.url.push_str("?access_token=abc");
        assert_eq!(r.prepare().unwrap_err(), SpringFailure::Confirmation);
    }

    #[test]
    fn request_does_not_accept_duplicate_framing_headers_or_unsupported_methods() {
        let mut r = local();
        for header in [
            "Host: another.host",
            "content-LENGTH: 2",
            "X: a\rZ: b",
            "Transfer-Encoding: chunked",
            "Proxy-Authorization: Bearer abc",
            "bad header",
        ] {
            r.headers = header.into();
            assert_eq!(r.prepare().unwrap_err(), SpringFailure::Header);
        }
        r = local();
        r.method = "CONNECT".into();
        assert_eq!(r.prepare().unwrap_err(), SpringFailure::Method);
        r = local();
        r.body = "x".repeat(MAX_BODY + 1);
        assert_eq!(r.prepare().unwrap_err(), SpringFailure::TooLarge);
    }
}
