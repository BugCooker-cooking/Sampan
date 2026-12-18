//! Single files from Maven's central repository.

use crate::maven::{InstallError, fetch, hex};
use sha1::{Digest, Sha1};
use std::path::Path;

const MIRRORS: [&str; 2] = [
    "https://repo.maven.apache.org/maven2",
    "https://maven.aliyun.com/repository/public",
];

/// Downloads a file such as `org/acme/a/1.0/a-1.0.jar`, and compares it with
/// the checksum next to it, like Maven does.
pub fn download(path: &str, target: &Path) -> Result<(), InstallError> {
    download_from(&MIRRORS, path, target)
}

fn download_from(mirrors: &[&str], path: &str, target: &Path) -> Result<(), InstallError> {
    let mut last_error = String::new();
    for mirror in mirrors {
        let url = format!("{mirror}/{path}");
        let both =
            fetch(&url, &|_, _| {}).and_then(|bytes| Ok((bytes, fetch(&format!("{url}.sha1"), &|_, _| {})?)));
        let (bytes, checksum) = match both {
            Ok(both) => both,
            Err(e) => {
                last_error = e;
                continue;
            }
        };
        let checksum = String::from_utf8_lossy(&checksum).to_lowercase();
        if checksum.split_whitespace().next() != Some(&hex(&Sha1::digest(&bytes))) {
            return Err(InstallError::Checksum);
        }
        let folder = target.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)?;
        // Nobody must ever see half of it.
        let temp = target.with_extension(format!("{}.part", std::process::id()));
        std::fs::write(&temp, &bytes)?;
        std::fs::rename(&temp, target)?;
        return Ok(());
    }
    Err(InstallError::Download(last_error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Answers requests for these files, and everything else with 404.
    fn serve(files: Vec<(&'static str, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut request = [0; 4096];
                let length = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("").to_owned();
                let found = files.iter().find(|(name, _)| *name == path);
                let (status, body) = found.map_or(("404 Not Found", ""), |(_, b)| ("200 OK", b));
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        address
    }

    #[test]
    fn the_second_mirror_helps_out_and_checksums_count() {
        let empty = serve(Vec::new());
        let sum = hex(&Sha1::digest(b"jar"));
        let full = serve(vec![
            ("/a.jar", "jar".to_owned()),
            ("/a.jar.sha1", format!("{sum}  a.jar\n")),
            ("/b.jar", "jar".to_owned()),
            ("/b.jar.sha1", hex(&Sha1::digest(b"another jar"))),
        ]);
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("deep/a.jar");
        download_from(&[&empty, &full], "a.jar", &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"jar");
        assert_eq!(
            std::fs::read_dir(target.parent().unwrap()).unwrap().count(),
            1,
            "nothing is left over"
        );
        let wrong = download_from(&[&full], "b.jar", &tmp.path().join("b.jar"));
        assert!(matches!(wrong, Err(InstallError::Checksum)));
        let gone = download_from(&[&full], "c.jar", &tmp.path().join("c.jar"));
        assert!(matches!(gone, Err(InstallError::Download(_))));
        assert!(!tmp.path().join("b.jar").exists() && !tmp.path().join("c.jar").exists());
    }
}
