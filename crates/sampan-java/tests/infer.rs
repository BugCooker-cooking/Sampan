//! Resolves names in small programs. A handful of JDK types are declared as
//! source, so the tests need no JDK.

use sampan_java::decl::SourceUnit;
use sampan_java::infer::{Analysis, Symbol};
use sampan_java::types::{Origin, TypeEntry, Types};
use sampan_java::{lombok, syntax};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const JDK: &[&str] = &[
    "package java.lang; public class Object { public String toString() { } public boolean equals(Object o) { } public final Class<?> getClass() { } }",
    "package java.lang; public final class String implements Comparable<String> { public int length() { } public String trim() { } public static String valueOf(Object o) { } public static String valueOf(int i) { } public static String valueOf(char[] c) { } public int compareTo(String s) { } }",
    "package java.lang; public final class Integer extends Number implements Comparable<Integer> { public int intValue() { } public static int parseInt(String s) { } }",
    "package java.lang; public final class Long extends Number { public long longValue() { } }",
    "package java.lang; public class Number { } ",
    "package java.lang; public class Class<T> { public String getSimpleName() { } public T newInstance() { } }",
    "package java.lang; public class Enum<E extends Enum<E>> { public final String name() { } public final int ordinal() { } }",
    "package java.lang; public interface Comparable<T> { int compareTo(T o); }",
    "package java.lang; public interface Iterable<T> { }",
    "package java.util; public interface Collection<E> extends Iterable<E> { java.util.stream.Stream<E> stream(); int size(); boolean add(E e); }",
    "package java.util; public interface List<E> extends Collection<E> { E get(int i); static <E> List<E> of(E... es) { } }",
    "package java.util; public class ArrayList<E> implements List<E> { public ArrayList() { } public ArrayList(Collection<? extends E> c) { } }",
    "package java.util; public interface Map<K, V> { V get(Object k); java.util.List<V> values(); java.util.List<Map.Entry<K, V>> entrySet(); interface Entry<K, V> { K getKey(); V getValue(); } }",
    "package java.util; public final class Optional<T> { public T orElse(T t) { } public <U> Optional<U> map(java.util.function.Function<? super T, ? extends U> f) { } }",
    "package java.util.function; public interface Function<T, R> { R apply(T t); default <V> Function<T, V> andThen(Function<? super R, ? extends V> f) { } }",
    "package java.util.function; public interface Predicate<T> { boolean test(T t); }",
    "package java.util.function; public interface Consumer<T> { void accept(T t); }",
    "package java.util.function; public interface Supplier<T> { T get(); }",
    "package java.util.stream; import java.util.function.*; public interface Stream<T> { Stream<T> filter(Predicate<? super T> p); <R> Stream<R> map(Function<? super T, ? extends R> f); <R, A> R collect(Collector<? super T, A, R> c); void forEach(Consumer<? super T> c); java.util.List<T> toList(); java.util.Optional<T> findFirst(); }",
    "package java.util.stream; public interface Collector<T, A, R> { }",
    "package java.util.stream; import java.util.function.Function; public final class Collectors { public static <T> Collector<T, ?, java.util.List<T>> toList() { } public static <T, K, U> Collector<T, ?, java.util.Map<K, U>> toMap(Function<? super T, ? extends K> k, Function<? super T, ? extends U> v) { } public static <T, K> Collector<T, ?, java.util.Map<K, java.util.List<T>>> groupingBy(Function<? super T, ? extends K> f) { } }",
];

const SHOP: &[&str] = &[
    "package shop; import lombok.Data; @Data public class Order { private Long id; private String title; private State state; private java.util.List<Item> items; public enum State { NEW, DONE } public static Order draft() { } }",
    "package shop; import lombok.*; @Data @Builder public class Item { private String sku; private int count; private Order order; }",
    "package shop; public abstract class Base<T> { protected T entity; protected T find(Long id) { } public java.util.List<T> list() { } }",
    "package shop; public interface Api { String NAME = \"x\"; Order create(String title); }",
    "package mp; import java.util.function.Function; public abstract class AbstractWrapper<T, R, Self extends AbstractWrapper<T, R, Self>> { public Self eq(R column, Object value) { } public Self like(R column, Object value) { } }",
    "package mp; public interface SFunction<T, R> extends java.util.function.Function<T, R> { }",
    "package mp; public class LambdaQueryWrapper<T> extends AbstractWrapper<T, SFunction<T, ?>, LambdaQueryWrapper<T>> { }",
    "package mp; public interface BaseMapper<T> { T selectOne(LambdaQueryWrapper<T> w); java.util.List<T> selectList(LambdaQueryWrapper<T> w); }",
    "package shop; public interface OrderMapper extends mp.BaseMapper<Order> { }",
    "package shop; public class Util { public static <T> T check(T value) { } public static final int MAX = 3; }",
    "package shop; public interface Log { void warn(String s); void warn(String s, Object a); void warn(String s, Object a, Object b); void warn(String s, Object... all); void warn(String s, Number n); }",
];

struct World(HashMap<String, TypeEntry>);

impl World {
    fn new(main: &str) -> (Self, SourceUnit) {
        let mut types = HashMap::new();
        let mut last = SourceUnit::default();
        for source in JDK.iter().chain(SHOP).copied().chain([main]) {
            let mut unit = syntax::read(source);
            lombok::expand(&mut unit);
            let shared = Arc::new(unit.clone());
            let origin = Origin::Source {
                path: Arc::from(Path::new("X.java")),
                unit: shared.clone(),
            };
            for t in &shared.types {
                types.insert(
                    t.name.clone(),
                    TypeEntry {
                        decl: Arc::new(t.clone()),
                        origin: origin.clone(),
                    },
                );
            }
            last = unit;
        }
        (World(types), last)
    }
}

impl Types for World {
    fn find(&self, canonical: &str) -> Option<TypeEntry> {
        self.0.get(canonical).cloned()
    }
}

/// Describes what stands after each `@@` in a method body of class `Main`.
fn look(body: &str) -> Vec<String> {
    let source = format!(
        "package shop; import java.util.*; import java.util.stream.*; import mp.*; import static shop.Util.*;\n\
         public class Main<X extends Order> extends Base<Order> implements Api {{\n\
           private OrderMapper mapper; private X generic; private Map<String, List<Item>> index;\n\
           public Order create(String title) {{ }}\n\
           void run(List<Order> orders, Order.State state, Object any) {{ {body} }}\n}}"
    );
    look_in(&source)
}

fn look_in(source: &str) -> Vec<String> {
    let clean = source.replace("@@", "");
    let (world, unit) = World::new(&clean);
    let tree = syntax::parse(&clean);
    assert!(
        syntax::issues(&clean, &tree, 1).is_empty(),
        "the test program is broken: {:?}",
        syntax::issues(&clean, &tree, 1)
    );
    let analysis = Analysis::new(&world, &clean, &tree, &unit);
    source
        .match_indices("@@")
        .enumerate()
        .map(|(i, (at, _))| {
            let node = analysis
                .identifier_at(at - 2 * i)
                .expect("an identifier after the mark");
            match analysis.symbol(node) {
                Some(Symbol::Type(t)) => t.decl.name.clone(),
                Some(Symbol::Member(f)) => {
                    let m = f.member();
                    format!("{}.{}", f.owner.decl.simple_name(), m.signature())
                }
                Some(Symbol::Local { ty, name, .. }) => format!("{} {name}", ty.display()),
                Some(Symbol::TypeParam { name, bound, .. }) => format!("{name} extends {}", bound.display()),
                Some(Symbol::Package(p)) => format!("package {p}"),
                None => "nothing".into(),
            }
        })
        .collect()
}

#[test]
fn variables_fields_and_inherited_members() {
    assert_eq!(
        look(
            "int n = 1; { String n2 = \"\"; @@n2.@@trim(); } @@n++; @@entity.@@getTitle(); this.@@find(1L).@@getId(); @@MAX; @@NAME;"
        ),
        [
            "String n2",
            "String.trim()",
            "int n",
            "Base.entity",
            "Order.getTitle()",
            "Base.find(Long id)",
            "Order.getId()",
            "Util.MAX",
            "Api.NAME",
        ]
    );
}

#[test]
fn lombok_members_exist_without_running_lombok() {
    assert_eq!(
        look(
            "Item i = Item.@@builder().@@sku(\"a\").@@count(1).@@build(); i.@@setCount(2); i.getOrder().getItems().get(0).@@getSku();"
        ),
        [
            "Item.builder()",
            "ItemBuilder.sku(String sku)",
            "ItemBuilder.count(int count)",
            "ItemBuilder.build()",
            "Item.setCount(int count)",
            "Item.getSku()",
        ]
    );
}

#[test]
fn generics_flow_through_collections_loops_and_var() {
    assert_eq!(
        look(
            "for (Map.Entry<String, List<Item>> e : index.entrySet()) { e.@@getValue().get(0).@@getSku(); }\n\
             for (var o : orders) { o.@@getTitle(); }\n\
             var first = list().get(0); first.@@getItems().get(0).@@getOrder();\n\
             check(first).@@getId(); generic.@@getState();"
        ),
        [
            "Entry.getValue()",
            "Item.getSku()",
            "Order.getTitle()",
            "Order.getItems()",
            "Item.getOrder()",
            "Order.getId()",
            "Order.getState()",
        ]
    );
}

#[test]
fn streams_and_lambdas() {
    assert_eq!(
        look(
            "orders.stream().filter(@@o -> @@o.@@getId() != null).map(Order::@@getTitle).map(t -> t.@@length()).findFirst().orElse(0).@@intValue();\n\
             List<String> titles = orders.stream().map(x -> { String t = x.getTitle(); return t; }).collect(Collectors.toList());\n\
             orders.stream().map(Order::getTitle).collect(Collectors.toList()).get(0).@@trim();\n\
             orders.stream().collect(Collectors.groupingBy(Order::getState)).get(state).get(0).@@getItems();\n\
             orders.stream().collect(Collectors.toMap(Order::getId, v -> v.@@getTitle())).values().get(0).@@trim();"
        ),
        [
            "Order o",
            "Order o",
            "Order.getId()",
            "Order.getTitle()",
            "String.length()",
            "Integer.intValue()",
            "String.trim()",
            "Order.getItems()",
            "Order.getTitle()",
            "String.trim()",
        ]
    );
}

#[test]
fn fluent_query_builders_keep_their_type() {
    assert_eq!(
        look(
            "mapper.selectOne(new LambdaQueryWrapper<Order>().eq(Order::@@getId, 1L).@@like(Order::@@getTitle, \"x\")).@@getState();\n\
             LambdaQueryWrapper<Order> w = new LambdaQueryWrapper<>(); w.@@eq(Order::getId, 2).@@eq(Order::getTitle, 3);"
        ),
        [
            "Order.getId()",
            "AbstractWrapper.like(R column, Object value)",
            "Order.getTitle()",
            "Order.getState()",
            "AbstractWrapper.eq(R column, Object value)",
            "AbstractWrapper.eq(R column, Object value)",
        ]
    );
}

#[test]
fn overloads_are_chosen_by_argument_types() {
    assert_eq!(
        look(
            "String.@@valueOf(1); String.@@valueOf(any); String.@@valueOf(new char[0]); new @@ArrayList<>(orders).@@get(0).@@getId(); new @@ArrayList<String>();"
        ),
        [
            "String.valueOf(int i)",
            "String.valueOf(Object o)",
            "String.valueOf(char[] c)",
            "ArrayList.ArrayList(Collection<E> c)",
            "List.get(int i)",
            "Order.getId()",
            "ArrayList.ArrayList()",
        ]
    );
}

#[test]
fn fixed_parameters_come_before_varargs() {
    assert_eq!(
        look("Log log = null; log.@@warn(\"\"); log.@@warn(\"\", 1L, any); log.@@warn(\"\", 1, 2, 3); log.@@warn(\"\", new Object[0]); log.@@warn(\"\", 5); log.@@warn(\"\", title(), any); ")
            .iter()
            .map(|s| s.trim_start_matches("Log.").to_owned())
            .collect::<Vec<_>>(),
        [
            "warn(String s)",
            "warn(String s, Object a, Object b)",
            "warn(String s, Object... all)",
            "warn(String s, Object... all)",
            "warn(String s, Number n)",
            "warn(String s, Object a, Object b)",
        ]
    );
}

#[test]
fn enums_patterns_and_switches() {
    assert_eq!(
        look(
            "switch (state) { case @@NEW: break; default: } Order.State.@@DONE.@@ordinal(); Order.State.valueOf(\"NEW\").@@name();\n\
             if (any instanceof Item it && it.@@getCount() > 1) { it.@@getSku(); }\n\
             if (!(any instanceof Order late)) { return; } late.@@getTitle(); any.getClass().@@getSimpleName();"
        ),
        [
            "State.NEW",
            "State.DONE",
            "Enum.ordinal()",
            "Enum.name()",
            "Item.getCount()",
            "Item.getSku()",
            "Order.getTitle()",
            "Class.getSimpleName()",
        ]
    );
}

#[test]
fn declarations_imports_and_types_refer_to_themselves() {
    let source = "package shop; import java.util.@@List; import static shop.Util.@@check; import @@java.util.Map.Entry;\n\
        public class @@Main { @@Order @@field; @@Entry<String, Order.@@State> e; void @@go(Order @@param) { Order @@local = param; @@Util.@@MAX; } }";
    assert_eq!(
        look_in(source),
        [
            "java.util.List",
            "Util.check(T value)",
            "package java",
            "shop.Main",
            "shop.Order",
            "Main.field",
            "java.util.Map.Entry",
            "shop.Order.State",
            "Main.go(Order param)",
            "Order param",
            "Order local",
            "shop.Util",
            "Util.MAX",
        ]
    );
}

#[test]
fn anonymous_classes_and_shadowing() {
    assert_eq!(
        look(
            "String entity = \"local wins\"; @@entity.@@length(); this.@@entity.getId();\n\
             new Api() { int own; public Order create(String t) { @@own++; @@t.trim(); return @@find(1L); } }.@@create(\"a\");"
        ),
        [
            "String entity",
            "String.length()",
            "Base.entity",
            "int own",
            "String t",
            "Base.find(Long id)",
            "Api.create(String title)",
        ]
    );
}

#[test]
fn self_referential_code_does_not_hang() {
    look("var x = x + 1; var f = f.apply(f); @@x++;");
}

#[test]
fn static_import_priority_applies_before_selecting_an_overload() {
    for imports in [
        "import static shop.A.*; import static shop.B.pick; import static shop.B.ITEM;",
        "import static shop.B.pick; import static shop.B.ITEM; import static shop.A.*;",
    ] {
        let source = format!(
            r#"package shop;
            {imports}
            class A {{
                static String pick(String value) {{ return value; }}
                static String pick(int n, int m) {{ return ""; }}
                static String ITEM;
            }}
            class B {{
                static Integer pick(Object value) {{ return null; }}
                static Integer ITEM;
            }}
            class Main {{
                void run() {{
                    @@pick("x").@@intValue();
                    @@ITEM.@@intValue();
                    @@pick(1,2);
                    String ITEM = "";
                    ITEM.@@trim();
                }}
            }}
            class Local {{
                String pick(String value) {{ return value; }}
                void run() {{ @@pick("x").@@trim(); }}
            }}"#
        );
        assert_eq!(
            look_in(&source),
            [
                "B.pick(Object value)",
                "Integer.intValue()",
                "B.ITEM",
                "Integer.intValue()",
                "nothing",
                "String.trim()",
                "Local.pick(String value)",
                "String.trim()"
            ]
        );
    }
}

#[test]
fn static_overloads_share_candidates_but_not_ambiguous_results() {
    let source = r#"package shop;
        import static shop.A.*;
        import static shop.B.*;
        import static shop.Parent.*;
        class Parent { static String label() { return ""; } }
        class A extends Parent {
            static String parse(int n) { return ""; }
            static String clash(int n) { return ""; }
            static String choose(String n) { return ""; }
            private static String hidden() { return ""; }
        }
        class B {
            static Integer parse(String s) { return null; }
            static Integer clash(int n) { return null; }
            static Integer choose(Integer n) { return null; }
            static Integer hidden() { return null; }
        }
        class Main {
            void run() {
                @@parse(1).@@trim();
                @@parse("x").@@intValue();
                @@clash(1).@@trim();
                @@choose(null);
                @@parse(unknown);
                @@label().@@trim();
                @@hidden().@@intValue();
            }
        }"#;
    assert_eq!(
        look_in(source),
        [
            "A.parse(int n)",
            "String.trim()",
            "B.parse(String s)",
            "Integer.intValue()",
            "nothing",
            "nothing",
            "nothing",
            "nothing",
            "Parent.label()",
            "String.trim()",
            "B.hidden()",
            "Integer.intValue()",
        ]
    );
}

#[test]
fn inherited_scope_and_strict_conversions_precede_imported_boxing() {
    let source = r#"package shop;
        import static shop.Tools.*;
        import static shop.Other.*;
        class Tools {
            static Integer ITEM;
            static Integer pick(String s) { return null; }
            static Integer work(String s) { return null; }
            static Integer convert(long n) { return null; }
            static Integer wide(long n) { return null; }
            static Integer mix(Integer n, Object o) { return null; }
        }
        class Other {
            static String convert(Integer n) { return null; }
            static String wide(double n) { return null; }
            static String mix(Number n, String s) { return null; }
        }
        class Base { private static String ITEM; private static String pick(String s) { return ""; } }
        interface Feature { static String work(String s) { return ""; } }
        class Child extends Base implements Feature {
            void run(Integer n) {
                @@pick(""); @@ITEM.intValue(); @@work(""); @@convert(1); @@wide(1); @@mix(n, "");
            }
        }"#;
    assert_eq!(
        look_in(source),
        [
            "Tools.pick(String s)",
            "Tools.ITEM",
            "Tools.work(String s)",
            "Tools.convert(long n)",
            "Tools.wide(long n)",
            "nothing"
        ]
    );
}
