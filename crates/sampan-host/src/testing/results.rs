//! What the runner reports, and the tree that is made of it.
//!
//! The other end of the connection is `runner/Wire.java`. Every message starts
//! with a letter. Numbers are big-endian, and texts follow their length.

use crate::run::Utf8Stream;
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};
use std::io::{self, Read};
use std::time::Instant;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TestState {
    Waiting,
    Running,
    Passed,
    /// What was asserted is not true.
    Failed,
    /// Something else went wrong.
    Broken,
    Skipped,
    /// The program ended before this was done.
    Stopped,
}

impl TestState {
    fn is_bad(self) -> bool {
        matches!(self, TestState::Failed | TestState::Broken)
    }

    fn is_over(self) -> bool {
        !matches!(self, TestState::Waiting | TestState::Running)
    }
}

/// A test, or something that contains tests.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestNode {
    pub id: u32,
    /// 0 at the top.
    pub parent: u32,
    pub is_test: bool,
    pub name: String,
    /// The binary name, or nothing if it does not belong to a class.
    pub class_name: String,
    pub method: String,
    pub state: TestState,
    pub millis: Option<u32>,
    /// What went wrong, or why it was skipped.
    pub message: String,
    /// Whether it is known what was expected and what came out instead.
    pub is_comparison: bool,
    /// Where it went wrong, if that is in the project.
    pub place: Option<TestPlace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestPlace {
    pub path: String,
    /// Counted from 0.
    pub line: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestSummary {
    pub total: u32,
    pub passed: u32,
    /// Including those that are broken.
    pub failed: u32,
    pub skipped: u32,
    pub millis: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestTree {
    pub nodes: Vec<TestNode>,
    pub summary: TestSummary,
}

/// The two sides of an assertion that is not true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestComparison {
    pub expected: String,
    pub actual: String,
}

#[derive(Debug, PartialEq)]
pub enum Message {
    Node {
        id: u32,
        parent: u32,
        is_test: bool,
        name: String,
        class_name: String,
        method: String,
        key: String,
    },
    Start {
        id: u32,
    },
    End {
        id: u32,
        state: TestState,
        micros: u64,
        message: String,
        trace: String,
        comparison: Option<TestComparison>,
    },
    Output {
        id: u32,
        is_error: bool,
        bytes: Vec<u8>,
    },
    Done,
}

/// Nothing that is sent on purpose is longer.
const LONGEST: usize = 256 * 1024 * 1024;

fn number<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn int(input: &mut impl Read) -> io::Result<u32> {
    number(input).map(u32::from_be_bytes)
}

fn flag(input: &mut impl Read) -> io::Result<bool> {
    number(input).map(|[b]: [u8; 1]| b != 0)
}

fn bytes(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let length = int(input)? as usize;
    if length > LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::with_capacity(length.min(1 << 20));
    input.take(length as u64).read_to_end(&mut bytes)?;
    if bytes.len() < length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

fn text(input: &mut impl Read) -> io::Result<String> {
    let bytes = bytes(input)?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

/// Reads the word that every connection starts with.
pub fn read_word(input: &mut impl Read) -> io::Result<String> {
    text(input)
}

pub fn read(input: &mut impl Read) -> io::Result<Message> {
    let [kind] = number(input)?;
    Ok(match kind {
        b'N' => Message::Node {
            id: int(input)?,
            parent: int(input)?,
            is_test: flag(input)?,
            name: text(input)?,
            class_name: text(input)?,
            method: text(input)?,
            key: text(input)?,
        },
        b'S' => Message::Start { id: int(input)? },
        b'E' => Message::End {
            id: int(input)?,
            state: match number(input)? {
                [0] => TestState::Passed,
                [1] => TestState::Failed,
                [2] => TestState::Broken,
                _ => TestState::Skipped,
            },
            micros: number(input).map(u64::from_be_bytes)?,
            message: text(input)?,
            trace: text(input)?,
            comparison: if flag(input)? {
                Some(TestComparison {
                    expected: text(input)?,
                    actual: text(input)?,
                })
            } else {
                None
            },
        },
        b'O' => Message::Output {
            id: int(input)?,
            is_error: flag(input)?,
            bytes: bytes(input)?,
        },
        b'D' => Message::Done,
        _ => return Err(io::ErrorKind::InvalidData.into()),
    })
}

/// A line of a stack trace that has a place in a file.
#[derive(Debug, PartialEq)]
pub struct Frame<'t> {
    /// The binary name.
    pub class: &'t str,
    /// Counted from 1.
    pub line: u32,
}

pub fn frames(trace: &str) -> impl Iterator<Item = Frame<'_>> {
    trace.lines().filter_map(|line| {
        let (name, place) = line.trim_start().strip_prefix("at ")?.split_once('(')?;
        Some(Frame {
            class: class_of(name)?,
            line: place.strip_suffix(')')?.rsplit_once(':')?.1.parse().ok()?,
        })
    })
}

/// `com.acme.Order` for `java.base/com.acme.Order.pay`.
fn class_of(name: &str) -> Option<&str> {
    let name = name.rsplit('/').next().unwrap_or(name);
    name.rsplit_once('.').map(|(class, _)| class)
}

/// Leaves out how the framework came to the test, which is at the end of each
/// part of a stack trace, and what an assertion does to fail, which is at the
/// start of the first one. Neither tells why a test has failed.
///
/// Of a comparison that is shown anyway, only the first line is said again.
fn shorten(trace: &str, is_comparison: bool) -> String {
    const FRAMEWORKS: [&str; 8] = [
        "java.",
        "jdk.",
        "sun.",
        "org.junit.",
        "junit.",
        "sampan.runner.",
        "org.springframework.test.context.junit",
        "org.mockito.junit.",
    ];
    const ASSERTIONS: [&str; 5] = [
        "org.junit.",
        "junit.framework.",
        "org.assertj.core.",
        "org.hamcrest.",
        "org.opentest4j.",
    ];
    let is_frame = |line: &str| {
        let line = line.trim_start();
        line.starts_with("at ") || line.starts_with("... ")
    };
    let is_of = |line: &str, packages: &[&str]| {
        let name = line.trim_start().strip_prefix("at ");
        let class = name.and_then(|l| l.split('(').next()).and_then(class_of);
        class.is_some_and(|c| packages.iter().any(|p| c.starts_with(p)))
    };
    let is_noise = |line: &str| line.trim_start().starts_with("... ") || is_of(line, &FRAMEWORKS);
    let mut out = String::with_capacity(trace.len());
    let lines: Vec<&str> = trace.lines().collect();
    let mut i = 0;
    let said = lines.iter().position(|l| is_frame(l)).unwrap_or(0);
    if is_comparison && said > 1 {
        out = format!("{} …\n", lines[0]);
        i = said;
    }
    while i < lines.len() {
        let end = (i..lines.len())
            .find(|&j| !is_frame(lines[j]))
            .unwrap_or(lines.len());
        let mut kept = &lines[i..end];
        while let [rest @ .., last] = kept
            && is_noise(last)
        {
            kept = rest;
        }
        if !out.lines().any(is_frame) {
            while let [first, rest @ ..] = kept
                && is_of(first, &ASSERTIONS)
            {
                kept = rest;
            }
        }
        // Something that happened inside of a framework has nothing else.
        let shown = if kept.is_empty() { &lines[i..end] } else { kept };
        // What is not a frame follows the frames.
        for line in shown.iter().chain(lines.get(end)) {
            out.push_str(line);
            out.push('\n');
        }
        i = end + 1;
    }
    out
}

/// Makes what was said stand out from where it was said.
fn paint(trace: &str) -> String {
    let mut out = String::new();
    for line in trace.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("at ") || trimmed.starts_with("... ") || trimmed.is_empty() {
            out.push_str(line);
        } else {
            out.push_str(&format!("\u{1b}[31m{line}\u{1b}[0m"));
        }
        out.push('\n');
    }
    out
}

/// Reads both sides from a message, for assertions that only say them.
fn comparison_in(message: &str) -> Option<TestComparison> {
    let found = |expected: &str, actual: &str| {
        Some(TestComparison {
            expected: expected.to_owned(),
            actual: actual.to_owned(),
        })
    };
    // JUnit: `expected:<1> but was:<2>`, with spaces since JUnit 5.
    let rest = message.split_once("expected:").map(|(_, rest)| rest.trim_start());
    if let Some(rest) = rest.and_then(|r| r.strip_prefix('<'))
        && let Some((expected, actual)) = rest.split_once("> but was:")
        && let Some(actual) = actual
            .trim_start()
            .strip_prefix('<')
            .and_then(|a| a.trim_end().strip_suffix('>'))
    {
        return found(expected, actual);
    }
    // Hamcrest: `Expected: is <5>` and `but: was <4>` in lines of their own.
    let mut lines = message.lines().map(str::trim);
    let expected = lines.by_ref().find_map(|l| l.strip_prefix("Expected: "))?;
    let actual = lines.find_map(|l| l.strip_prefix("but: "))?;
    found(
        expected.strip_prefix("is ").unwrap_or(expected),
        actual.strip_prefix("was ").unwrap_or(actual),
    )
}

/// Assertions speak for themselves. For everything else, the name of the
/// exception is the most important part.
fn summarize(message: &str, state: TestState) -> String {
    const ENOUGH: usize = 2000;
    let message = message.trim();
    let is_name = |text: &str| {
        text.contains('.')
            && text
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '$'))
    };
    let (name, text) = match message.split_once(": ") {
        Some((name, text)) if is_name(name) => (name, text.trim()),
        _ if is_name(message) => (message, ""),
        _ => ("", message),
    };
    let simple = name.rsplit(['.', '$']).next().unwrap_or(name);
    let said = match (simple, text) {
        ("", text) => text.to_owned(),
        (simple, "") => simple.to_owned(),
        (_, text) if state == TestState::Failed => text.to_owned(),
        (simple, text) => format!("{simple}: {text}"),
    };
    said.chars().take(ENOUGH).collect()
}

struct Node {
    shown: TestNode,
    /// What the runner needs to run exactly this again.
    key: String,
    job: usize,
    children: Vec<u32>,
    is_started: bool,
    /// What was reported for this and not for something inside of it.
    own: Option<TestState>,
    micros: u64,
    comparison: Option<TestComparison>,
}

/// A test that is to be run again.
#[derive(Debug, PartialEq, Eq)]
pub struct Rerun {
    pub job: usize,
    pub class_name: String,
    /// `None` for a whole class.
    pub key: Option<String>,
}

/// The results of one run. It can have several jobs, one for each module.
#[derive(Default)]
pub struct Results {
    nodes: Vec<Node>,
    /// The nodes for the modules, if there are several.
    modules: Vec<u32>,
    job: usize,
    /// The runner of each job starts to count from 1 again.
    base: u32,
    changed: BTreeSet<u32>,
    began: Option<Instant>,
    millis: u32,
    /// The standard output and the error output.
    texts: [Utf8Stream; 2],
}

impl Results {
    /// `modules` are the names of the modules whose tests are run.
    pub fn new(modules: &[String]) -> Self {
        let mut results = Results::default();
        if modules.len() > 1 {
            for (job, name) in modules.iter().enumerate() {
                results.job = job;
                let id = results.add(
                    0,
                    false,
                    name.clone(),
                    String::new(),
                    String::new(),
                    String::new(),
                );
                results.modules.push(id);
            }
        }
        results
    }

    pub fn begin(&mut self, job: usize) {
        self.job = job;
        self.base = self.nodes.len() as u32;
        self.texts = Default::default();
        if let Some(&module) = self.modules.get(job) {
            self.node_mut(module).is_started = true;
            self.refresh(module);
        }
    }

    /// The job has ended. What was going on will not be finished.
    pub fn end(&mut self) {
        for id in (1..=self.nodes.len() as u32).rev() {
            let job = self.job;
            let node = self.node_mut(id);
            if node.job != job || node.own.is_some() {
                continue;
            }
            match node.shown.state {
                TestState::Running if node.children.is_empty() => node.own = Some(TestState::Stopped),
                TestState::Running => node.own = Some(TestState::Passed),
                _ => continue,
            }
            self.refresh(id);
        }
    }

    /// Takes a message and returns what has to be printed, and for which node.
    /// `locate` finds the line of a test class that a stack trace is about.
    pub fn take(
        &mut self,
        message: Message,
        locate: impl FnOnce(&str, &str) -> Option<TestPlace>,
    ) -> Option<(u32, String)> {
        match message {
            Message::Node {
                id,
                parent,
                is_test,
                name,
                class_name,
                method,
                key,
            } => {
                let parent = self.number(parent);
                let added = self.add(parent, is_test, name, class_name, method, key);
                debug_assert_eq!(added, self.base + id);
                None
            }
            Message::Start { id } => {
                let id = self.known(id)?;
                self.began.get_or_insert_with(Instant::now);
                self.node_mut(id).is_started = true;
                self.refresh(id);
                None
            }
            Message::End {
                id,
                state,
                micros,
                message,
                trace,
                comparison,
            } => {
                let id = self.known(id)?;
                let comparison = comparison.or_else(|| {
                    (state == TestState::Failed)
                        .then(|| comparison_in(&message))
                        .flatten()
                });
                let said = summarize(&message, state);
                let is_comparison = comparison.is_some();
                let node = self.node_mut(id);
                node.own = Some(state);
                node.micros = micros;
                node.shown.is_comparison = is_comparison;
                node.comparison = comparison;
                if !trace.is_empty() {
                    node.shown.place = locate(&node.shown.class_name, &trace);
                }
                node.shown.message = said.clone();
                self.changed.insert(id);
                self.skip_below(id, if state == TestState::Skipped { &said } else { "" });
                self.refresh(id);
                match (trace.as_str(), state) {
                    ("", TestState::Skipped) if !said.is_empty() => {
                        Some((id, format!("\u{1b}[33m{said}\u{1b}[0m\n")))
                    }
                    ("", _) => None,
                    (trace, _) => Some((id, paint(&shorten(trace, is_comparison)))),
                }
            }
            Message::Output { id, is_error, bytes } => {
                let id = self.number(id);
                let text = self.texts[usize::from(is_error)].push(&bytes);
                (!text.is_empty()).then_some((id, text))
            }
            Message::Done => None,
        }
    }

    /// The number of a node of the runner. Its 0 stands for the whole job.
    fn number(&self, id: u32) -> u32 {
        match id {
            0 => self.modules.get(self.job).copied().unwrap_or(0),
            id => (self.base + id).min(self.nodes.len() as u32),
        }
    }

    fn known(&self, id: u32) -> Option<u32> {
        (id > 0 && self.base + id <= self.nodes.len() as u32).then_some(self.base + id)
    }

    fn node(&self, id: u32) -> &Node {
        &self.nodes[id as usize - 1]
    }

    fn node_mut(&mut self, id: u32) -> &mut Node {
        &mut self.nodes[id as usize - 1]
    }

    fn add(
        &mut self,
        parent: u32,
        is_test: bool,
        name: String,
        class_name: String,
        method: String,
        key: String,
    ) -> u32 {
        let id = self.nodes.len() as u32 + 1;
        // Tests that are made while others run belong to the same code.
        let (class_name, method) = match parent {
            0 => (class_name, method),
            _ if !class_name.is_empty() => (class_name, method),
            parent => {
                let above = &self.node(parent).shown;
                (above.class_name.clone(), above.method.clone())
            }
        };
        self.nodes.push(Node {
            shown: TestNode {
                id,
                parent,
                is_test,
                name,
                class_name,
                method,
                state: TestState::Waiting,
                millis: None,
                message: String::new(),
                is_comparison: false,
                place: None,
            },
            key,
            job: self.job,
            children: Vec::new(),
            is_started: false,
            own: None,
            micros: 0,
            comparison: None,
        });
        if parent != 0 {
            self.node_mut(parent).children.push(id);
        }
        self.changed.insert(id);
        id
    }

    /// When a class is done, nobody will hear of its other tests.
    fn skip_below(&mut self, id: u32, why: &str) {
        for child in self.node(id).children.clone() {
            self.skip_below(child, why);
            let node = self.node_mut(child);
            if node.shown.state == TestState::Waiting {
                node.own = Some(TestState::Skipped);
                node.shown.state = TestState::Skipped;
                node.shown.message = why.to_owned();
                self.changed.insert(child);
            }
        }
    }

    /// Works out the state of a node and of everything above it.
    fn refresh(&mut self, mut id: u32) {
        while id != 0 {
            let state = self.state(id);
            let micros = if state.is_over() { self.micros(id) } else { 0 };
            let node = self.node_mut(id);
            let millis = state
                .is_over()
                .then_some(((micros + 500) / 1000) as u32)
                .filter(|_| state != TestState::Skipped);
            if node.shown.state == state && node.shown.millis == millis {
                return;
            }
            node.shown.state = state;
            node.shown.millis = millis;
            let parent = node.shown.parent;
            self.changed.insert(id);
            id = parent;
        }
    }

    fn state(&self, id: u32) -> TestState {
        let node = self.node(id);
        let mut inside = node.children.iter().map(|c| self.node(*c).shown.state);
        let is_over = match node.own {
            Some(_) => true,
            None => !node.is_started && !node.children.is_empty() && inside.clone().all(TestState::is_over),
        };
        if !is_over {
            let is_busy = node.is_started || inside.any(|s| s != TestState::Waiting);
            return if is_busy {
                TestState::Running
            } else {
                TestState::Waiting
            };
        }
        match node.own {
            Some(own) if own.is_bad() || node.children.is_empty() => own,
            _ if inside.clone().any(TestState::is_bad) => TestState::Failed,
            _ if inside.clone().any(|s| s == TestState::Stopped || !s.is_over()) => TestState::Stopped,
            _ if inside.all(|s| s == TestState::Skipped) => TestState::Skipped,
            _ => TestState::Passed,
        }
    }

    fn micros(&self, id: u32) -> u64 {
        let node = self.node(id);
        match node.micros {
            0 => node.children.iter().map(|c| self.micros(*c)).sum(),
            own => own,
        }
    }

    pub fn summary(&self) -> TestSummary {
        let mut sum = TestSummary {
            millis: self.millis,
            ..Default::default()
        };
        for node in &self.nodes {
            // Something with a method is a test that may turn out to be many.
            let is_single = node.children.is_empty() && (node.shown.is_test || !node.shown.method.is_empty());
            let is_broken = !is_single && node.own.is_some_and(TestState::is_bad);
            if !is_single && !is_broken {
                continue;
            }
            sum.total += 1;
            match node.shown.state {
                TestState::Passed => sum.passed += 1,
                TestState::Skipped => sum.skipped += 1,
                state if state.is_bad() => sum.failed += 1,
                _ => {}
            }
        }
        sum
    }

    /// What has changed since this was called the last time.
    pub fn news(&mut self) -> Option<(Vec<TestNode>, TestSummary)> {
        if self.changed.is_empty() {
            return None;
        }
        if let Some(began) = self.began {
            self.millis = began.elapsed().as_millis() as u32;
        }
        let changed = std::mem::take(&mut self.changed);
        let nodes = changed
            .into_iter()
            .map(|id| self.node(id).shown.clone())
            .collect();
        Some((nodes, self.summary()))
    }

    pub fn tree(&self) -> TestTree {
        TestTree {
            nodes: self.nodes.iter().map(|n| n.shown.clone()).collect(),
            summary: self.summary(),
        }
    }

    pub fn get(&self, id: u32) -> Option<&TestNode> {
        self.nodes.get((id as usize).checked_sub(1)?).map(|n| &n.shown)
    }

    /// The job a node belongs to.
    pub fn job_of(&self, id: u32) -> Option<usize> {
        self.nodes.get((id as usize).checked_sub(1)?).map(|n| n.job)
    }

    pub fn comparison(&self, id: u32) -> Option<TestComparison> {
        self.nodes.get((id as usize).checked_sub(1)?)?.comparison.clone()
    }

    /// A node and everything inside of it.
    pub fn below(&self, id: u32) -> HashSet<u32> {
        let mut found = HashSet::new();
        let mut open = vec![id];
        while let Some(id) = open.pop() {
            if found.insert(id) && self.get(id).is_some() {
                open.extend(&self.node(id).children);
            }
        }
        found
    }

    /// How to run a node again. `None` if it is a whole module.
    pub fn rerun(&self, id: u32) -> Option<Rerun> {
        let node = self.nodes.get((id as usize).checked_sub(1)?)?;
        let shown = &node.shown;
        let is_class = !shown.is_test
            && shown.method.is_empty()
            && (shown.class_name.ends_with(&format!(".{}", shown.name)) || shown.class_name == shown.name);
        (!shown.class_name.is_empty()).then(|| Rerun {
            job: node.job,
            class_name: shown.class_name.clone(),
            key: (!is_class && !node.key.is_empty()).then(|| node.key.clone()),
        })
    }

    /// What has to be run again to see whether it is fine now.
    pub fn failed(&self) -> Vec<Rerun> {
        let mut found: Vec<Rerun> = Vec::new();
        for node in &self.nodes {
            let is_bad = node.own.is_some_and(TestState::is_bad);
            if !is_bad || node.shown.class_name.is_empty() {
                continue;
            }
            let again = Rerun {
                job: node.job,
                class_name: node.shown.class_name.clone(),
                key: (node.shown.is_test && !node.key.is_empty()).then(|| node.key.clone()),
            };
            if !found.contains(&again) {
                found.push(again);
            }
        }
        // Single tests are included when their class is run.
        let whole: HashSet<(usize, String)> = found
            .iter()
            .filter(|a| a.key.is_none())
            .map(|a| (a.job, a.class_name.clone()))
            .collect();
        found.retain(|a| a.key.is_none() || !whole.contains(&(a.job, a.class_name.clone())));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, parent: u32, name: &str) -> Message {
        let is_test = name.chars().next().is_some_and(char::is_lowercase);
        Message::Node {
            id,
            parent,
            is_test,
            name: name.to_owned(),
            class_name: if is_test { "A".into() } else { name.to_owned() },
            method: if is_test { name.to_owned() } else { String::new() },
            key: format!("#{name}"),
        }
    }

    fn end(id: u32, state: TestState) -> Message {
        let is_bad = state.is_bad();
        Message::End {
            id,
            state,
            micros: 1500,
            message: if is_bad {
                "x.Error: oh no".into()
            } else {
                String::new()
            },
            trace: if is_bad {
                "x.Error: oh no\n\tat A.b(A.java:7)".into()
            } else {
                String::new()
            },
            comparison: None,
        }
    }

    fn feed(results: &mut Results, messages: Vec<Message>) -> Vec<(u32, String)> {
        let locate = |_: &str, trace: &str| {
            let frame = frames(trace).next()?;
            Some(TestPlace {
                path: frame.class.to_owned(),
                line: frame.line - 1,
            })
        };
        messages
            .into_iter()
            .filter_map(|m| results.take(m, locate))
            .collect()
    }

    fn states(results: &Results) -> String {
        let show = |n: &Node| format!("{}:{:?}", n.shown.name, n.shown.state);
        results.nodes.iter().map(show).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn states_spread_to_the_top() {
        let mut r = Results::new(&["app".to_owned()]);
        r.begin(0);
        feed(
            &mut r,
            vec![node(1, 0, "A"), node(2, 1, "a"), node(3, 1, "b"), node(4, 1, "c")],
        );
        assert_eq!(states(&r), "A:Waiting a:Waiting b:Waiting c:Waiting");
        feed(&mut r, vec![Message::Start { id: 1 }, Message::Start { id: 2 }]);
        assert_eq!(states(&r), "A:Running a:Running b:Waiting c:Waiting");
        r.news().unwrap();
        assert!(r.news().is_none(), "nothing has happened since");
        let printed = feed(&mut r, vec![end(2, TestState::Failed)]);
        assert_eq!(
            printed,
            [(
                2,
                "\u{1b}[31mx.Error: oh no\u{1b}[0m\n\tat A.b(A.java:7)\n".to_owned()
            )]
        );
        assert_eq!(r.get(2).unwrap().message, "oh no");
        assert_eq!(r.get(2).unwrap().place.as_ref().unwrap().line, 6);
        feed(
            &mut r,
            vec![
                Message::Start { id: 3 },
                end(3, TestState::Passed),
                end(1, TestState::Passed),
            ],
        );
        assert_eq!(states(&r), "A:Failed a:Failed b:Passed c:Skipped");
        let (changed, summary) = r.news().unwrap();
        assert_eq!(changed.len(), 4);
        assert_eq!(
            (summary.total, summary.passed, summary.failed, summary.skipped),
            (3, 1, 1, 1)
        );
        assert_eq!(
            r.failed(),
            [Rerun {
                job: 0,
                class_name: "A".into(),
                key: Some("#a".into())
            }]
        );
        assert_eq!(r.below(1), HashSet::from([1, 2, 3, 4]));
    }

    #[test]
    fn a_class_that_fails_itself_counts() {
        let mut r = Results::new(&[]);
        r.begin(0);
        feed(
            &mut r,
            vec![
                node(1, 0, "A"),
                node(2, 1, "a"),
                Message::Start { id: 1 },
                end(1, TestState::Broken),
            ],
        );
        assert_eq!(states(&r), "A:Broken a:Skipped");
        assert_eq!(r.get(1).unwrap().message, "Error: oh no");
        let s = r.summary();
        assert_eq!((s.total, s.failed, s.skipped), (2, 1, 1));
        assert_eq!(r.failed()[0].key, None, "the whole class is run again");
    }

    #[test]
    fn what_was_running_when_the_program_ended() {
        let mut r = Results::new(&["core".to_owned(), "app".to_owned()]);
        r.begin(0);
        feed(
            &mut r,
            vec![
                node(1, 0, "A"),
                node(2, 1, "a"),
                node(3, 1, "b"),
                Message::Start { id: 2 },
            ],
        );
        r.end();
        assert_eq!(
            states(&r),
            "core:Stopped app:Waiting A:Stopped a:Stopped b:Waiting"
        );
        r.begin(1);
        let messages = vec![node(1, 0, "B"), node(2, 1, "a"), end(2, TestState::Passed)];
        feed(&mut r, messages);
        assert_eq!(r.get(6).unwrap().parent, 2, "below its module");
        r.end();
        assert_eq!(
            states(&r),
            "core:Stopped app:Passed A:Stopped a:Stopped b:Waiting B:Passed a:Passed"
        );
    }

    #[test]
    fn stack_traces_end_with_the_test() {
        let trace = "org.opentest4j.AssertionFailedError: 金额不对
	at org.junit.jupiter.api.AssertionUtils.fail(AssertionUtils.java:55)
	at org.junit.jupiter.api.Assertions.assertEquals(Assertions.java:1)
	at app//shop.PriceTest.adds(PriceTest.java:12)
	at java.base/jdk.internal.reflect.NativeMethodAccessorImpl.invoke0(Native Method)
	at org.junit.platform.commons.util.ReflectionUtils.invokeMethod(ReflectionUtils.java:725)
	at java.base/java.util.ArrayList.forEach(ArrayList.java:1511)
Caused by: java.io.IOException: gone
	at java.base/java.io.File.read(File.java:3)
	... 70 more
";
        assert_eq!(
            shorten(trace, true),
            "org.opentest4j.AssertionFailedError: 金额不对
	at app//shop.PriceTest.adds(PriceTest.java:12)
Caused by: java.io.IOException: gone
	at java.base/java.io.File.read(File.java:3)
	... 70 more
"
        );
        let long = trace.replace("金额不对", "expected: <a\nb> but was: <a\nc>");
        assert!(
            shorten(&long, true)
                .starts_with("org.opentest4j.AssertionFailedError: expected: <a …\n\tat app//")
        );
        assert!(shorten(&long, false).contains("\nc>\n\tat app//"));
        let found: Vec<_> = frames(trace).map(|f| (f.class, f.line)).collect();
        assert_eq!(found[2], ("shop.PriceTest", 12));
    }

    #[test]
    fn comparisons_are_read_from_messages() {
        let read = |text: &str| comparison_in(text).map(|c| (c.expected, c.actual));
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(
            read("java.lang.AssertionError: total expected:<42> but was:<41>"),
            pair("42", "41")
        );
        assert_eq!(read("x: expected: <a\nb> but was: <a>"), pair("a\nb", "a"));
        assert_eq!(
            read("java.lang.AssertionError: \nExpected: is <5>\n     but: was <4>"),
            pair("<5>", "<4>")
        );
        assert_eq!(read("expected at least one"), None);
        assert_eq!(read("no luck"), None);
    }

    #[test]
    fn messages_as_they_are_sent() {
        let mut sent: Vec<u8> = vec![b'E', 0, 0, 0, 3, 1];
        sent.extend(2500u64.to_be_bytes());
        for text in ["坏了", ""] {
            sent.extend((text.len() as u32).to_be_bytes());
            sent.extend(text.as_bytes());
        }
        sent.push(0);
        sent.push(b'D');
        let mut input = sent.as_slice();
        assert_eq!(
            read(&mut input).unwrap(),
            Message::End {
                id: 3,
                state: TestState::Failed,
                micros: 2500,
                message: "坏了".into(),
                trace: String::new(),
                comparison: None
            }
        );
        assert_eq!(read(&mut input).unwrap(), Message::Done);
        assert!(read(&mut input).is_err(), "the end");
        assert!(read(&mut [b'S', 0].as_slice()).is_err(), "cut off");
        assert!(read(&mut [b'O', 0, 0, 0, 1, 0, 0xff, 0xff, 0xff, 0xff].as_slice()).is_err());
    }
}
