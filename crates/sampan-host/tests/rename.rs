//! Renames things in a small project. The compiler has the last word on
//! whether the code still fits together.

mod common;

use common::*;
use sampan_host::ErrorCode;
use serde_json::{Value, json};

const SHAPE: &str = r#"package shop.core;

import java.util.ArrayList;
import java.util.List;

/** Something with an area. See {@link Square#area()} and {@link #scaled(int)}. */
public interface Shape<T extends Number> {
    int LIMIT = 10;

    T area();

    /** @param factor by how much */
    default Shape<T> scaled(int factor) {
        Shape<T> outer = this;
        return new Shape<T>() {
            @Override public T area() { return outer.area(); }
        };
    }

    static List<Shape<?>> none() { return new ArrayList<>(); }
}
"#;
const SQUARE: &str = r#"package shop.core;

import static shop.core.Shape.LIMIT;

public class Square implements Shape<Integer> {
    private int side;
    private String label = "side";

    public Square(int side) {
        this.side = side;
    }

    public Integer area() {
        int width = side;
        return width * side < LIMIT ? width * side : LIMIT;
    }

    public int getSide() { return side; }

    public void setSide(int side) { this.side = side; }

    public int grown(int by) {
        Runnable r = () -> System.out.println(by + this.side);
        r.run();
        for (int i = 0; i < by; i++) { side += i; }
        return side + by;
    }

    static class Corner {
        int side = 3;
        Corner next() { return new Corner(); }
    }
}
"#;
const USER: &str = r#"package shop.app;

import java.util.Arrays;
import java.util.List;
import java.util.function.Function;
import shop.core.Shape;
import shop.core.Square;

/** Uses a {@link Square}. The word Square is also here. */
public class Shapes {
    private final Square square = new Square(3);

    int total(List<Square> squares) {
        Function<Square, Integer> area = Square::area;
        int sum = squares.stream().mapToInt(s -> s.getSide() + s.area()).sum();
        for (Square square : squares) sum += square.area() + this.square.getSide();
        Shape<Integer> shape = squares.get(0);
        return sum + shape.area() + area.apply(square) + new shop.core.Square(2).area();
    }

    Class<?> byName() throws Exception { return Class.forName("shop.core.Square"); }

    public static void main(String[] args) throws Exception {
        Shapes shapes = new Shapes();
        shapes.square.setSide(2);
        System.out.println(shapes.total(Arrays.asList(new Square(1))) + shapes.byName().getSimpleName().length());
    }
}
"#;
const SQUARE_TEST: &str =
    "package shop.core;\n\npublic class SquareTest {\n    Square square = new Square(1);\n}\n";
const MAPPER: &str = "package shop.core;\n\npublic interface SquareMapper {\n    Square find(int id);\n}\n";
const MAPPER_XML: &str = r##"<mapper namespace="shop.core.SquareMapper">
  <resultMap id="all" type="Square"><result property="side" column="side"/></resultMap>
  <select id="find" resultType="shop.core.Square">select * from square where id = #{id}</select>
</mapper>
"##;

const SHAPE_JAVA: &str = "core/src/main/java/shop/core/Shape.java";
const SQUARE_JAVA: &str = "core/src/main/java/shop/core/Square.java";
const USER_JAVA: &str = "app/src/main/java/shop/app/Shapes.java";
const TEST_JAVA: &str = "core/src/test/java/shop/core/SquareTest.java";
const MAPPER_JAVA: &str = "core/src/main/java/shop/core/SquareMapper.java";
const XML: &str = "core/src/main/resources/mapper/SquareMapper.xml";

fn world() -> World {
    World::with(&[
        (SHAPE_JAVA, SHAPE),
        (SQUARE_JAVA, SQUARE),
        (USER_JAVA, USER),
        (TEST_JAVA, SQUARE_TEST),
        (MAPPER_JAVA, MAPPER),
        (XML, MAPPER_XML),
        (
            "core/src/main/resources/app.yml",
            "types:\n  - shop.core.Square\n  - shop.core.SquareMapper\n",
        ),
    ])
}

struct Renaming<'a> {
    w: &'a World,
    start: Value,
}

impl<'a> Renaming<'a> {
    fn start(w: &'a World, path: &str, snippet: &str) -> Self {
        Renaming {
            w,
            start: w.at("rename.start", path, snippet),
        }
    }

    fn plan(&self, name: &str, extras: &[&str]) -> Value {
        let params = json!({ "id": self.start["id"], "name": name, "extras": extras });
        self.w.call("rename.plan", params).unwrap()
    }

    /// Renames it, and has the compiler check the result.
    fn to(&self, name: &str, extras: &[&str]) -> Value {
        let plan = self.plan(name, extras);
        assert_eq!(plan["conflicts"], json!([]), "{name}");
        let params = json!({ "id": self.start["id"], "name": name, "extras": extras });
        let done = self.w.call("rename.apply", params).unwrap();
        if self.w.has_jdk() {
            let report = self.w.build();
            assert_eq!(report["ok"], true, "{}", report["problems"]);
        }
        done
    }

    fn conflicts(&self, name: &str) -> Vec<String> {
        let plan = self.plan(name, &[]);
        let text = |c: &Value| format!("{} {}", c["kind"].as_str().unwrap(), c["what"].as_str().unwrap());
        plan["conflicts"].as_array().unwrap().iter().map(text).collect()
    }

    fn extra(&self, kind: &str) -> Value {
        let extras = self.start["extras"].as_array().unwrap();
        extras
            .iter()
            .find(|e| e["kind"] == kind)
            .cloned()
            .unwrap_or_default()
    }
}

fn read(w: &World, path: &str) -> String {
    std::fs::read_to_string(w.root.join(path)).unwrap()
}

#[test]
fn a_class_is_renamed_with_its_file_and_everything_that_names_it() {
    let w = world();
    let r = Renaming::start(&w, USER_JAVA, "final Squ|are square");
    assert_eq!(
        (r.start["kind"].as_str(), r.start["name"].as_str()),
        (Some("type"), Some("Square"))
    );
    assert_eq!(r.extra("tests")["on"], true);
    assert_eq!(r.extra("variables")["on"], false);
    let plan = r.plan("Box", &["tests"]);
    assert_eq!(plan["moves"].as_array().unwrap().len(), 2, "{}", plan["moves"]);

    let done = r.to("Box", &["tests"]);
    let boxed = read(&w, "core/src/main/java/shop/core/Box.java");
    assert!(
        boxed.contains("public class Box implements") && boxed.contains("public Box(int side)"),
        "{boxed}"
    );
    assert!(!w.root.join(SQUARE_JAVA).exists());
    let user = read(&w, USER_JAVA);
    assert!(
        user.contains("import shop.core.Box;") && user.contains("new shop.core.Box(2)"),
        "{user}"
    );
    assert!(
        user.contains("{@link Box}. The word Square is also here."),
        "{user}"
    );
    assert!(
        user.contains("Class.forName(\"shop.core.Box\")") && user.contains("Box::area"),
        "{user}"
    );
    assert!(
        user.contains("private final Box square"),
        "variables keep their names"
    );
    assert!(read(&w, SHAPE_JAVA).contains("{@link Box#area()}"));
    let test = read(&w, "core/src/test/java/shop/core/BoxTest.java");
    assert!(
        test.contains("class BoxTest {\n    Box square = new Box(1);"),
        "{test}"
    );
    let xml = read(&w, XML);
    assert!(
        xml.contains("type=\"Box\"") && xml.contains("resultType=\"shop.core.Box\""),
        "{xml}"
    );
    assert!(
        xml.contains("namespace=\"shop.core.SquareMapper\""),
        "another class"
    );
    let yml = read(&w, "core/src/main/resources/app.yml");
    assert_eq!(yml, "types:\n  - shop.core.Box\n  - shop.core.SquareMapper\n");

    // The index knows it at once, and all of it can be taken back.
    let found = w.at("java.definition", USER_JAVA, "final Bo|x square");
    assert!(found[0]["path"].as_str().unwrap().ends_with("Box.java"));
    w.call("changes.undo", json!({ "undo": done["undo"] })).unwrap();
    assert_eq!(
        (read(&w, SQUARE_JAVA), read(&w, USER_JAVA)),
        (SQUARE.to_owned(), USER.to_owned())
    );
    assert_eq!(
        (read(&w, TEST_JAVA), read(&w, XML)),
        (SQUARE_TEST.to_owned(), MAPPER_XML.to_owned())
    );
    assert!(!w.root.join("core/src/main/java/shop/core/Box.java").exists());
    let again = w.call("changes.undo", json!({ "undo": done["undo"] }));
    assert_eq!(again.unwrap_err().code, ErrorCode::Gone);
}

#[test]
fn variables_follow_their_class_if_that_is_wanted() {
    let w = world();
    let r = Renaming::start(&w, SQUARE_JAVA, "public class |Square");
    r.to("Box", &["variables"]);
    let user = read(&w, USER_JAVA);
    assert!(user.contains("private final Box box = new Box(3);"), "{user}");
    assert!(
        user.contains("for (Box box : squares) sum += box.area() + this.box.getSide();"),
        "{user}"
    );
    assert!(
        user.contains("shapes.box.setSide(2)") && user.contains("area.apply(box)"),
        "{user}"
    );
}

#[test]
fn a_method_is_renamed_in_all_classes_that_override_it() {
    let w = world();
    let r = Renaming::start(&w, USER_JAVA, "sum += square.ar|ea()");
    assert_eq!(r.start["title"], "Square.area()");
    r.to("surface", &[]);
    let shape = read(&w, SHAPE_JAVA);
    assert!(shape.contains("T surface();"), "{shape}");
    assert!(
        shape.contains("public T surface() { return outer.surface(); }"),
        "the anonymous class too: {shape}"
    );
    assert!(shape.contains("{@link Square#surface()}"), "{shape}");
    let user = read(&w, USER_JAVA);
    assert!(
        user.contains("Square::surface") && user.contains("Function<Square, Integer> area ="),
        "{user}"
    );
    assert!(!user.contains("area()"), "{user}");

    let r = Renaming::start(&w, MAPPER_JAVA, "Square fi|nd(");
    r.to("byId", &[]);
    assert!(read(&w, XML).contains("<select id=\"byId\""));
}

#[test]
fn a_field_is_renamed_with_its_accessors() {
    let w = world();
    let r = Renaming::start(&w, SQUARE_JAVA, "private int si|de;");
    assert_eq!(r.extra("accessors")["on"], true);
    let plan = r.plan("width", &[]);
    assert_eq!(
        plan["unsure"].as_array().unwrap().len(),
        1,
        "the property in the XML: {}",
        plan["unsure"]
    );
    r.to("length", &["accessors"]);
    let square = read(&w, SQUARE_JAVA);
    assert!(
        square.contains("public Square(int length) {\n        this.length = length;"),
        "{square}"
    );
    assert!(
        square.contains("public int getLength() { return length; }"),
        "{square}"
    );
    assert!(
        square.contains("public void setLength(int length) { this.length = length; }"),
        "{square}"
    );
    assert!(square.contains("int side = 3;"), "the field of another class");
    assert!(
        square.contains("label = \"side\""),
        "a string that only looks like it"
    );
    let user = read(&w, USER_JAVA);
    assert!(
        user.contains("s.getLength()") && user.contains("shapes.square.setLength(2)"),
        "{user}"
    );
}

#[test]
fn hidden_fields_are_qualified() {
    let w = world();
    // `width` is a local variable in `area()`, so the field needs a `this`.
    let r = Renaming::start(&w, SQUARE_JAVA, "private int si|de;");
    r.to("width", &[]);
    let square = read(&w, SQUARE_JAVA);
    assert!(square.contains("int width = this.width;"), "{square}");
    assert!(
        square.contains("return width * this.width < LIMIT ? width * this.width : LIMIT;"),
        "{square}"
    );
    assert!(
        square.contains("for (int i = 0; i < by; i++) { width += i; }"),
        "{square}"
    );

    // The other way round: a variable that gets the name of a field.
    let r = Renaming::start(&w, SQUARE_JAVA, "public int grown(int b|y)");
    r.to("width", &[]);
    let square = read(&w, SQUARE_JAVA);
    assert!(
        square.contains("i < width; i++) { this.width += i; }\n        return this.width + width;"),
        "{square}"
    );
}

#[test]
fn names_that_are_taken_are_conflicts() {
    let w = world();
    let field = Renaming::start(&w, SQUARE_JAVA, "private int si|de;");
    assert_eq!(field.conflicts("label"), ["exists Square.label"]);
    let local = Renaming::start(&w, SQUARE_JAVA, "int gro|wn(int by)");
    assert_eq!(
        local.conflicts("getSide"),
        Vec::<String>::new(),
        "another number of parameters"
    );
    let local = Renaming::start(&w, SQUARE_JAVA, "grown(int b|y)");
    assert_eq!(local.conflicts("i"), ["exists i"]);
    assert_eq!(local.conflicts("r"), ["exists r"]);
    let method = Renaming::start(&w, SQUARE_JAVA, "public int getS|ide()");
    assert_eq!(method.conflicts("area"), ["exists Square.area()"]);
    assert_eq!(method.conflicts("hashCode"), ["exists Object.hashCode()"]);
    let class = Renaming::start(&w, SQUARE_JAVA, "public class |Square");
    assert_eq!(class.conflicts("Shape")[0], "exists shop.core.Shape");
    // `Shapes` would import two classes with this name.
    let twice = class.conflicts("List");
    assert!(
        !twice.is_empty() && twice.iter().all(|c| c.starts_with("changes ")),
        "{twice:?}"
    );
    assert_eq!(class.plan("2x", &[])["valid"], false);
    assert_eq!(class.plan("class", &[])["valid"], false);
}

#[test]
fn variables_and_type_parameters() {
    let w = world();
    let r = Renaming::start(&w, USER_JAVA, "mapToInt(|s -> ");
    assert_eq!(r.start["suggestions"], json!(["square"]));
    r.to("each", &[]);
    assert!(read(&w, USER_JAVA).contains("mapToInt(each -> each.getSide() + each.area())"));

    let r = Renaming::start(&w, SHAPE_JAVA, "scaled(int fac|tor)");
    r.to("by", &[]);
    assert!(
        read(&w, SHAPE_JAVA).contains("/** @param by by how much */\n    default Shape<T> scaled(int by)")
    );

    let r = Renaming::start(&w, SHAPE_JAVA, "default Shape<|T> scaled");
    assert_eq!(r.start["kind"], "typeParameter");
    r.to("N", &[]);
    let shape = read(&w, SHAPE_JAVA);
    assert!(
        shape.contains("interface Shape<N extends Number>") && shape.contains("N area();"),
        "{shape}"
    );
}

#[test]
fn words_in_comments_only_when_asked_for() {
    let w = world();
    let r = Renaming::start(&w, SQUARE_JAVA, "public class |Square");
    r.to("Box", &["text"]);
    assert!(read(&w, USER_JAVA).contains("The word Box is also here."));
}

#[test]
fn what_belongs_to_a_library_keeps_its_name() {
    let w = world();
    let refused = |path: &str, snippet: &str| {
        let text = read(&w, path);
        let mark = snippet.find('|').unwrap();
        let offset = text.find(&snippet.replace('|', "")).unwrap() + mark;
        let cursor = json!({ "path": w.path(path), "text": text, "offset": offset });
        let e = w.call("rename.start", cursor).unwrap_err();
        (e.code, e.message)
    };
    assert_eq!(
        refused(USER_JAVA, "Function<Square, Inte|ger>"),
        (ErrorCode::InLibrary, "java.lang.Integer".into())
    );
    let name = refused(USER_JAVA, "squares.st|ream()");
    assert_eq!(name, (ErrorCode::InLibrary, "java.util.Collection.stream".into()));
    assert_eq!(refused(USER_JAVA, "pack|age shop").0, ErrorCode::NoName);
}

#[test]
fn files_that_were_changed_meanwhile_are_left_alone() {
    let w = world();
    let r = Renaming::start(&w, SQUARE_JAVA, "public class |Square");
    w.edit(USER_JAVA, "int total(", "int all(");
    let params = json!({ "id": r.start["id"], "name": "Box", "extras": [] });
    let refused = w.call("rename.apply", params).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(read(&w, SQUARE_JAVA), SQUARE, "nothing was written");
}

#[test]
fn a_failed_undo_can_be_retried_without_clobbering_the_old_name() {
    let w = world();
    let r = Renaming::start(&w, SQUARE_JAVA, "public class |Square");
    let done = r.to("Box", &["tests"]);
    let undo = json!({ "undo": done["undo"] });
    let other = "class Square { int newFile; }";
    std::fs::write(w.path(SQUARE_JAVA), other).unwrap();
    assert!(w.call("changes.undo", undo.clone()).is_err());
    assert_eq!(read(&w, SQUARE_JAVA), other);
    assert!(read(&w, USER_JAVA).contains("import shop.core.Box;"));
    assert!(w.root.join("core/src/test/java/shop/core/BoxTest.java").is_file());
    std::fs::remove_file(w.path(SQUARE_JAVA)).unwrap();
    w.call("changes.undo", undo).unwrap();
    assert_eq!(read(&w, SQUARE_JAVA), SQUARE);
    assert_eq!(read(&w, USER_JAVA), USER);
}
