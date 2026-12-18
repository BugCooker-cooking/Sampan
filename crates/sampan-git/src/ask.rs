//! How git and ssh ask for passwords when there is no terminal.
//!
//! Both can start a program that asks for them. That program is ourselves: the
//! IDE is started once more, sees in its environment what it is needed for,
//! passes the question on to the IDE that is already running, and prints the
//! answer.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const WHERE: &str = "SAMPAN_ASK";

/// Listens for questions until it is dropped.
pub struct Asker {
    address: String,
    token: String,
    over: Arc<AtomicBool>,
}

impl Asker {
    /// `answer` may take its time. `None` gives up.
    pub fn start(answer: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|e| std::io::Error::other(e.to_string()))?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let asker = Asker {
            address: listener.local_addr()?.to_string(),
            token: token.clone(),
            over: Arc::default(),
        };
        let over = asker.over.clone();
        let answer = Arc::new(answer);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if over.load(Ordering::SeqCst) {
                    break;
                }
                let (answer, token) = (answer.clone(), token.clone());
                std::thread::spawn(move || {
                    let _ = serve(stream, &token, &*answer);
                });
            }
        });
        Ok(asker)
    }

    /// What git has to know. `program` is the one that calls [`answered`].
    pub fn vars(&self, program: &Path) -> Vec<(String, String)> {
        let program = program.to_string_lossy().into_owned();
        [
            ("GIT_ASKPASS", program.clone()),
            ("SSH_ASKPASS", program),
            ("SSH_ASKPASS_REQUIRE", "force".to_owned()),
            (WHERE, format!("{} {}", self.address, self.token)),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into()
    }
}

impl Drop for Asker {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // The listener waits for someone to come.
        let _ = TcpStream::connect(&self.address);
    }
}

fn serve(mut stream: TcpStream, token: &str, answer: &dyn Fn(&str) -> Option<String>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut said = vec![0u8; token.len()];
    stream.read_exact(&mut said)?;
    if said != token.as_bytes() {
        return Ok(());
    }
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let mut question = vec![0u8; u32::from_be_bytes(length).min(64 * 1024) as usize];
    stream.read_exact(&mut question)?;
    if let Some(text) = answer(&String::from_utf8_lossy(&question)) {
        stream.write_all(b"=")?;
        stream.write_all(text.as_bytes())?;
    }
    Ok(())
}

/// To be called first by every program that starts git. Returns `true` if this
/// process was only started to ask something, and is done.
pub fn answered() -> bool {
    let Ok(place) = std::env::var(WHERE) else {
        return false;
    };
    let question = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    match ask(&place, &question) {
        Some(text) => {
            let _ = writeln!(std::io::stdout(), "{text}");
            true
        }
        // Git gives up as well.
        None => std::process::exit(1),
    }
}

fn ask(place: &str, question: &str) -> Option<String> {
    let (address, token) = place.split_once(' ')?;
    let mut stream = TcpStream::connect(address).ok()?;
    stream.write_all(token.as_bytes()).ok()?;
    stream.write_all(&(question.len() as u32).to_be_bytes()).ok()?;
    stream.write_all(question.as_bytes()).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    answer.strip_prefix('=').map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_finds_its_answer() {
        let asker = Asker::start(|question| {
            (question == "Password for 'https://li@example.com': ").then(|| "geheim 秘密".to_owned())
        })
        .unwrap();
        let vars = asker.vars(Path::new("/opt/sampan"));
        let place = &vars.iter().find(|(name, _)| name == WHERE).unwrap().1;
        assert_eq!(
            ask(place, "Password for 'https://li@example.com': ").as_deref(),
            Some("geheim 秘密")
        );
        assert_eq!(ask(place, "Something else"), None);
        let stranger = format!("{} {}", asker.address, "0".repeat(32));
        assert_eq!(ask(&stranger, "Password for 'https://li@example.com': "), None);
    }
}
