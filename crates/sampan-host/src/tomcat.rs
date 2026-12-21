//! One local Tomcat per launch. Only the distribution and the user's web
//! application are read. All generated configuration, logs and work live in
//! an independent CATALINA_BASE for the lifetime of the child process.

use crate::configs::RunConfiguration;
use crate::project::Project;
use crate::run::{self, Launch, RunInfo, RunState};
use crate::{Event, HostError, Result, debug, files};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn context_file(context: &str) -> Result<String> {
    let context = context.trim();
    if matches!(context, "" | "/") {
        return Ok("ROOT.xml".into());
    }
    let path = context.strip_prefix('/').unwrap_or_default();
    if path.split('/').any(|part| {
        part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with('.')
            || !part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    }) || path.eq_ignore_ascii_case("ROOT")
    {
        return Err(HostError::invalid("invalid Tomcat context path"));
    }
    Ok(format!("{}.xml", path.replace('/', "#")))
}

fn configure(home: &Path, base: &Path, artifact: &Path, context: &str, port: u16) -> Result<()> {
    let name = context_file(context)?;
    let doc_base = artifact
        .to_str()
        .ok_or_else(|| HostError::invalid("invalid web application path"))?;
    if port == 0 || doc_base.contains("${") || doc_base.chars().any(char::is_control) {
        return Err(HostError::invalid("invalid web application path or HTTP port"));
    }
    let doc_base = doc_base
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    for folder in ["conf/Catalina/localhost", "logs", "work", "temp", "webapps"] {
        fs::create_dir_all(base.join(folder))?;
    }
    for file in [
        "web.xml",
        "context.xml",
        "catalina.properties",
        "logging.properties",
        "catalina.policy",
    ] {
        let orig = home.join("conf").join(file);
        if orig.is_file() {
            fs::copy(orig, base.join("conf").join(file))?;
        }
    }
    // No shutdown socket, AJP, management webapp or network-facing connector.
    fs::write(
        base.join("conf/server.xml"),
        format!(
            r#"<Server port="-1">
  <Service name="Catalina">
    <Connector address="127.0.0.1" port="{port}" protocol="HTTP/1.1" />
    <Engine name="Catalina" defaultHost="localhost">
      <Host name="localhost" appBase="webapps" autoDeploy="false" unpackWARs="false" />
    </Engine>
  </Service>
</Server>"#
        ),
    )?;
    fs::write(
        base.join("conf/Catalina/localhost").join(name),
        format!(r#"<Context docBase="{doc_base}" />"#),
    )?;
    Ok(())
}

impl Project {
    pub(crate) fn run_tomcat(
        self: &Arc<Self>,
        config: &RunConfiguration,
        launch: Launch,
        debug: bool,
    ) -> Result<RunInfo> {
        let home = PathBuf::from(config.tomcat_home.trim());
        if !home.is_absolute()
            || !home.join("bin/bootstrap.jar").is_file()
            || !home.join("conf/web.xml").is_file()
        {
            return Err(HostError::invalid(
                "choose a Tomcat installation containing bin/bootstrap.jar and conf/web.xml",
            ));
        }
        let path = self.root.join(config.artifact.trim());
        let artifact = files::resolve(&self.root, &path.to_string_lossy())?;
        let war = artifact.is_file()
            && artifact
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("war"));
        if artifact == self.root || !(war || artifact.is_dir()) {
            return Err(HostError::invalid(
                "choose a WAR or a web application directory inside the project",
            ));
        }
        let jdk = match &launch.jdk {
            Some(jdk) => jdk.clone(),
            None => self.jdk()?,
        };
        let cache = self.shared.dirs.cache.join("tomcat");
        fs::create_dir_all(&cache)?;
        let instance = tempfile::Builder::new().prefix("instance-").tempdir_in(&cache)?;
        let base = instance.path();
        configure(&home, base, &artifact, &config.context_path, config.port)?;
        let mut args = run::java_args(&launch.vm_args, "", false);
        args.extend([
            format!("-Dcatalina.home={}", home.display()),
            format!("-Dcatalina.base={}", base.display()),
            format!("-Djava.io.tmpdir={}", base.join("temp").display()),
            "-Djava.util.logging.manager=org.apache.juli.ClassLoaderLogManager".into(),
            "-Dorg.apache.catalina.startup.EXIT_ON_INIT_FAILURE=true".into(),
        ]);
        if base.join("conf/logging.properties").is_file() {
            args.push(format!(
                "-Djava.util.logging.config.file={}",
                base.join("conf/logging.properties").display()
            ));
        }
        if jdk.major >= 9 {
            for package in [
                "java.base/java.lang",
                "java.base/java.io",
                "java.base/java.util",
                "java.base/java.util.concurrent",
                "java.rmi/sun.rmi.transport",
            ] {
                args.push(format!("--add-opens={package}=ALL-UNNAMED"));
            }
        }
        let listener = if debug {
            self.place_breakpoints_exactly();
            let listener = TcpListener::bind(("127.0.0.1", 0))?;
            args.push(debug::agent(&listener)?);
            Some(listener)
        } else {
            None
        };
        let classpath = [home.join("bin/bootstrap.jar"), home.join("bin/tomcat-juli.jar")];
        let mut command = self.java(&jdk, args, &classpath, &base.join("java.args"))?;
        command
            .current_dir(launch.working_dir.as_deref().unwrap_or(base))
            .envs(&launch.env)
            .env("CATALINA_HOME", &home)
            .env("CATALINA_BASE", base)
            .arg("org.apache.catalina.startup.Bootstrap")
            .arg("start");
        let shared = self.shared.clone();
        let info = shared.runs.start(
            self.id,
            config.name.clone(),
            String::new(),
            RunState::Running,
            debug,
            None,
            launch.config,
        );
        let id = info.id;
        shared.sink.send(Event::RunChanged { run: info.clone() });
        shared.runs.print(
            id,
            &shared,
            format!(
                "Tomcat · http://127.0.0.1:{}{}/\n",
                config.port,
                config.context_path.trim().trim_end_matches('/')
            ),
        );
        if let Some(listener) = listener {
            self.await_program(id, None, listener);
        }
        std::thread::spawn(move || run::launch_program(command, id, &shared, || drop(instance)));
        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_names_cannot_escape_the_instance() {
        assert_eq!(context_file("/").unwrap(), "ROOT.xml");
        assert_eq!(context_file("/shop/api").unwrap(), "shop#api.xml");
        for bad in [
            "../shop",
            "/../shop",
            "/shop/..",
            "/shop//api",
            "/x#y",
            "/ROOT",
            "/a\\b",
            "/%2e%2e",
        ] {
            assert!(context_file(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn escapes_xml_and_never_changes_the_installation() {
        let home = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        configure(home.path(), base.path(), Path::new("app & lib.war"), "/a/b", 9090).unwrap();
        let context = fs::read_to_string(base.path().join("conf/Catalina/localhost/a#b.xml")).unwrap();
        assert!(context.contains("app &amp; lib.war"));
        assert_eq!(home.path().read_dir().unwrap().count(), 0);
    }
}
