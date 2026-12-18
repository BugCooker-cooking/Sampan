//! The classes a project can use but does not contain: jars and the JDK.

use crate::classfile;
use crate::decl::{Flags, TypeDecl};
use crate::jimage::Image;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zip::ZipArchive;

/// One jar, or the classes of a JDK.
pub struct Archive {
    pub path: PathBuf,
    content: Content,
    /// Canonical name to the name inside the archive.
    types: HashMap<Box<str>, Box<str>>,
    /// Files in `META-INF` that tell what the jar is for: Spring's metadata
    /// and the services it offers.
    pub notes: Vec<Box<str>>,
    loaded: Mutex<HashMap<Box<str>, Option<Arc<TypeDecl>>>>,
}

impl Default for Archive {
    /// Stands in for a file that cannot be read.
    fn default() -> Self {
        Archive {
            path: PathBuf::new(),
            content: Content::Jar(Mutex::new(None)),
            types: HashMap::new(),
            notes: Vec::new(),
            loaded: Mutex::default(),
        }
    }
}

enum Content {
    Jar(Mutex<Option<ZipArchive<BufReader<File>>>>),
    Image(Image),
}

impl Archive {
    pub fn jar(path: &Path) -> std::io::Result<Self> {
        let zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
        let names: Vec<String> = zip.file_names().flatten().map(Into::into).collect();
        let classes = names.iter().filter_map(|n| n.strip_suffix(".class"));
        let types = index(classes.filter(|n| !n.starts_with("META-INF/")));
        let notes = names
            .iter()
            .filter(|n| {
                n.starts_with("META-INF/")
                    && (n.ends_with("configuration-metadata.json") || n.starts_with("META-INF/services/"))
            })
            .map(|n| n.as_str().into())
            .collect();
        // The file is closed again: hundreds of jars would use up the file
        // handles, and Windows does not let Maven replace an open jar.
        Ok(Archive {
            path: path.to_path_buf(),
            types,
            notes,
            content: Content::Jar(Mutex::new(None)),
            loaded: Mutex::default(),
        })
    }

    /// The classes of a JDK: `lib/modules` since Java 9, `rt.jar` before.
    pub fn jdk(home: &Path) -> std::io::Result<Self> {
        let modules = home.join("lib/modules");
        if modules.is_file() {
            let image = Image::open(&modules)?;
            let types = index(image.class_names());
            return Ok(Archive {
                path: modules,
                types,
                notes: Vec::new(),
                content: Content::Image(image),
                loaded: Mutex::default(),
            });
        }
        ["jre/lib/rt.jar", "lib/rt.jar"]
            .iter()
            .map(|p| home.join(p))
            .find(|p| p.is_file())
            .map_or_else(|| Err(std::io::ErrorKind::NotFound.into()), |p| Self::jar(&p))
    }

    /// Canonical names of all named types, nested ones included.
    pub fn type_names(&self) -> impl Iterator<Item = &str> {
        self.types.keys().map(|k| &**k)
    }

    pub fn contains(&self, canonical: &str) -> bool {
        self.types.contains_key(canonical)
    }

    pub fn load(&self, canonical: &str) -> Option<Arc<TypeDecl>> {
        let (key, entry) = self.types.get_key_value(canonical)?;
        if let Some(known) = self.loaded.lock().get(canonical) {
            return known.clone();
        }
        let decl = self
            .read_class(entry)
            .and_then(|bytes| classfile::read(&bytes).ok())
            .map(Arc::new);
        self.loaded.lock().insert(key.clone(), decl.clone());
        decl
    }

    fn read_class(&self, entry: &str) -> Option<Vec<u8>> {
        match &self.content {
            Content::Image(image) => image.class(entry).map(<[u8]>::to_vec),
            Content::Jar(zip) => {
                let mut open = zip.lock();
                if open.is_none() {
                    *open = ZipArchive::new(BufReader::new(File::open(&self.path).ok()?)).ok();
                }
                let mut bytes = Vec::new();
                open.as_mut()?
                    .by_name(&format!("{entry}.class"))
                    .ok()?
                    .read_to_end(&mut bytes)
                    .ok()?;
                Some(bytes)
            }
        }
    }

    /// Another file of a jar, such as `META-INF/spring-configuration-metadata.json`.
    /// The jar is closed again unless it was open already.
    pub fn entry(&self, name: &str) -> Option<Vec<u8>> {
        let Content::Jar(zip) = &self.content else {
            return None;
        };
        let mut open = zip.lock();
        let was_open = open.is_some();
        if !was_open {
            *open = ZipArchive::new(BufReader::new(File::open(&self.path).ok()?)).ok();
        }
        let mut bytes = Vec::new();
        let found = open
            .as_mut()?
            .by_name(name)
            .ok()
            .and_then(|mut file| file.read_to_end(&mut bytes).ok());
        if !was_open {
            *open = None;
        }
        found.map(|_| bytes)
    }

    /// Closes the jar if it was opened to read classes.
    pub fn release(&self) {
        if let Content::Jar(zip) = &self.content {
            *zip.lock() = None;
        }
    }
}

/// Anonymous and local classes, which have a number in their name, cannot be
/// referred to and are left out.
fn index<'a>(names: impl Iterator<Item = &'a str>) -> HashMap<Box<str>, Box<str>> {
    names
        .filter(|n| !n.ends_with("module-info") && !n.ends_with("package-info"))
        .filter(|n| {
            !n.split('$')
                .skip(1)
                .any(|part| part.starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(|n| (classfile::canonical(n).into_boxed_str(), n.into()))
        .collect()
}

/// All archives a project uses. Modules share it: each one sees the archives on
/// its own class path.
#[derive(Default)]
pub struct Library {
    pub archives: Vec<Arc<Archive>>,
    /// Hashes instead of names keep this small. A hit is checked against the
    /// archive, so a collision cannot return the wrong type.
    first: HashMap<u64, u32>,
    /// Types that occur in more than one archive.
    others: HashMap<u64, Vec<u32>>,
}

/// Positions in [`Library::archives`].
pub type Visible = HashSet<u32>;

impl Library {
    pub fn new(archives: Vec<Arc<Archive>>) -> Self {
        let mut library = Library {
            first: HashMap::new(),
            others: HashMap::new(),
            archives,
        };
        for (i, archive) in library.archives.iter().enumerate() {
            for name in archive.type_names() {
                match library.first.entry(hash(name)) {
                    std::collections::hash_map::Entry::Vacant(free) => {
                        free.insert(i as u32);
                    }
                    std::collections::hash_map::Entry::Occupied(_) => {
                        library.others.entry(hash(name)).or_default().push(i as u32);
                    }
                }
            }
        }
        library
    }

    /// Finds the archive that provides a type. Without `visible`, all count.
    pub fn archive_of(&self, canonical: &str, visible: Option<&Visible>) -> Option<&Arc<Archive>> {
        let key = hash(canonical);
        let first = self.first.get(&key)?;
        std::iter::once(first)
            .chain(self.others.get(&key).into_iter().flatten())
            .filter(|i| visible.is_none_or(|v| v.contains(i)))
            .map(|i| &self.archives[*i as usize])
            .find(|a| a.contains(canonical))
    }
}

fn hash(name: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

/// Finds the source of a library type in a `-sources.jar` or a JDK's `src.zip`.
/// Returns it with the name of the type the file is named after.
pub fn read_source(archive: &Path, canonical: &str) -> Option<(String, String)> {
    let zip_path = if archive.ends_with("lib/modules") {
        archive.with_file_name("src.zip")
    } else if archive.ends_with("jre/lib/rt.jar") {
        archive.ancestors().nth(3)?.join("src.zip")
    } else {
        let name = archive.file_stem()?.to_str()?;
        archive.with_file_name(format!("{name}-sources.jar"))
    };
    let mut zip = ZipArchive::new(BufReader::new(File::open(zip_path).ok()?)).ok()?;
    // The outermost type names the file, so try `a.b.C` before `a.b`.
    let mut outer = canonical;
    loop {
        let file = format!("{}.java", outer.replace('.', "/"));
        // Entries in `src.zip` start with the module name since Java 9.
        let entry = zip
            .file_names()
            .flatten()
            .find(|n| **n == file || n.split_once('/').is_some_and(|(_, n)| n == file))
            .map(|n| n.into_owned());
        if let Some(entry) = entry {
            let mut text = String::new();
            zip.by_name(&entry).ok()?.read_to_string(&mut text).ok()?;
            return Some((outer.to_owned(), text));
        }
        outer = outer.rsplit_once('.')?.0;
    }
}

/// Prints a class file as Java declarations, for libraries without sources.
pub fn stub(decl: &TypeDecl) -> String {
    use crate::decl::{MemberKind, TypeKind};
    let modifiers = |flags: Flags, in_interface: bool| {
        let mut out = String::new();
        for (flag, word) in [
            (Flags::PUBLIC, "public "),
            (Flags::PROTECTED, "protected "),
            (Flags::PRIVATE, "private "),
            (Flags::ABSTRACT, "abstract "),
            (Flags::STATIC, "static "),
            (Flags::FINAL, "final "),
            (Flags::DEFAULT, "default "),
        ] {
            if flags.contains(flag) && !(in_interface && matches!(flag, Flags::PUBLIC | Flags::ABSTRACT)) {
                out.push_str(word);
            }
        }
        out
    };
    let type_params = |params: &[crate::decl::TypeParam]| {
        let list: Vec<_> = params
            .iter()
            .map(|p| {
                p.bound
                    .as_ref()
                    .map_or(p.name.clone(), |b| format!("{} extends {}", p.name, b.display()))
            })
            .collect();
        if list.is_empty() {
            String::new()
        } else {
            format!("<{}>", list.join(", "))
        }
    };
    let (package, simple) = decl.name.rsplit_once('.').unwrap_or(("", &decl.name));
    let word = match decl.kind {
        TypeKind::Class => "class",
        TypeKind::Interface => "interface",
        TypeKind::Enum => "enum",
        TypeKind::Record => "record",
        TypeKind::Annotation => "@interface",
    };
    let mut out = format!("package {package};\n\n");
    let implied_flags = if decl.is_interface() {
        Flags::ABSTRACT | Flags::STATIC
    } else {
        Flags::empty()
    };
    out += &modifiers(decl.flags - implied_flags, false);
    out += &format!("{word} {simple}{}", type_params(&decl.type_params));
    let implied = ["java.lang.Object", "java.lang.Enum", "java.lang.Record"];
    if let Some(s) = decl
        .superclass
        .as_ref()
        .filter(|s| !implied.contains(&s.name.as_str()))
    {
        out += &format!(" extends {}", s.display());
    }
    if !decl.interfaces.is_empty() && decl.kind != TypeKind::Annotation {
        let list: Vec<_> = decl.interfaces.iter().map(|i| i.display()).collect();
        out += &format!(
            " {} {}",
            if decl.is_interface() {
                "extends"
            } else {
                "implements"
            },
            list.join(", ")
        );
    }
    out += " {\n";
    let constants: Vec<_> = decl
        .members
        .iter()
        .filter(|m| m.kind == MemberKind::EnumConstant)
        .map(|m| m.name.as_str())
        .collect();
    if !constants.is_empty() {
        out += &format!("    {};\n", constants.join(", "));
    }
    for m in decl
        .members
        .iter()
        .filter(|m| m.kind != MemberKind::EnumConstant && !m.flags.contains(Flags::PRIVATE))
    {
        out += if m.kind == MemberKind::Field {
            "    "
        } else {
            "\n    "
        };
        out += &modifiers(m.flags, decl.is_interface());
        let generics = type_params(&m.type_params);
        if !generics.is_empty() {
            out += &format!("{generics} ");
        }
        if m.kind != MemberKind::Constructor {
            out += &format!("{} ", m.ty.display());
        }
        out += &m.signature();
        out += ";\n";
    }
    out + "}\n"
}
