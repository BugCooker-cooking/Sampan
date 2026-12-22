//! Debugs a real program. Without a JDK these tests pass without testing
//! anything, unless `SAMPAN_REQUIRE_JDK` is set. `SAMPAN_TEST_JDK` names the
//! home of the JDK to use.

use sampan_debug::eval::Names;
use sampan_debug::inject::{Helper, METHOD};
use sampan_debug::session::*;
use sampan_debug::show::{Role, ValueKind, Variable};
use sampan_debug::{Error, Result, Trouble, TroubleCode};
use sampan_toolchain::{jdk, machine::Machine};
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const SOURCES: [&str; 3] = ["Stops", "Base", "Replaced"];

fn source(class: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/java/shop");
    std::fs::read_to_string(dir.join(class).with_extension("java")).unwrap()
}

/// The line with a comment such as `// @add`, counted from 1.
fn line_of(class: &str, mark: &str) -> u32 {
    let wanted = format!("// @{mark}");
    let text = source(class);
    let found = text.lines().position(|l| l.trim_end().ends_with(&wanted));
    found.unwrap_or_else(|| panic!("no line {mark}")) as u32 + 1
}

fn find_jdk() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("SAMPAN_TEST_JDK") {
        return Some(home.into());
    }
    let jdks = jdk::discover(&Machine::current(), &[]);
    let home = jdk::choose(&jdks, Some(17)).map(|j| j.home.clone());
    assert!(
        home.is_some() || std::env::var_os("SAMPAN_REQUIRE_JDK").is_none(),
        "no JDK"
    );
    home
}

fn javac(home: &Path, args: &[&Path]) -> std::result::Result<(), String> {
    let out = Command::new(home.join("bin/javac"))
        .args(["-g", "-nowarn", "-encoding", "UTF-8"])
        .args(args)
        .output()
        .unwrap();
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Knows the classes of the program, and compiles expressions the simple way.
struct World {
    jdk: PathBuf,
    classes: PathBuf,
    scratch: TempDir,
    changed: Mutex<Sender<()>>,
    log: Mutex<Vec<std::result::Result<String, Trouble>>>,
    compiled: Mutex<u32>,
}

struct Imports;

impl Names for Imports {
    fn types(&self, name: &str) -> Vec<String> {
        let in_package = ["shop.Stops", "shop", "java.util", "java.util.stream", "java.lang"];
        in_package.iter().map(|p| format!("{p}.{name}")).collect()
    }

    fn static_imports(&self, member: &str) -> Vec<String> {
        match member {
            "max" => vec!["java.lang.Math".into()],
            _ => Vec::new(),
        }
    }
}

impl Client for World {
    fn names(&self, _: &str) -> Box<dyn Names> {
        Box::new(Imports)
    }

    fn outside(&self, class: &str) -> Option<String> {
        if class.starts_with("shop.") && !class.contains("$$") {
            return None;
        }
        Some(
            class
                .rsplit_once('.')
                .map_or(class.to_owned(), |(p, _)| format!("{p}.*")),
        )
    }

    fn skipped(&self) -> Vec<String> {
        ["java.*", "javax.*", "jdk.*", "sun.*"].map(String::from).to_vec()
    }

    fn compile(&self, snippet: &Snippet) -> Result<Vec<u8>> {
        let number = {
            let mut count = self.compiled.lock().unwrap();
            *count += 1;
            *count
        };
        let outer = snippet
            .class
            .strip_prefix("shop.")
            .unwrap()
            .split('$')
            .next()
            .unwrap();
        let text = source(outer);
        // The body that ends behind the line and starts closest before it.
        let line = snippet.line.unwrap() as usize - 1;
        let at: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        let mut ends = Vec::new();
        let mut open = Vec::new();
        for (i, c) in text.char_indices() {
            match c {
                '{' => open.push(i),
                '}' => ends.extend(open.pop().filter(|start| *start < at && i > at).map(|s| (s, i))),
                _ => {}
            }
        }
        ends.sort();
        let is_type = |start: usize| {
            let head = text[..start].rsplit(['}', ';', '{']).next().unwrap();
            head.contains("class ") || head.contains("enum ") || head.trim_end().ends_with("IntSupplier()")
        };
        let (_, end) = *ends.iter().rfind(|(start, _)| is_type(*start)).unwrap();
        let params: Vec<String> = snippet.locals.iter().map(|(n, t)| format!("{t} {n}")).collect();
        let fixed = if snippet.is_static { "static " } else { "" };
        let mut said = String::new();
        for body in [
            format!("return {};", snippet.text),
            format!("{}; return null;", snippet.text),
        ] {
            let method = format!(
                "{fixed}Object {METHOD}({}) throws Throwable {{ {body} }}",
                params.join(", ")
            );
            let dir = self.scratch.path().join(format!("eval{number}"));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(outer).with_extension("java");
            std::fs::write(&file, format!("{}{method}{}", &text[..end], &text[end..])).unwrap();
            match javac(
                &self.jdk,
                &[Path::new("-cp"), &self.classes, Path::new("-d"), &dir, &file],
            ) {
                Ok(()) => {
                    let class = dir.join(snippet.class.replace('.', "/")).with_extension("class");
                    return Ok(std::fs::read(class).unwrap());
                }
                Err(e) if said.is_empty() => said = e,
                Err(_) => {}
            }
        }
        Err(Error::trouble(TroubleCode::Compiler, said))
    }

    fn compile_helper(&self, helper: &Helper, _: &str) -> Result<Vec<u8>> {
        let dir = self.scratch.path().join("helper");
        std::fs::create_dir_all(&dir).unwrap();
        let simple = helper.name.rsplit('.').next().unwrap();
        let file = dir.join(simple).with_extension("java");
        std::fs::write(&file, &helper.source).unwrap();
        javac(&self.jdk, &[Path::new("-d"), &dir, &file]).unwrap();
        let class = dir.join(helper.name.replace('.', "/")).with_extension("class");
        Ok(std::fs::read(class).unwrap())
    }

    fn log(&self, _: u32, text: std::result::Result<String, Trouble>) {
        self.log.lock().unwrap().push(text);
    }

    fn changed(&self) {
        let _ = self.changed.lock().unwrap().send(());
    }
}

struct Debuggee {
    session: Arc<Session>,
    world: Arc<World>,
    changes: Receiver<()>,
    child: Child,
    last: u32,
    stop: Option<Stopped>,
}

impl Drop for Debuggee {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn debug(args: &[&str], wishes: Wishes) -> Option<Debuggee> {
    debug_with(args, wishes, |_, _| {})
}

fn debug_with(
    args: &[&str],
    wishes: Wishes,
    prepare: impl FnOnce(&Path, &mut Vec<PathBuf>),
) -> Option<Debuggee> {
    let jdk = find_jdk()?;
    let dir = TempDir::new().unwrap();
    let classes = dir.path().join("classes");
    std::fs::create_dir_all(&classes).unwrap();
    let mut files = SOURCES
        .into_iter()
        .map(|s| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/java/shop")
                .join(s)
                .with_extension("java")
        })
        .collect();
    prepare(dir.path(), &mut files);
    let mut command = vec![Path::new("-d"), &classes];
    command.extend(files.iter().map(PathBuf::as_path));
    javac(&jdk, &command).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let child = Command::new(jdk.join("bin/java"))
        .arg(format!(
            "-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:{port}"
        ))
        .arg("-cp")
        .arg(&classes)
        .arg("shop.Stops")
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (stream, _) = listener.accept().unwrap();
    let (send, changes) = channel();
    let world = Arc::new(World {
        jdk,
        classes,
        scratch: dir,
        changed: Mutex::new(send),
        log: Mutex::default(),
        compiled: Mutex::default(),
    });
    let session = Session::start(stream, world.clone(), wishes).unwrap();
    Some(Debuggee {
        session,
        world,
        changes,
        child,
        last: 0,
        stop: None,
    })
}

fn line(id: u32, class: &str, mark: &str) -> Breakpoint {
    Breakpoint {
        id,
        place: Place::Line {
            types: vec![format!("shop.{class}")],
            line: line_of(class, mark),
            scope: LineScope::Line,
        },
        condition: String::new(),
        log: String::new(),
        halt: Halt::All,
        from_hit: 0,
    }
}

fn at_line(mark: &str) -> Wishes {
    Wishes {
        breakpoints: vec![line(1, "Stops", mark)],
        ..Wishes::default()
    }
}

impl Debuggee {
    /// Waits for the next stop. `None` if the program ends instead.
    fn next(&mut self) -> Option<Stopped> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let status = self.session.status();
            if let Some(stop) = status.stop.filter(|s| s.id != self.last) {
                self.last = stop.id;
                self.stop = Some(stop.clone());
                return Some(stop);
            }
            if status.ended {
                return None;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "nothing happens");
            let _ = self.changes.recv_timeout(left.min(Duration::from_millis(500)));
        }
    }

    fn at(&self, frame: u32) -> FrameAt {
        let stop = self.stop.as_ref().expect("not stopped");
        FrameAt {
            stop: stop.id,
            thread: stop.thread,
            frame,
        }
    }

    /// Class, method and line of a frame, the line as its comment.
    fn place(&self, frame: u32) -> String {
        let (frames, _) = self.session.frames(self.at(0).thread, frame, 1).unwrap();
        let f = &frames[0];
        let line = f.line.unwrap() as usize;
        let outer = f.class.trim_start_matches("shop.").split('$').next().unwrap();
        let mark = if f.class.starts_with("shop.") {
            let text = source(outer);
            let text = text.lines().nth(line - 1).unwrap();
            text.split_once("// @")
                .map_or(text.trim().to_owned(), |(_, m)| format!("@{m}"))
        } else {
            "?".to_owned()
        };
        format!("{}.{} {mark}", f.class, f.method)
    }

    fn eval(&self, text: &str) -> String {
        self.eval_at(0, text)
    }

    /// The value with its type, or what is wrong.
    fn eval_at(&self, frame: u32, text: &str) -> String {
        match self.session.evaluate(self.at(frame), text) {
            Ok(v) => write(&v),
            Err(e) => {
                let t = e.into_trouble();
                format!("{:?} {}", t.code, t.what)
            }
        }
    }

    fn variables(&self) -> Vec<String> {
        let list = self.session.variables(self.at(0)).unwrap();
        list.iter()
            .map(|v| format!("{} = {}", v.name, write(v)))
            .collect()
    }

    fn step(&mut self, kind: Step) -> String {
        self.session.step(self.at(0).thread, kind).unwrap();
        match self.next() {
            Some(_) => self.place(0),
            None => "the end".to_owned(),
        }
    }

    fn go_on(&mut self) -> Option<Stopped> {
        self.session.resume().unwrap();
        self.next()
    }

    fn output(&mut self) -> Vec<String> {
        let out = self.child.stdout.take().unwrap();
        BufReader::new(out).lines().map(|l| l.unwrap()).collect()
    }
}

fn write(v: &Variable) -> String {
    if let Some(t) = &v.trouble {
        return format!("{:?} {}", t.code, t.what);
    }
    let text = if v.cut {
        format!("{}…", v.text)
    } else {
        v.text.clone()
    };
    match (v.type_name.as_str(), text.as_str()) {
        ("", text) => text.to_owned(),
        (ty, "") => ty.to_owned(),
        (ty, text) => format!("{ty} {text}"),
    }
}

#[test]
fn a_breakpoint_shows_everything_in_the_frame() {
    let Some(mut d) = debug(&[], at_line("main")) else {
        return;
    };
    let stop = d.next().unwrap();
    assert_eq!(stop.reason, StopReason::Breakpoint { id: 1, trouble: None });
    assert_eq!((stop.thread_name.as_str(), stop.can_run), ("main", true));
    assert_eq!(d.session.status().bound, [1]);
    assert_eq!(d.place(0), "shop.Stops.main @main");
    assert_eq!(
        d.variables(),
        [
            " = Stops",
            "args = String[0] []",
            "stops = Stops",
            "numbers = ArrayList size = 3",
            "items = ArrayList size = 2",
            "groups = HashMap size = 1",
            "nothing = null",
            "letter = char 'c'",
            "big = long 1099511627776",
            r#"text = String "one\ntwo""#,
            r#"words = String[2] ["x", "y"]"#,
        ]
    );

    let list = d.session.variables(d.at(0)).unwrap();
    let open = |v: &Variable| -> Vec<Variable> { d.session.children(d.at(0), v.children.unwrap()).unwrap() };
    let names = |list: &[Variable]| -> Vec<String> {
        list.iter()
            .map(|v| format!("{} = {}", v.name, write(v)))
            .collect()
    };
    let by_name = |name: &str| list.iter().find(|v| v.name == name).unwrap();
    assert_eq!(list[0].role, Role::Statics);
    assert_eq!(
        names(&open(&list[0])),
        ["calls = int 0", r#"TITLE = String "stops""#]
    );
    let stops = open(by_name("stops"));
    assert_eq!(
        names(&stops),
        [
            r#"name = String "box""#,
            "total = int 0",
            "prices = LinkedHashMap size = 2",
            "boxed = Integer 41",
            "data = int[3] [1, 2, 3]",
            "color = Color GREEN",
            r#"inherited = String "from above""#,
            "secret = int 7",
        ]
    );
    assert_eq!(stops[5].kind, ValueKind::Enum);
    assert_eq!(stops[3].kind, ValueKind::Number);
    let prices = open(&stops[2]);
    assert_eq!(
        names(&prices)[..2],
        [r#""pen" = Integer 3"#, r#""ink" = Integer 12"#]
    );
    assert_eq!(prices[2].role, Role::Inside);
    assert!(open(&prices[2]).iter().any(|v| v.name == "accessOrder"));
    let items = open(by_name("items"));
    assert_eq!(
        names(&items)[..2],
        ["0 = Item Item a at 2.0", "1 = Item Item b at 1.5"]
    );
    assert_eq!(
        names(&open(&items[0])),
        [r#"id = String "a""#, "price = double 2.0"]
    );

    assert_eq!(d.go_on(), None);
    assert_eq!(d.output(), ["ready", "calls 0"]);
}

#[test]
fn expressions() {
    let Some(mut d) = debug(&["add"], at_line("add")) else {
        return;
    };
    d.next().unwrap();
    assert_eq!(d.place(0), "shop.Stops.add @add");
    for (text, value) in [
        ("a + b", "int 3"),
        ("a + b * 2.5", "double 6.0"),
        ("a / 0", "DivisionByZero "),
        ("a / 0.0", "double Infinity"),
        ("a == 1 && b != 1", "boolean true"),
        ("name", r#"String "box""#),
        ("this.name.length()", "int 3"),
        (
            "name + a + 'x' + 1.0f + null + color",
            r#"String "box1x1.0nullGREEN""#,
        ),
        ("total = 4", "int 4"),
        ("total += 1.7", "int 5"),
        ("total++", "int 5"),
        ("total", "int 6"),
        ("calls", "int 1"),
        ("Stops.calls", "int 1"),
        ("TITLE.toUpperCase()", r#"String "STOPS""#),
        ("prices.get(\"pen\") + 1", "int 4"),
        ("prices.size() > 1 ? \"many\" : \"few\"", r#"String "many""#),
        ("boxed + 1", "int 42"),
        ("boxed.equals(41)", "boolean true"),
        ("data[1]", "int 2"),
        ("data[3]", "OutOfBounds 3 / 3"),
        ("data.length", "int 3"),
        ("data[0] = 9", "int 9"),
        ("data", "int[3] [9, 2, 3]"),
        ("inherited", r#"String "from above""#),
        ("secret", "int 7"),
        ("secret()", "int 7"),
        ("add(5, 6)", "int 11"),
        ("describe(a)", r#"String "int 1""#),
        ("describe(name)", r#"String "text box""#),
        ("describe(data.length + 0L)", r#"String "object 3""#),
        ("describe(Color.RED)", r#"String "object RED""#),
        ("join(\"-\", 1, 'c', \"d\")", r#"String "1-c-d""#),
        ("join(\"-\")", r#"String """#),
        ("max(a, 7)", "int 7"),
        ("Math.max(a, 2L)", "long 2"),
        ("new Item(\"n\", 3)", "Item Item n at 3.0"),
        ("Item.of(\"m\").price", "double 1.5"),
        ("new java.util.ArrayList<String>()", "ArrayList size = 0"),
        ("new int[2]", "int[2] [0, 0]"),
        ("new String[] {\"a\", null}", r#"String[2] ["a", null]"#),
        ("new int[][] {{1}, {2, 3}}", "int[2][]"),
        ("String.valueOf(3.0)", r#"String "3.0""#),
        ("String.format(\"%s:%d\", name, a)", r#"String "box:1""#),
        ("(long) 3.9", "long 3"),
        ("(Object) name", r#"String "box""#),
        ("(Integer) (Object) name", "Mismatch String → Integer"),
        ("((Object) boxed) instanceof Number", "boolean true"),
        ("color == Color.GREEN", "boolean true"),
        ("color.isNice()", "boolean true"),
        ("color.ordinal()", "int 1"),
        ("java.util.Collections.emptyList().size()", "int 0"),
        ("Map.Entry.class.getName()", r#"String "java.util.Map$Entry""#),
        ("~a << 3", "int -16"),
        ("-5 >>> 28", "int 15"),
        ("!true | false", "boolean false"),
        ("this", "Stops"),
        ("getClass().getSimpleName()", r#"String "Stops""#),
        ("fail(\"no\")", "Thrown IllegalStateException: no"),
        ("nothing", "UnknownName nothing"),
        ("nothing()", "NoMethod nothing"),
        ("name.nothing", "NoField String.nothing"),
        ("name.length(1)", "NoMethod String.length"),
        ("prices.get(\"x\").intValue()", "Null prices.get(\"x\")"),
        ("new Nothing()", "UnknownType Nothing"),
        ("a +", "Syntax "),
        ("\"\\u0041\\t\"", r#"String "A\t""#),
    ] {
        assert_eq!(d.eval(text), value, "{text}");
    }
    // The program has not noticed anything but the assignments.
    assert_eq!(d.place(0), "shop.Stops.add @add");
    assert_eq!(d.eval("a = 20"), "int 20");
    assert_eq!(d.step(Step::Over), "shop.Stops.add @add-return");
    assert_eq!(d.eval("sum"), "int 22");
    assert_eq!(d.eval_at(1, "numbers.get(2)"), "Integer 8");
    assert_eq!(*d.world.compiled.lock().unwrap(), 0);
}

#[test]
fn expressions_for_the_compiler() {
    let Some(mut d) = debug(&["add", "nested"], at_line("add")) else {
        return;
    };
    d.next().unwrap();
    for (text, value) in [
        (
            "prices.entrySet().stream().filter(e -> e.getValue() > a + b).map(Map.Entry::getKey).collect(Collectors.toList()).get(0)",
            r#"String "ink""#,
        ),
        (
            "((IntSupplier) () -> total + secret() + name.length()).getAsInt()",
            "Integer 10",
        ),
        (
            "((java.util.function.Supplier<String>) this::toString).get().startsWith(\"shop\")",
            "Boolean true",
        ),
        (
            "((java.util.Comparator<String>) (x, y) -> x.compareTo(y)).reversed().compare(\"a\", \"b\")",
            "Integer 1",
        ),
        ("for (int i = 0; i < 3; i++) total += i", "null"),
        ("total", "int 3"),
    ] {
        assert_eq!(d.eval(text), value, "{text}");
    }
    let again = "prices.keySet().forEach(k -> calls++)";
    assert_eq!(d.eval(again), "null");
    let compiled = *d.world.compiled.lock().unwrap();
    assert_eq!(d.eval(again), "null");
    assert_eq!(*d.world.compiled.lock().unwrap(), compiled, "compiled twice");
    assert_eq!(d.eval("calls"), "int 5");
    let wrong = d.eval("prices.keySet().forEach(k -> missing(k))");
    assert!(
        wrong.starts_with("Compiler") && wrong.contains("missing"),
        "{wrong}"
    );

    d.session
        .wish(Wishes {
            breakpoints: vec![line(2, "Stops", "anonymous")],
            ..Wishes::default()
        })
        .unwrap();
    d.go_on().unwrap();
    assert_eq!(d.place(0), "shop.Stops$1.getAsInt @anonymous");
    assert_eq!(
        d.eval("((IntSupplier) () -> own * 2 + base).getAsInt()"),
        "Integer 20"
    );
    // Simple names reach the object around this one.
    assert_eq!(d.eval("own + base + total"), "int 18");
    assert_eq!(d.eval("add(1, 1)"), "int 2");
    assert_eq!(d.eval("Stops.this.name"), r#"String "box""#);
}

#[test]
fn steps() {
    let Some(mut d) = debug(&["calls", "loop", "stream"], at_line("calls")) else {
        return;
    };
    d.next().unwrap();
    // Into the first argument, out again, into the call around it.
    assert_eq!(d.step(Step::Into), "shop.Stops.add calls++;");
    assert_eq!(d.eval("a * 10 + b"), "int 12");
    assert_eq!(d.step(Step::Out), "shop.Stops.calls @calls");
    // `Math.max` is passed by.
    assert_eq!(d.step(Step::Into), "shop.Stops.add calls++;");
    assert_eq!(d.eval("a * 10 + b"), "int 34");
    assert_eq!(d.step(Step::Over), "shop.Stops.add @add");
    assert_eq!(d.step(Step::Over), "shop.Stops.add @add-return");
    assert_eq!(d.step(Step::Over), "shop.Stops.calls @calls");
    assert_eq!(d.step(Step::Over), "shop.Stops.calls @after-calls");
    assert_eq!(
        d.step(Step::Over),
        "shop.Stops.main case \"calls\": stops.calls(); break;"
    );
    assert_eq!(d.step(Step::Over), "shop.Stops.main @next");

    d.session
        .run_to(Place::Line {
            types: vec!["shop.Stops".into()],
            line: line_of("Stops", "after-loop"),
            scope: LineScope::Line,
        })
        .unwrap();
    assert_eq!(d.next().unwrap().reason, StopReason::Cursor);
    assert_eq!(d.place(0), "shop.Stops.loop @after-loop");
    assert_eq!(d.eval("all"), "int 16");

    // Into a lambda that a stream calls, and through all of its elements.
    d.session
        .run_to(Place::Line {
            types: vec!["shop.Stops".into()],
            line: line_of("Stops", "stream"),
            scope: LineScope::Line,
        })
        .unwrap();
    d.next().unwrap();
    assert_eq!(d.place(0), "shop.Stops.stream @stream");
    let lambda = d.step(Step::Into);
    assert!(
        lambda.contains("lambda$stream$") && lambda.ends_with("@stream"),
        "{lambda}"
    );
    assert_eq!(d.eval("n * 100 + factor"), "int 302");
    assert_eq!(d.step(Step::Over), lambda);
    assert_eq!(d.eval("n * 100 + factor"), "int 502");
    assert_eq!(d.step(Step::Out), "shop.Stops.stream @stream");
    assert_eq!(d.step(Step::Over), "shop.Stops.stream numbers.forEach(n -> {");
    let lambda = d.step(Step::Into);
    assert!(lambda.ends_with("@lambda"), "{lambda}");
    // Nothing is left to do in the line of the call.
    assert_eq!(d.step(Step::Out), "shop.Stops.stream @after-stream");
    assert_eq!(d.go_on(), None);
}

#[test]
fn a_step_out_of_the_program_lets_it_run() {
    let Some(mut d) = debug(&[], at_line("main")) else {
        return;
    };
    d.next().unwrap();
    let mut places = Vec::new();
    loop {
        let place = d.step(Step::Over);
        if place == "the end" {
            break;
        }
        places.push(place);
    }
    assert_eq!(
        places,
        [
            "shop.Stops.main for (String what : args) {",
            "shop.Stops.main System.out.println(\"calls \" + calls);",
            "shop.Stops.main }",
        ]
    );
}

#[test]
fn conditions_hits_and_logs() {
    let mut every_fourth = line(1, "Stops", "loop");
    every_fourth.condition = "n > 4".into();
    every_fourth.from_hit = 4;
    let mut log = line(2, "Stops", "after-loop");
    log.log = "\"sum \" + all".into();
    log.halt = Halt::Nothing;
    let mut wrong = line(3, "Stops", "next");
    wrong.condition = "missing > 1".into();
    let wishes = Wishes {
        breakpoints: vec![every_fourth, log, wrong],
        ..Wishes::default()
    };
    let Some(mut d) = debug(&["loop", "loop", "loop"], wishes) else {
        return;
    };
    // A condition that makes no sense stops the program, and says why.
    let trouble = |stop: Option<Stopped>| match stop.unwrap().reason {
        StopReason::Breakpoint { id, trouble } => (id, trouble.map(|t| (t.code, t.what))),
        other => panic!("{other:?}"),
    };
    let unknown = Some((TroubleCode::UnknownName, "missing".to_owned()));
    assert_eq!(trouble(d.next()), (3, unknown.clone()));
    // The fourth number above four is the last one of the second loop.
    assert_eq!(trouble(d.go_on()), (1, None));
    assert_eq!(d.eval("n"), "int 8");
    assert_eq!(trouble(d.go_on()), (3, unknown.clone()));
    assert_eq!(trouble(d.go_on()), (1, None));
    assert_eq!(d.eval("n"), "int 5");

    // Muted breakpoints do nothing, and come back as they were.
    let mut wishes = Wishes {
        breakpoints: vec![line(3, "Stops", "next")],
        muted: true,
        ..Wishes::default()
    };
    d.session.wish(wishes.clone()).unwrap();
    assert!(d.session.status().bound.is_empty());
    wishes.muted = false;
    d.session.wish(wishes).unwrap();
    assert_eq!(d.session.status().bound, [3]);
    assert_eq!(trouble(d.go_on()), (3, None));
    assert_eq!(d.go_on(), None);
    let log: Vec<_> = d.world.log.lock().unwrap().clone();
    assert_eq!(log, [Ok("sum 16".to_owned()), Ok("sum 16".to_owned())]);
}

#[test]
fn fields_and_methods() {
    let at = |id: u32, place: Place| Breakpoint {
        place,
        ..line(id, "Stops", "main")
    };
    let declaration = line_of("Stops", "add-declaration");
    let wishes = Wishes {
        breakpoints: vec![
            at(
                1,
                Place::Field {
                    class: "shop.Stops".into(),
                    name: "total".into(),
                },
            ),
            at(
                2,
                Place::Method {
                    types: vec!["shop.Stops".into()],
                    name: "add".into(),
                    from: declaration,
                    to: declaration + 4,
                },
            ),
        ],
        ..Wishes::default()
    };
    let Some(mut d) = debug(&["fields", "add"], wishes) else {
        return;
    };
    let change = |stop: Option<Stopped>| match stop.unwrap().reason {
        StopReason::Field { name, old, new, .. } => format!("{name}: {old} → {new}"),
        other => panic!("{other:?}"),
    };
    assert_eq!(change(d.next()), "Stops.total: 0 → 5");
    assert_eq!(d.place(0), "shop.Stops.fields @field");
    // Writing the same value again is no change.
    assert_eq!(change(d.go_on()), "Stops.total: 5 → 7");
    assert_eq!(d.place(0), "shop.Stops.fields @field-again");
    d.go_on().unwrap();
    assert_eq!(d.place(0), "shop.Stops.add calls++;");
    assert_eq!(d.eval("a"), "int 1");
    assert_eq!(d.go_on(), None);
}

#[test]
fn exceptions() {
    let rule = |class: &str, caught: bool| ExceptionRule {
        class: class.into(),
        caught,
        uncaught: true,
    };
    let wishes = Wishes {
        exceptions: vec![rule("", false), rule("java.lang.NumberFormatException", true)],
        ..Wishes::default()
    };
    let Some(mut d) = debug(&["exceptions", "uncaught"], wishes) else {
        return;
    };
    let text = |stop: Option<Stopped>| match stop.unwrap().reason {
        StopReason::Exception { text, caught, .. } => (text, caught),
        other => panic!("{other:?}"),
    };
    // Thrown by a library, but caught by the program.
    let (what, caught) = text(d.next());
    assert_eq!(
        (what.as_str(), caught),
        ("NumberFormatException: For input string: \"x\"", true)
    );
    let (frames, _) = d.session.frames(d.at(0).thread, 0, 20).unwrap();
    let own = frames.iter().position(|f| f.class.starts_with("shop.")).unwrap();
    assert_eq!(d.place(own as u32), "shop.Stops.exceptions @parses");
    // Nobody catches this one.
    let (what, caught) = text(d.go_on());
    assert_eq!((what.as_str(), caught), ("IllegalStateException: last", false));
    assert_eq!(
        d.place(0),
        "shop.Stops.fail throw new IllegalStateException(message);"
    );
    let first = &d.session.variables(d.at(0)).unwrap()[0];
    assert_eq!(first.role, Role::Exception);
    assert_eq!(
        write(first),
        "IllegalStateException java.lang.IllegalStateException: last"
    );
    assert_eq!(d.go_on(), None);
}

#[test]
fn several_threads() {
    let Some(mut d) = debug(&["threads"], at_line("work")) else {
        return;
    };
    let first = d.next().unwrap();
    assert!(first.thread_name.starts_with("worker-"));
    let threads = d.session.threads().unwrap();
    let main = threads.iter().find(|t| t.name == "main").unwrap();
    assert!(main.stopped && main.status != ThreadStatus::Ended);
    // Another thread can be looked at, while methods run in the stopped one.
    let at = FrameAt {
        thread: main.id,
        ..d.at(0)
    };
    let (frames, count) = d.session.frames(main.id, 0, 100).unwrap();
    assert_eq!(frames.len(), count as usize);
    let own = frames.iter().position(|f| f.method == "threads").unwrap() as u32;
    let done = d
        .session
        .evaluate(FrameAt { frame: own, ..at }, "done.getCount()");
    assert_eq!(write(&done.unwrap()), "long 2");
    // Each of the two stops once, whether they arrive together or not.
    let second = d.go_on().unwrap();
    assert_ne!(second.thread, first.thread);
    assert_eq!(d.step(Step::Over), "shop.Stops.work calls += twice;");
    assert_eq!(d.stop.as_ref().unwrap().thread, second.thread);
    let gone = d.session.evaluate(
        FrameAt {
            stop: first.id,
            ..d.at(0)
        },
        "1",
    );
    assert!(matches!(gone, Err(Error::Trouble(t)) if t.code == TroubleCode::Gone));
    assert_eq!(d.go_on(), None);
}

#[test]
fn one_thread_stops_while_the_others_run() {
    let mut wishes = at_line("work");
    wishes.breakpoints[0].halt = Halt::Thread;
    let Some(mut d) = debug(&["threads"], wishes) else {
        return;
    };
    let stop = d.next().unwrap();
    let threads = d.session.threads().unwrap();
    let main = threads.iter().find(|t| t.name == "main").unwrap();
    assert!(!main.stopped);
    assert_eq!(d.eval("String.valueOf(number).length()"), "int 1");
    assert_eq!(d.step(Step::Over), "shop.Stops.work calls += twice;");
    assert_eq!(d.stop.as_ref().unwrap().thread, stop.thread);
    d.go_on().unwrap();
    assert_eq!(d.go_on(), None);
}

#[test]
fn a_step_is_shown_before_a_thread_that_stops_meanwhile() {
    let mut wishes = Wishes {
        breakpoints: vec![line(1, "Stops", "hand-off"), line(2, "Stops", "work")],
        ..Wishes::default()
    };
    for b in &mut wishes.breakpoints {
        b.halt = Halt::Thread;
    }
    let Some(mut d) = debug(&["handOff"], wishes) else {
        return;
    };
    let stop = d.next().unwrap();
    assert_eq!(
        d.step(Step::Over),
        "shop.Stops.handOff go.countDown(); Thread.sleep(slow);"
    );
    // The other thread stops while this step waits.
    assert_eq!(d.step(Step::Over), "shop.Stops.handOff calls += 1;");
    assert_eq!(d.stop.as_ref().unwrap().thread, stop.thread);
    let other = d.go_on().unwrap();
    assert_ne!(other.thread, stop.thread);
    assert_eq!(d.place(0), "shop.Stops.work @work");
    assert_eq!(d.go_on(), None);
}

/// Wait for the actual sleep, even on a busy runner. If the thread returned
/// between the status request and the pause, catch it on the next iteration.
fn pause_in_sleep(d: &mut Debuggee) -> (Stopped, Vec<FrameInfo>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(Instant::now() < deadline, "main never slept");
        std::thread::sleep(Duration::from_millis(10));
        let threads = d.session.threads().unwrap();
        if !threads
            .iter()
            .any(|t| t.name == "main" && t.status == ThreadStatus::Sleeping)
        {
            continue;
        }
        d.session.pause().unwrap();
        let stop = d.next().unwrap();
        let (frames, _) = d.session.frames(stop.thread, 0, 50).unwrap();
        if frames
            .first()
            .is_some_and(|f| f.class == "java.lang.Thread" && f.method.starts_with("sleep"))
            && frames
                .iter()
                .any(|f| f.class == "shop.Stops" && f.method == "waits")
        {
            return (stop, frames);
        }
        d.session.resume().unwrap();
    }
}

#[test]
fn pause_and_continue() {
    let Some(mut d) = debug(&["waits"], Wishes::default()) else {
        return;
    };
    let (stop, frames) = pause_in_sleep(&mut d);
    assert_eq!((stop.reason, stop.can_run), (StopReason::Pause, false));
    assert_eq!(stop.thread_name, "main");
    let own = frames.iter().position(|f| f.method == "waits").unwrap() as u32;
    // Fields and variables can be read, but nothing can run.
    assert!(d.eval_at(own, "i + calls").starts_with("long "));
    assert_eq!(d.eval_at(own, "String.valueOf(i)"), "CannotRun ");
    assert_eq!(
        d.step(Step::Over),
        "shop.Stops.waits for (long i = 0; i < 1_000_000; i++) {"
    );
    d.session.resume().unwrap();
    // A breakpoint can be set while the program runs.
    let mut sometimes = line(4, "Stops", "waits");
    sometimes.condition = "i % 5 == 0".into();
    let wishes = Wishes {
        breakpoints: vec![sometimes],
        ..Wishes::default()
    };
    d.session.wish(wishes).unwrap();
    d.next().unwrap();
    assert_eq!(d.eval("i % 5"), "long 0");
    assert_eq!(d.eval("i = 2_000_000"), "long 2000000");
    d.session.wish(Wishes::default()).unwrap();
    assert_eq!(d.go_on(), None);
}

#[test]
fn pause_in_a_library_differs_from_stepping_into_it_or_setting_a_breakpoint() {
    // A mapped wrapper reproduces the Java frames above the native sleep
    // even on JDKs with no line tables or a directly native Thread.sleep.
    let Some(mut d) = debug_with(&["waits"], Wishes::default(), |dir, files| {
        let stops = dir.join("Stops.java");
        std::fs::write(
            &stops,
            source("Stops").replace("Thread.sleep(5);", "lib.Clock.nap();"),
        )
        .unwrap();
        *files.iter_mut().find(|p| p.ends_with("Stops.java")).unwrap() = stops;
        let clock = dir.join("Clock.java");
        std::fs::write(
            &clock,
            r#"package lib;
public class Clock {
    static int ticks;
    public static void nap() throws InterruptedException {
        ticks++;
        Thread.sleep(50);
        ticks++;
    }
}"#,
        )
        .unwrap();
        files.push(clock);
    }) else {
        return;
    };
    let (_, frames) = pause_in_sleep(&mut d);
    assert!(frames.iter().any(|f| f.class == "lib.Clock" && f.line.is_some()));
    assert_eq!(
        d.step(Step::Over),
        "shop.Stops.waits for (long i = 0; i < 1_000_000; i++) {"
    );
    assert_eq!(d.step(Step::Over), "shop.Stops.waits @waits");
    assert_eq!(d.step(Step::ForceInto), "lib.Clock.nap ?");
    assert_eq!(d.step(Step::Over), "lib.Clock.nap ?");

    let mut wishes = at_line("waits");
    wishes.breakpoints[0].place = Place::Method {
        types: vec!["lib.Clock".into()],
        name: "nap".into(),
        from: 1,
        to: u32::MAX,
    };
    d.session.wish(wishes).unwrap();
    assert!(matches!(d.go_on().unwrap().reason, StopReason::Breakpoint { .. }));
    assert_eq!(d.step(Step::Over), "lib.Clock.nap ?");
}

#[test]
fn values_can_be_changed_and_methods_repeated() {
    let Some(mut d) = debug(&["add"], at_line("add-return")) else {
        return;
    };
    d.next().unwrap();
    let list = d.session.variables(d.at(0)).unwrap();
    let this = list[0].children;
    d.session.assign(d.at(0), None, "sum", "a + 40").unwrap();
    assert_eq!(d.eval("sum"), "int 41");
    d.session.assign(d.at(0), this, "total", "sum * 2").unwrap();
    assert_eq!(d.eval("total"), "int 82");
    let of_this = d.session.children(d.at(0), this.unwrap()).unwrap();
    let data = of_this.iter().find(|v| v.name == "data").unwrap();
    d.session.assign(d.at(0), data.children, "1", "'a'").unwrap();
    assert_eq!(d.eval("data"), "int[3] [1, 97, 3]");
    let wrong = d.session.assign(d.at(0), this, "total", "name");
    assert_eq!(wrong.unwrap_err().into_trouble().code, TroubleCode::Mismatch);

    assert_eq!(d.eval("calls"), "int 1");
    d.session.pop_frame(d.at(0)).unwrap();
    d.next().unwrap();
    assert!(d.place(0).starts_with("shop.Stops.main case \"add\""));
    d.go_on().unwrap();
    assert_eq!(d.place(0), "shop.Stops.add @add-return");
    assert_eq!(d.eval("calls + sum"), "int 5");
    assert_eq!(d.go_on(), None);
}

#[test]
fn classes_are_replaced_while_the_program_runs() {
    let wishes = Wishes {
        breakpoints: vec![line(1, "Replaced", "says")],
        ..Wishes::default()
    };
    let Some(mut d) = debug(&["other"], wishes) else {
        return;
    };
    d.next().unwrap();
    let compile = |from: &str, to: &str| {
        let dir = d.world.scratch.path().join("new");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Replaced.java");
        let text = source("Replaced");
        assert!(text.contains(from));
        std::fs::write(&file, text.replace(from, to)).unwrap();
        javac(&d.world.jdk, &[Path::new("-d"), &dir, &file]).unwrap();
        std::fs::read(dir.join("shop/Replaced.class")).unwrap()
    };
    let better = compile("\"old\"", "\"new\"");
    let other = compile("static String word()", "static int more; static String word()");
    let names = |class: Vec<u8>| [("shop.Replaced".to_owned(), class)];
    assert_eq!(d.session.replace(&names(better)).unwrap(), 1);
    let refused = d.session.replace(&names(other)).unwrap_err();
    assert!(matches!(refused, Error::Refused(64)), "{refused:?}");
    // The breakpoint is still there.
    d.go_on().unwrap();
    assert_eq!(d.place(0), "shop.Replaced.main @says");
    d.go_on().unwrap();
    assert_eq!(d.go_on(), None);
    assert_eq!(d.output()[1..4], ["new", "new", "new"]);
}

#[test]
fn a_method_is_replaced_while_it_runs() {
    let wishes = Wishes {
        breakpoints: vec![line(1, "Replaced", "word")],
        ..Wishes::default()
    };
    let Some(mut d) = debug(&["other"], wishes) else {
        return;
    };
    d.next().unwrap();
    let dir = d.world.scratch.path().join("new");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Replaced.java");
    std::fs::write(&file, source("Replaced").replace("\"old\"", "\"new\"")).unwrap();
    javac(&d.world.jdk, &[Path::new("-d"), &dir, &file]).unwrap();
    let class = std::fs::read(dir.join("shop/Replaced.class")).unwrap();
    assert_eq!(
        d.session.replace(&[("shop.Replaced".to_owned(), class)]).unwrap(),
        1
    );

    // Careless questions about the old code would end the JVM.
    let (frames, _) = d.session.frames(d.at(0).thread, 0, 9).unwrap();
    let seen: Vec<_> = frames.iter().map(|f| (f.method.as_str(), f.obsolete)).collect();
    assert_eq!(seen[..2], [("", true), ("main", false)]);
    assert_eq!(d.session.variables(d.at(0)).unwrap(), []);
    assert_eq!(d.eval("1 + 1"), "int 2");
    // It can be left, or called again in its new version.
    d.session.pop_frame(d.at(0)).unwrap();
    d.next().unwrap();
    assert_eq!(d.place(0), "shop.Replaced.main @says");
    d.go_on().unwrap();
    assert_eq!(d.place(0), "shop.Replaced.word @word");
    assert_eq!(d.step(Step::Out), "shop.Replaced.main @says");
    while d.go_on().is_some() {}
    assert_eq!(d.output()[1..4], ["new", "new", "new"]);
}

/// The user interface asks for everything at once.
#[test]
fn questions_wait_for_each_other() {
    let Some(mut d) = debug(&["loop"], at_line("loop")) else {
        return;
    };
    for _ in 0..3 {
        d.next().unwrap();
        let (session, at) = (&d.session, d.at(0));
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    for _ in 0..30 {
                        let value = session.evaluate(at, "String.valueOf(n).length()").unwrap();
                        assert_eq!(write(&value), "int 1");
                    }
                });
                scope.spawn(|| {
                    for _ in 0..60 {
                        let (frames, count) = session.frames(at.thread, 0, 9).unwrap();
                        assert_eq!(frames.len(), count as usize);
                        let threads = session.threads().unwrap();
                        assert!(threads.iter().all(|t| t.stopped));
                    }
                });
            }
        });
        // Going on does not wait for the rest.
        std::thread::scope(|scope| {
            scope.spawn(|| session.variables(at));
            session.resume().unwrap();
        });
    }
}

#[test]
fn a_method_that_takes_too_long() {
    let Some(mut d) = debug(&["add"], at_line("add")) else {
        return;
    };
    d.next().unwrap();
    assert_eq!(d.eval("slow()"), "Timeout ");
    assert_eq!(d.eval("a + b"), "Busy ");
    assert!(d.session.status().stop.is_some());
    // The program can go on at any time, and ends once the method has.
    d.session.resume().unwrap();
    assert!(d.session.status().stop.is_none());
    assert_eq!(d.next(), None);
}
