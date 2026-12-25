//! Finds out what the code in one file refers to.

use crate::decl::*;
use crate::syntax::{
    child_of_kind, children, is_type, param_name, param_type, span_of, text_of, type_kind, type_ref,
    with_dims,
};
use crate::types::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use tree_sitter::{Node, Tree};

/// What an identifier stands for.
#[derive(Debug, Clone)]
pub enum Symbol {
    Type(TypeEntry),
    Member(Found),
    Local {
        name: String,
        span: Span,
        ty: TypeRef,
    },
    /// `T`, and where it is declared. Without a bound, that is `Object`.
    TypeParam {
        name: String,
        span: Span,
        bound: TypeRef,
    },
    Package(String),
}

/// What an expression stands for. `Order.create()` starts with a type, not
/// with a value.
#[derive(Debug, Clone)]
pub enum Value {
    Object(TypeRef),
    Type(TypeRef),
    Package(String),
}

impl Value {
    pub fn ty(&self) -> Option<&TypeRef> {
        match self {
            Value::Object(t) | Value::Type(t) => Some(t),
            Value::Package(_) => None,
        }
    }
}

/// A local variable or parameter that is visible somewhere.
#[derive(Debug, Clone)]
pub struct Local<'t> {
    pub name: Node<'t>,
    declared: LocalType<'t>,
}

#[derive(Debug, Clone)]
enum LocalType<'t> {
    Written {
        ty: TypeRef,
        initializer: Option<Node<'t>>,
    },
    ElementOf {
        ty: TypeRef,
        iterable: Node<'t>,
    },
    LambdaParam {
        lambda: Node<'t>,
        position: usize,
    },
}

/// The score of an argument that cannot be passed for a parameter.
const MISFIT: i32 = -4;

/// Strict conversions between numeric primitives. A char can widen to an
/// int, but neither byte nor short can widen to char.
fn widens(from: &str, to: &str) -> bool {
    let rank = |n: &str| match n {
        "byte" => 0,
        "short" | "char" => 1,
        "int" => 2,
        "long" => 3,
        "float" => 4,
        "double" => 5,
        _ => -1,
    };
    to != "char" && rank(from) >= 0 && rank(from) < rank(to)
}

pub struct Analysis<'a> {
    pub graph: Graph<'a>,
    pub text: &'a str,
    pub tree: &'a Tree,
    pub unit: &'a SourceUnit,
    memo: RefCell<HashMap<usize, Option<Value>>>,
    fresh: Cell<u32>,
}

impl<'a> Analysis<'a> {
    /// `unit` must be what [`crate::syntax::read_tree`] returns for `tree`.
    pub fn new(types: &'a dyn Types, text: &'a str, tree: &'a Tree, unit: &'a SourceUnit) -> Self {
        Analysis {
            graph: Graph { types },
            text,
            tree,
            unit,
            memo: RefCell::default(),
            fresh: Cell::new(0),
        }
    }

    fn text(&self, node: Node) -> &'a str {
        text_of(node, self.text)
    }

    /// The identifier at or directly before a byte offset.
    pub fn identifier_at(&self, offset: usize) -> Option<Node<'a>> {
        let is_name = |n: &Node| matches!(n.kind(), "identifier" | "type_identifier");
        let at = |o: usize| {
            self.tree
                .root_node()
                .descendant_for_byte_range(o, o)
                .filter(is_name)
        };
        at(offset)
            .or_else(|| at(offset.checked_sub(1)?))
            .filter(|n| n.end_byte() >= offset)
    }

    /// The canonical name of the innermost type declaration around a node.
    pub fn enclosing_type(&self, node: Node) -> String {
        let mut names = Vec::new();
        let mut current = Some(node);
        while let Some(n) = current {
            if type_kind(n).is_some()
                && let Some(name) = n.child_by_field_name("name")
            {
                names.push(self.text(name));
            }
            current = n.parent();
        }
        if !self.unit.package.is_empty() && !names.is_empty() {
            names.push(&self.unit.package);
        }
        names.reverse();
        names.join(".")
    }

    /// The types whose members can be used without a qualifier, innermost first.
    pub fn this_types(&self, node: Node) -> Vec<TypeRef> {
        let mut out = Vec::new();
        let mut current = node.parent();
        while let Some(n) = current {
            if n.kind() == "class_body"
                && let Some(new) = n.parent().filter(|p| p.kind() == "object_creation_expression")
            {
                out.extend(new.child_by_field_name("type").map(|t| self.type_at(t)));
            } else if type_kind(n).is_some() {
                let name = self.enclosing_type(n);
                let args = self.graph.types.find(&name).map(|e| {
                    e.decl
                        .type_params
                        .iter()
                        .map(|p| TypeRef::new(format!("#{}", p.name)))
                        .collect()
                });
                out.push(TypeRef {
                    name,
                    args: args.unwrap_or_default(),
                    dims: 0,
                    ..Default::default()
                });
            }
            current = n.parent();
        }
        out
    }

    /// The canonical type a type node mentions.
    pub fn type_at(&self, node: Node) -> TypeRef {
        self.canonical(&type_ref(node, self.text), node)
    }

    fn canonical(&self, ty: &TypeRef, at: Node) -> TypeRef {
        let enclosing = self.enclosing_type(at);
        self.graph.canonicalize_in(ty, self.unit, &enclosing, &|name| {
            self.type_param(name, at).is_some()
        })
    }

    /// Finds the name of a type parameter that is in scope, where it is declared.
    pub fn type_param<'t>(&self, name: &str, at: Node<'t>) -> Option<Node<'t>> {
        let mut current = Some(at);
        while let Some(n) = current {
            let params = child_of_kind(n, "type_parameters").into_iter().flat_map(children);
            let is_it =
                |c: &Node| matches!(c.kind(), "type_identifier" | "identifier") && self.text(*c) == name;
            if let Some(found) = params
                .filter_map(|p| children(p).find(|c| !c.kind().ends_with("annotation")))
                .find(is_it)
            {
                return Some(found);
            }
            current = n.parent();
        }
        None
    }

    /// Replaces a type variable by its bound, so that it has members.
    pub fn bound(&self, ty: &TypeRef, at: Node) -> TypeRef {
        let Some(name) = ty.variable() else {
            return ty.clone();
        };
        let bound = self
            .type_param(name, at)
            .and_then(|p| child_of_kind(p.parent()?, "type_bound"))
            .and_then(|b| children(b).next())
            .map(|b| self.type_at(b));
        let mut out = bound
            .filter(|b| b.variable().is_none())
            .unwrap_or_else(|| TypeRef::new("java.lang.Object"));
        out.dims += ty.dims;
        out
    }

    // ---- variables -----------------------------------------------------

    /// All variables that are visible at a node, the innermost first.
    pub fn locals(&self, at: Node<'a>) -> Vec<Local<'a>> {
        let mut out = Vec::new();
        self.each_local(at, &mut |local| {
            out.push(local);
            false
        });
        out
    }

    fn local(&self, name: &str, at: Node<'a>) -> Option<Local<'a>> {
        let mut found = None;
        self.each_local(at, &mut |local| {
            let matches = self.text(local.name) == name;
            if matches {
                found = Some(local);
            }
            matches
        });
        found
    }

    fn each_local(&self, at: Node<'a>, visit: &mut dyn FnMut(Local<'a>) -> bool) {
        let mut inner = at;
        while let Some(scope) = inner.parent() {
            let mut found = Vec::new();
            match scope.kind() {
                "block" | "constructor_body" | "switch_block_statement_group" | "program" => {
                    let before =
                        children(scope).take_while(|c| c.start_byte() < inner.start_byte() || *c == inner);
                    for statement in before {
                        // `if (!(x instanceof Foo f)) return;` makes `f`
                        // visible in the statements that follow.
                        if statement != inner && statement.kind() == "if_statement" {
                            self.patterns(statement.child_by_field_name("condition"), &mut found);
                        }
                        self.declared_in(statement, &mut found);
                    }
                }
                "for_statement" => {
                    found.extend(
                        scope
                            .child_by_field_name("init")
                            .map(|i| self.declarators(i))
                            .unwrap_or_default(),
                    );
                    self.patterns(scope.child_by_field_name("condition"), &mut found);
                }
                "enhanced_for_statement" => {
                    let parts = ["name", "type", "value"].map(|f| scope.child_by_field_name(f));
                    if let [Some(name), Some(ty), Some(iterable)] = parts
                        && inner != iterable
                    {
                        let ty = with_dims(type_ref(ty, self.text), scope, self.text);
                        found.push(Local {
                            name,
                            declared: LocalType::ElementOf { ty, iterable },
                        });
                    }
                }
                "try_with_resources_statement" => {
                    let resources = scope
                        .child_by_field_name("resources")
                        .into_iter()
                        .flat_map(children);
                    for r in resources.take_while(|r| r.start_byte() < at.start_byte() || *r == inner) {
                        if let (Some(name), Some(ty)) =
                            (r.child_by_field_name("name"), r.child_by_field_name("type"))
                        {
                            let ty = type_ref(ty, self.text);
                            let initializer = r.child_by_field_name("value");
                            found.push(Local {
                                name,
                                declared: LocalType::Written { ty, initializer },
                            });
                        }
                    }
                }
                "catch_clause" => {
                    if let Some(p) = child_of_kind(scope, "catch_formal_parameter")
                        && let Some(name) = p.child_by_field_name("name")
                    {
                        let types = child_of_kind(p, "catch_type").into_iter().flat_map(children);
                        let ty = types
                            .map(|t| type_ref(t, self.text))
                            .next()
                            .unwrap_or_else(TypeRef::unknown);
                        found.push(Local {
                            name,
                            declared: LocalType::Written {
                                ty,
                                initializer: None,
                            },
                        });
                    }
                }
                // The fields of an anonymous class belong to no named type.
                "class_body"
                    if scope
                        .parent()
                        .is_some_and(|p| p.kind() == "object_creation_expression") =>
                {
                    let fields = children(scope).filter(|c| c.kind() == "field_declaration");
                    found.extend(fields.flat_map(|f| self.declarators(f)));
                }
                "lambda_expression" => found.extend(self.lambda_params(scope)),
                "method_declaration"
                | "constructor_declaration"
                | "compact_constructor_declaration"
                | "record_declaration" => {
                    found.extend(self.params(scope));
                }
                "if_statement" | "while_statement" => {
                    self.patterns(scope.child_by_field_name("condition"), &mut found);
                }
                "binary_expression" => self.patterns(scope.child_by_field_name("left"), &mut found),
                "ternary_expression" => self.patterns(scope.child_by_field_name("condition"), &mut found),
                "switch_rule" => self.patterns(child_of_kind(scope, "switch_label"), &mut found),
                _ => {}
            }
            // A later declaration in the same scope hides an earlier one.
            for local in found.into_iter().rev() {
                if visit(local) {
                    return;
                }
            }
            inner = scope;
        }
    }

    fn declared_in(&self, statement: Node<'a>, out: &mut Vec<Local<'a>>) {
        if statement.kind() == "local_variable_declaration" {
            out.extend(self.declarators(statement));
        }
    }

    fn declarators(&self, declaration: Node<'a>) -> Vec<Local<'a>> {
        let Some(ty) = declaration.child_by_field_name("type") else {
            return Vec::new();
        };
        let ty = type_ref(ty, self.text);
        children(declaration)
            .filter(|c| c.kind() == "variable_declarator")
            .filter_map(|d| {
                let ty = with_dims(ty.clone(), d, self.text);
                let initializer = d.child_by_field_name("value");
                let declared = LocalType::Written { ty, initializer };
                Some(Local {
                    name: d.child_by_field_name("name")?,
                    declared,
                })
            })
            .collect()
    }

    fn params(&self, callable: Node<'a>) -> Vec<Local<'a>> {
        let list = callable
            .child_by_field_name("parameters")
            .into_iter()
            .flat_map(children);
        list.filter(|p| matches!(p.kind(), "formal_parameter" | "spread_parameter"))
            .filter_map(|p| {
                let declared = LocalType::Written {
                    ty: param_type(p, self.text),
                    initializer: None,
                };
                Some(Local {
                    name: param_name(p)?,
                    declared,
                })
            })
            .collect()
    }

    fn lambda_params(&self, lambda: Node<'a>) -> Vec<Local<'a>> {
        let Some(params) = lambda.child_by_field_name("parameters") else {
            return Vec::new();
        };
        if params.kind() == "formal_parameters" {
            return self.params(lambda);
        }
        let names: Vec<Node> = if params.kind() == "identifier" {
            vec![params]
        } else {
            children(params).filter(|c| c.kind() == "identifier").collect()
        };
        let local = |(position, name)| Local {
            name,
            declared: LocalType::LambdaParam { lambda, position },
        };
        names.into_iter().enumerate().map(local).collect()
    }

    /// Variables bound by `instanceof` and by patterns in `switch`.
    fn patterns(&self, inside: Option<Node<'a>>, out: &mut Vec<Local<'a>>) {
        let Some(node) = inside else { return };
        let mut bind = |ty: Option<Node<'a>>, name: Option<Node<'a>>| {
            if let (Some(ty), Some(name)) = (ty, name) {
                let declared = LocalType::Written {
                    ty: type_ref(ty, self.text),
                    initializer: None,
                };
                out.push(Local { name, declared });
            }
        };
        match node.kind() {
            "instanceof_expression" => {
                bind(
                    node.child_by_field_name("right"),
                    node.child_by_field_name("name"),
                );
            }
            "type_pattern" | "record_pattern_component" => {
                let ty = children(node).find(|c| is_type(*c));
                bind(ty, children(node).find(|c| c.kind() == "identifier"));
            }
            "lambda_expression" | "class_body" => return,
            _ => {}
        }
        for c in children(node) {
            self.patterns(Some(c), out);
        }
    }

    pub fn local_type(&self, local: &Local<'a>) -> TypeRef {
        match &local.declared {
            LocalType::Written { ty, initializer } if ty.name == "var" => {
                initializer.map_or_else(TypeRef::unknown, |i| self.infer(i))
            }
            LocalType::Written { ty, .. } => self.canonical(ty, local.name),
            LocalType::ElementOf { ty, iterable } if ty.name == "var" => {
                let source = self.infer(*iterable);
                if source.dims > 0 {
                    return TypeRef {
                        dims: source.dims - 1,
                        ..source
                    };
                }
                let iterable = self.graph.as_super(&source, "java.lang.Iterable");
                iterable
                    .and_then(|i| i.args.into_iter().next())
                    .unwrap_or_else(TypeRef::unknown)
            }
            LocalType::ElementOf { ty, .. } => self.canonical(ty, local.name),
            LocalType::LambdaParam { lambda, position } => self.lambda_param_type(*lambda, *position),
        }
    }

    // ---- expressions ---------------------------------------------------

    /// The type of an expression, or the unknown type.
    pub fn infer(&self, node: Node<'a>) -> TypeRef {
        match self.value(node) {
            Some(Value::Object(ty)) => ty,
            _ => TypeRef::unknown(),
        }
    }

    pub fn value(&self, node: Node<'a>) -> Option<Value> {
        if let Some(known) = self.memo.borrow().get(&node.id()) {
            return known.clone();
        }
        // Stops endless recursion through code such as `var x = x + 1`.
        self.memo.borrow_mut().insert(node.id(), None);
        let value = self.compute(node);
        self.memo.borrow_mut().insert(node.id(), value.clone());
        value
    }

    fn compute(&self, node: Node<'a>) -> Option<Value> {
        let field = |name: &str| node.child_by_field_name(name);
        let object = |name: &str| Some(Value::Object(TypeRef::new(name)));
        match node.kind() {
            "identifier" => self.name(self.text(node), node),
            "this" => self.this_types(node).into_iter().next().map(Value::Object),
            "super" => {
                let this = self.this_types(node).into_iter().next()?;
                self.graph.supertypes(&this).into_iter().next().map(Value::Object)
            }
            "parenthesized_expression" => self.value(children(node).next()?),
            "field_access" => {
                let of = self.value(field("object")?)?;
                let name = field("field")?;
                match (&of, name.kind()) {
                    (Value::Type(outer), "this") => Some(Value::Object(outer.clone())),
                    _ => self.select(&of, self.text(name), node),
                }
            }
            "method_invocation" => self.call(node).map(|(_, ty)| Value::Object(ty)),
            "object_creation_expression" => {
                let ty = self.type_at(field("type")?);
                let diamond = field("type")?.kind() == "generic_type" && ty.args.is_empty();
                Some(Value::Object(if diamond {
                    self.fill_diamond(ty, node)
                } else {
                    ty
                }))
            }
            "cast_expression" => field("type").map(|t| Value::Object(self.type_at(t))),
            "array_access" => {
                let array = self.infer(field("array")?);
                (array.dims > 0).then(|| {
                    Value::Object(TypeRef {
                        dims: array.dims - 1,
                        ..array
                    })
                })
            }
            "array_creation_expression" => {
                let mut ty = self.type_at(field("type")?);
                ty.dims += children(node)
                    .map(|c| match c.kind() {
                        "dimensions" => self.text(c).matches('[').count() as u8,
                        "dimensions_expr" => 1,
                        _ => 0,
                    })
                    .sum::<u8>();
                Some(Value::Object(ty))
            }
            "class_literal" => {
                let mut of = children(node).next().map(|t| self.type_at(t))?;
                if let Some(wrapper) = boxed(&of.name).filter(|_| of.dims == 0) {
                    of = TypeRef::new(wrapper);
                }
                Some(Value::Object(TypeRef {
                    name: "java.lang.Class".into(),
                    args: vec![of],
                    dims: 0,
                    ..Default::default()
                }))
            }
            "string_literal" => object("java.lang.String"),
            "character_literal" => object("char"),
            "true" | "false" | "instanceof_expression" => object("boolean"),
            "decimal_integer_literal"
            | "hex_integer_literal"
            | "octal_integer_literal"
            | "binary_integer_literal" => object(if self.text(node).ends_with(['l', 'L']) {
                "long"
            } else {
                "int"
            }),
            "decimal_floating_point_literal" | "hex_floating_point_literal" => {
                object(if self.text(node).ends_with(['f', 'F']) {
                    "float"
                } else {
                    "double"
                })
            }
            "unary_expression" if self.text(node).starts_with('!') => object("boolean"),
            "unary_expression" => self.value(field("operand")?),
            "update_expression" => self.value(children(node).next()?),
            "assignment_expression" => self.value(field("left")?),
            "ternary_expression" => {
                let branches = [field("consequence")?, field("alternative")?];
                let known = branches
                    .into_iter()
                    .map(|b| self.infer(b))
                    .find(|t| !t.is_unknown());
                known.map(Value::Object)
            }
            "binary_expression" => {
                let operator = self.text(field("operator")?);
                if matches!(operator, "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||") {
                    return object("boolean");
                }
                let (left, right) = (self.infer(field("left")?), self.infer(field("right")?));
                let string = "java.lang.String";
                if operator == "+" && (left.name == string || right.name == string) {
                    return object(string);
                }
                let order = ["double", "float", "long", "int", "boolean"];
                let unboxed = |t: &TypeRef| {
                    order
                        .iter()
                        .position(|p| t.name == *p || boxed(p) == Some(&t.name))
                        .or((!t.is_unknown()).then_some(3))
                };
                let widest = unboxed(&left)?.min(unboxed(&right)?);
                object(order[widest])
            }
            "switch_expression" => {
                let body = field("body")?;
                let results = children(body)
                    .filter(|c| c.kind() == "switch_rule")
                    .filter_map(|rule| {
                        let result = children(rule)
                            .last()
                            .filter(|r| r.kind() == "expression_statement")?;
                        children(result).next()
                    });
                results
                    .map(|r| self.infer(r))
                    .find(|t| !t.is_unknown())
                    .map(Value::Object)
            }
            _ => None,
        }
    }

    /// `new ArrayList<>(orders)` takes its type arguments from the context and
    /// from what is passed to the constructor.
    fn fill_diamond(&self, mut ty: TypeRef, node: Node<'a>) -> TypeRef {
        let Some(entry) = self.graph.types.find(&ty.name) else {
            return ty;
        };
        ty.args = entry
            .decl
            .type_params
            .iter()
            .map(|p| TypeRef::new(format!("#{}", p.name)))
            .collect();
        let mut bindings = Subst::new();
        if let Some(expected) = self.expected_type(node)
            && let Some(seen) = self.graph.as_super(&ty, &expected.name)
        {
            self.unify(&seen, &expected, &mut bindings);
        }
        let args = Self::args(node);
        if bindings.is_empty()
            && let Some(found) = self
                .graph
                .constructors(&ty)
                .iter()
                .find(|f| f.member().accepts(args.len()))
        {
            for (i, arg) in args.iter().enumerate() {
                if let Some(param) = self.param_type(found, i, args.len()) {
                    self.unify(&param, &self.plain_type(*arg), &mut bindings);
                }
            }
        }
        unbound_to_unknown(&substitute(&ty, &bindings))
    }

    /// A simple name in an expression: variable, field, type or package.
    fn name(&self, name: &str, at: Node<'a>) -> Option<Value> {
        // `case NEW:` names a constant of the type that is switched on.
        if let Some(found) = self.switch_constant(name, at) {
            return Some(Value::Object(TypeRef::new(found.owner.decl.name.clone())));
        }
        if let Some(local) = self.local(name, at) {
            return Some(Value::Object(self.local_type(&local)));
        }
        if let Some(found) = self.field(name, at) {
            return Some(Value::Object(self.graph.member_type(&found, &found.member().ty)));
        }
        if let Some(entry) = self.graph.resolve_name(name, self.unit, &self.enclosing_type(at)) {
            return Some(Value::Type(TypeRef::new(entry.decl.name.clone())));
        }
        Some(Value::Package(name.to_owned()))
    }

    /// A field that can be used by its simple name.
    fn field(&self, name: &str, at: Node<'a>) -> Option<Found> {
        self.this_types(at)
            .iter()
            .find_map(|t| {
                self.graph
                    .field(t, name)
                    .filter(|f| f.inherited_by(&t.name, &self.unit.package))
            })
            .or_else(|| {
                let mut fields = self.imported(name, false);
                let found = fields.next()?;
                fields.next().is_none().then_some(found)
            })
    }

    fn imported(&self, name: &str, methods: bool) -> impl Iterator<Item = Found> {
        self.graph
            .static_imports(&self.unit.package, &self.unit.imports, Some(name))
            .into_iter()
            .filter_map(move |(f, _)| (f.member().kind.is_callable() == methods).then_some(f))
    }

    fn switch_constant(&self, name: &str, at: Node<'a>) -> Option<Found> {
        let label = at.parent().filter(|p| p.kind() == "switch_label")?;
        let mut switch = label.parent();
        while let Some(s) =
            switch.filter(|s| s.kind() != "switch_expression" && s.kind() != "switch_statement")
        {
            switch = s.parent();
        }
        let on = self.infer(switch?.child_by_field_name("condition")?);
        self.graph
            .field(&on, name)
            .filter(|f| f.member().kind == MemberKind::EnumConstant)
    }

    /// `of.name`, where the result may be a field, a nested type or a package.
    fn select(&self, of: &Value, name: &str, at: Node) -> Option<Value> {
        match of {
            Value::Package(package) => {
                let full = format!("{package}.{name}");
                Some(match self.graph.types.find(&full) {
                    Some(entry) => Value::Type(TypeRef::new(entry.decl.name.clone())),
                    None => Value::Package(full),
                })
            }
            Value::Object(ty) | Value::Type(ty) => {
                if ty.dims > 0 && name == "length" {
                    return Some(Value::Object(TypeRef::new("int")));
                }
                if let Some(found) = self.graph.field(&self.bound(ty, at), name) {
                    return Some(Value::Object(self.graph.member_type(&found, &found.member().ty)));
                }
                let nested = self.graph.types.find(&format!("{}.{name}", ty.name))?;
                Some(Value::Type(TypeRef::new(nested.decl.name.clone())))
            }
        }
    }

    // ---- calls -----------------------------------------------------------

    /// What is passed in a call.
    pub fn args(node: Node<'a>) -> Vec<Node<'a>> {
        let list = node
            .child_by_field_name("arguments")
            .into_iter()
            .flat_map(children);
        list.filter(|a| !a.is_extra()).collect()
    }

    /// The method an invocation calls, and the type of the result.
    pub fn call(&self, node: Node<'a>) -> Option<(Found, TypeRef)> {
        let (found, bindings) = self.instantiate(node, true)?;
        let declared = self.graph.member_type(&found, &found.member().ty);
        if found.member().name == "getClass" && found.owner.decl.name == "java.lang.Object" {
            return Some((
                found,
                TypeRef {
                    args: vec![TypeRef::unknown()],
                    ..declared
                },
            ));
        }
        let ty = substitute(&self.open(&found, &declared, &bindings.1), &bindings.0);
        Some((found, ty))
    }

    /// The exceptions a call declares. Those that depend on its arguments are
    /// left out if it is not clear what they are.
    pub fn thrown_by(&self, node: Node<'a>) -> Vec<TypeRef> {
        let Some((found, (bindings, id))) = self.instantiate(node, true) else {
            return Vec::new();
        };
        let declared = found.member().throws.iter().map(|t| {
            let ty = self.graph.member_type(&found, t);
            substitute(&self.open(&found, &ty, &id), &bindings)
        });
        declared
            .filter(|t| t.variable().is_none() && !t.is_unknown())
            .collect()
    }

    /// Everything a call can mean by its name. Each comes with whether the
    /// arguments before `current`, and the number of commas, go with it.
    pub fn overloads(&self, node: Node<'a>, current: usize) -> Vec<(Found, bool)> {
        let args = Self::args(node);
        let types: Vec<TypeRef> = args.iter().take(current).map(|a| self.plain_type(*a)).collect();
        let is_possible = |f: &Found| {
            let m = f.member();
            let has_room = current == 0 || current < m.params.len() || m.flags.contains(Flags::VARARGS);
            has_room
                && types
                    .iter()
                    .enumerate()
                    .all(|(i, t)| self.fitness(f, i, args[i], t) > MISFIT)
        };
        let all = self.candidates(node).0.into_iter();
        all.map(|f| {
            let possible = is_possible(&f);
            (f, possible)
        })
        .collect()
    }

    /// The flag identifies unqualified calls resolved through static imports.
    /// Unlike an inheritance walk, import ordering can never break a tie.
    fn candidates(&self, node: Node<'a>) -> (Vec<Found>, bool) {
        let methods = match node.kind() {
            "enum_constant" => self.graph.constructors(&TypeRef::new(self.enclosing_type(node))),
            "object_creation_expression" => {
                let ty = node.child_by_field_name("type").map(|t| self.type_at(t));
                ty.map(|t| self.graph.constructors(&t)).unwrap_or_default()
            }
            "explicit_constructor_invocation" => {
                let this = self.this_types(node).into_iter().next();
                let keyword = node.child_by_field_name("constructor").map(|c| c.kind());
                let target = match keyword {
                    Some("super") => this.and_then(|t| self.graph.supertypes(&t).into_iter().next()),
                    _ => this,
                };
                target.map(|t| self.graph.constructors(&t)).unwrap_or_default()
            }
            _ => {
                let Some(name) = node.child_by_field_name("name").map(|n| self.text(n)) else {
                    return (vec![], false);
                };
                if let Some(object) = node.child_by_field_name("object") {
                    let of = self.value(object);
                    let Some(ty) = of.as_ref().and_then(Value::ty) else {
                        return (vec![], false);
                    };
                    self.graph.methods(&self.bound(ty, node), name)
                } else if let Some(own) = self
                    .this_types(node)
                    .into_iter()
                    .map(|t| {
                        let mut methods = self.graph.methods(&t, name);
                        methods.retain(|f| f.inherited_by(&t.name, &self.unit.package));
                        methods
                    })
                    .find(|methods| !methods.is_empty())
                {
                    own
                } else {
                    return (self.imported(name, true).collect(), true);
                }
            }
        };
        (methods, false)
    }

    /// Chooses an overload and works out its type parameters. With `lambdas`
    /// the results of lambda arguments are used as well, which must not be
    /// done while the type of a lambda parameter is being worked out.
    fn instantiate(&self, node: Node<'a>, lambdas: bool) -> Option<(Found, (Subst, u32))> {
        let args = Self::args(node);
        let (candidates, imported) = self.candidates(node);
        let fitting: Vec<&Found> = candidates
            .iter()
            .filter(|f| f.member().accepts(args.len()))
            .collect();
        let found = match fitting.as_slice() {
            [] if imported => return None,
            [] => candidates.first()?.clone(),
            [only] if !imported => (*only).clone(),
            several => {
                let types: Vec<TypeRef> = args.iter().map(|a| self.plain_type(*a)).collect();
                // A method that takes the arguments as they are comes before
                // one that collects them in an array, however well it fits.
                let rank = |f: &Found| {
                    let fits = types
                        .iter()
                        .enumerate()
                        .map(|(i, t)| self.fitness(f, i, args[i], t));
                    let (mut sum, mut possible) = (0, true);
                    for fit in fits {
                        sum += fit;
                        possible &= fit > MISFIT;
                    }
                    let m = f.member();
                    let spread = m.flags.contains(Flags::VARARGS)
                        && !(args.len() == m.params.len() && types.last().is_some_and(|t| t.dims > 0));
                    // Strict invocation (including numeric widening) comes
                    // before boxing. For competing imports compare formal
                    // types, not a sum that can hide incomparable overloads.
                    let boxing = imported
                        && types
                            .iter()
                            .zip(&m.params)
                            .any(|(ty, p)| !ty.is_unknown() && ty.is_primitive() != p.ty.is_primitive());
                    (possible, !spread, !boxing, if imported { 0 } else { sum })
                };
                let ranks: Vec<_> = several.iter().map(|f| rank(f)).collect();
                let best = ranks.iter().max()?;
                if imported
                    && (!best.0
                        || several.len() > 1
                            && args.iter().zip(&types).any(|(arg, ty)| {
                                ty.is_unknown()
                                    && !matches!(
                                        arg.kind(),
                                        "null_literal" | "method_reference" | "lambda_expression"
                                    )
                            }))
                {
                    return None;
                }
                let equal: Vec<&Found> = several
                    .iter()
                    .zip(&ranks)
                    .filter(|(_, r)| *r == best)
                    .map(|(f, _)| *f)
                    .collect();
                // A tie can prefer the most derived declaration during an
                // inheritance walk. Imports need one unambiguous winner.
                let mut specific = equal
                    .iter()
                    .filter(|f| equal.iter().all(|o| self.is_as_specific(f, o)));
                let unique = specific.next();
                if imported && (unique.is_none() || specific.next().is_some()) {
                    return None;
                }
                (**unique.or(equal.first())?).clone()
            }
        };

        let id = self.fresh.get() + 1;
        self.fresh.set(id);
        let mut bindings = Subst::new();
        let m = found.member().clone();
        for pass in [false, true] {
            for (i, arg) in args.iter().enumerate() {
                let functional = matches!(arg.kind(), "lambda_expression" | "method_reference");
                if functional != pass || pass && !lambdas {
                    continue;
                }
                let Some(param) = self.param_type(&found, i, args.len()) else {
                    continue;
                };
                let param = substitute(&self.open(&found, &param, &id), &bindings);
                if functional {
                    self.bind_function(*arg, &param, &mut bindings);
                } else if !m.type_params.is_empty() || param.variable().is_some() {
                    self.unify(&param, &self.infer(*arg), &mut bindings);
                }
            }
        }
        Some((found, (bindings, id)))
    }

    /// Gives the method's own type parameters names that are unique to one
    /// call, so that nested calls of the same method do not mix them up.
    fn open(&self, found: &Found, ty: &TypeRef, id: &u32) -> TypeRef {
        let own = found.member().type_params.iter();
        let renamed = own
            .map(|p| (p.name.clone(), TypeRef::new(format!("#{}@{id}", p.name))))
            .collect();
        substitute(ty, &renamed)
    }

    fn param_type(&self, found: &Found, position: usize, args: usize) -> Option<TypeRef> {
        let m = found.member();
        let last = m.params.len().checked_sub(1)?;
        let mut ty = self.graph.member_type(found, &m.params[position.min(last)].ty);
        if m.flags.contains(Flags::VARARGS) && position >= last && (position > last || args != m.params.len())
        {
            ty.dims = ty.dims.saturating_sub(1);
        }
        Some(ty)
    }

    /// The type of an argument, without looking into lambdas.
    fn plain_type(&self, arg: Node<'a>) -> TypeRef {
        if matches!(arg.kind(), "lambda_expression" | "method_reference") {
            TypeRef::unknown()
        } else {
            self.infer(arg)
        }
    }

    /// Whether everything `a` accepts is accepted by `b` as well.
    fn is_as_specific(&self, a: &Found, b: &Found) -> bool {
        let types = |f: &Found| {
            f.member()
                .params
                .iter()
                .map(|p| self.graph.member_type(f, &p.ty))
                .collect::<Vec<_>>()
        };
        let (a, b) = (types(a), types(b));
        a.len() == b.len()
            && a.iter().zip(&b).all(|(x, y)| {
                x.name == y.name && x.dims == y.dims
                    || x.is_primitive() && y.is_primitive() && widens(&x.name, &y.name)
                    || x.dims == y.dims
                        && x.variable().is_none()
                        && !x.is_primitive()
                        && self.graph.is_subtype(x, &y.name)
            })
    }

    fn fitness(&self, found: &Found, position: usize, arg: Node<'a>, ty: &TypeRef) -> i32 {
        let count = arg
            .parent()
            .map_or(0, |list| children(list).filter(|a| !a.is_extra()).count());
        let Some(mut param) = self.param_type(found, position, count) else {
            return 0;
        };
        let last = position + 1 == found.member().params.len();
        if last && found.member().flags.contains(Flags::VARARGS) && count == position + 1 && ty.dims == 0 {
            param.dims = param.dims.saturating_sub(1);
        }
        match arg.kind() {
            "lambda_expression" => {
                let wanted = self.lambda_params(arg).len();
                return match self.graph.functional_method(&param) {
                    Some(f) if f.member().params.len() == wanted => {
                        // A lambda whose body is a value prefers `Function`
                        // over `Consumer`.
                        let block = arg
                            .child_by_field_name("body")
                            .is_some_and(|b| b.kind() == "block");
                        if !block && f.member().ty.name == "void" {
                            1
                        } else {
                            2
                        }
                    }
                    Some(_) => MISFIT,
                    None if param.variable().is_some() || param.is_unknown() => 0,
                    None => MISFIT,
                };
            }
            "method_reference" => return self.reference_fitness(arg, &param),
            "null_literal" => return if param.is_primitive() { MISFIT } else { 0 },
            _ => {}
        }
        if ty.is_unknown() || param.variable().is_some() || ty.variable().is_some() {
            return 0;
        }
        if ty.name == param.name && ty.dims == param.dims {
            return 4;
        }
        if ty.dims != param.dims {
            return if param.name == "java.lang.Object" && param.dims == 0 {
                1
            } else {
                MISFIT
            };
        }
        match (boxed(&ty.name), boxed(&param.name)) {
            // Numbers widen: an int can be passed as a long.
            (Some(_), Some(_)) => {
                if ty.dims == 0 && widens(&ty.name, &param.name) {
                    2
                } else {
                    MISFIT
                }
            }
            (Some(wrapper), None) if wrapper == param.name => 3,
            (Some(_), None) if param.name == "java.lang.Object" => 1,
            (Some(wrapper), None) if self.graph.is_subtype(&TypeRef::new(wrapper), &param.name) => 2,
            (None, Some(wrapper)) if wrapper == ty.name => 1,
            (None, None) if param.name == "java.lang.Object" => 1,
            (None, None) if self.graph.is_subtype(ty, &param.name) => 3,
            _ => MISFIT,
        }
    }

    fn reference_fitness(&self, reference: Node<'a>, param: &TypeRef) -> i32 {
        let Some(function) = self.graph.functional_method(param) else {
            return if param.variable().is_some() || param.is_unknown() {
                0
            } else {
                MISFIT
            };
        };
        let Some((Some(target), owner)) = self.method_reference(reference, None) else {
            return 1;
        };
        let (wanted, m) = (function.member(), target.member());
        if m.kind == MemberKind::Constructor {
            return 2;
        }
        let boolean = |t: &TypeRef| matches!(t.name.as_str(), "boolean" | "java.lang.Boolean" | "Boolean");
        if wanted.ty.name == "boolean" && !boolean(&m.ty) || wanted.ty.name != "void" && m.ty.name == "void" {
            return MISFIT;
        }
        // `Order::getId` is called on the first argument of the function.
        if !m.is_static()
            && let Some(first) = wanted
                .params
                .first()
                .map(|p| self.graph.member_type(&function, &p.ty))
            && first.variable().is_none()
            && !first.is_unknown()
            && !self.graph.is_subtype(&first, &owner.name)
            && !self.graph.is_subtype(&owner, &first.name)
        {
            return MISFIT;
        }
        2
    }

    /// Makes two types equal by giving values to the variables in both.
    fn unify(&self, pattern: &TypeRef, actual: &TypeRef, bindings: &mut Subst) {
        let pattern = substitute(pattern, bindings);
        let actual = substitute(actual, bindings);
        if actual.is_unknown() || pattern.is_unknown() || pattern == actual {
            return;
        }
        if let Some(v) = pattern.variable() {
            if actual.dims >= pattern.dims {
                let mut value = TypeRef {
                    dims: actual.dims - pattern.dims,
                    ..actual
                };
                if let Some(wrapper) = boxed(&value.name).filter(|_| value.dims == 0) {
                    value = TypeRef::new(wrapper);
                }
                bindings.insert(v.to_owned(), value);
            }
            return;
        }
        if let Some(v) = actual.variable() {
            bindings.insert(v.to_owned(), pattern);
            return;
        }
        let same = if pattern.name == actual.name {
            Some(actual)
        } else {
            self.graph.as_super(&actual, &pattern.name)
        };
        let Some(same) = same else { return };
        for (p, a) in pattern.args.iter().zip(&same.args) {
            self.unify(p, a, bindings);
        }
    }

    /// Learns from what a lambda or method reference returns.
    fn bind_function(&self, arg: Node<'a>, param: &TypeRef, bindings: &mut Subst) {
        let Some(function) = self.graph.functional_method(param) else {
            return;
        };
        let wanted = self.graph.member_type(&function, &function.member().ty);
        if wanted.name == "void" {
            return;
        }
        let result = match arg.kind() {
            "lambda_expression" => {
                let Some(body) = arg.child_by_field_name("body") else {
                    return;
                };
                if body.kind() == "block" {
                    returned(body)
                        .into_iter()
                        .map(|r| self.infer(r))
                        .find(|t| !t.is_unknown())
                } else {
                    Some(self.infer(body))
                }
            }
            _ => {
                let first = function.member().params.first();
                let first = first.map(|p| self.graph.member_type(&function, &p.ty));
                self.method_reference(arg, first.as_ref())
                    .map(|(found, owner)| match found {
                        Some(found) if found.member().kind == MemberKind::Constructor => owner,
                        Some(found) => self.graph.member_type(&found, &found.member().ty),
                        None => owner,
                    })
            }
        };
        if let Some(result) = result {
            self.unify(&wanted, &result, bindings);
        }
    }

    /// `Order::getId`: the method and the type before the colons.
    fn method_reference(
        &self,
        node: Node<'a>,
        receiver: Option<&TypeRef>,
    ) -> Option<(Option<Found>, TypeRef)> {
        let first = children(node).next()?;
        let mut ty = if is_type(first) {
            self.type_at(first)
        } else {
            self.value(first)?.ty()?.clone()
        };
        // `List::size` takes its type arguments from the object it is called on.
        if ty.args.is_empty()
            && let Some(known) = receiver.and_then(|r| self.graph.as_super(r, &ty.name))
        {
            ty = known;
        }
        let name = children(node)
            .last()
            .filter(|n| n.kind() == "identifier" && *n != first);
        match name {
            None => Some((self.graph.constructors(&ty).into_iter().next(), ty)),
            Some(name) => Some((
                self.graph
                    .methods(&self.bound(&ty, node), self.text(name))
                    .into_iter()
                    .next(),
                ty,
            )),
        }
    }

    fn lambda_param_type(&self, lambda: Node<'a>, position: usize) -> TypeRef {
        let Some(function) = self
            .functional_type(lambda)
            .and_then(|t| self.graph.functional_method(&t))
        else {
            return TypeRef::unknown();
        };
        let param = function.member().params.get(position);
        let ty = param.map_or_else(TypeRef::unknown, |p| self.graph.member_type(&function, &p.ty));
        if ty.variable().is_some_and(|v| v.contains('@')) {
            TypeRef::unknown()
        } else {
            ty
        }
    }

    /// The functional interface a lambda implements.
    pub fn functional_type(&self, lambda: Node<'a>) -> Option<TypeRef> {
        let parent = lambda.parent()?;
        if parent.kind() != "argument_list" {
            return self.expected_type(lambda);
        }
        let call = parent.parent()?;
        let args = Self::args(call);
        let position = args.iter().position(|a| *a == lambda)?;
        let (found, (mut bindings, id)) = self.instantiate(call, false)?;
        // `toMap(User::getId, u -> u)` learns about `u` only from the stream
        // it is collected from.
        if !found.member().type_params.is_empty()
            && let Some(expected) = self.expected_type(call)
        {
            let result = self.open(&found, &self.graph.member_type(&found, &found.member().ty), &id);
            self.unify(&result, &expected, &mut bindings);
        }
        let mut param = self.param_type(&found, position, args.len())?;
        // The only one of a variable number of arguments. No lambda is an array.
        param.dims = 0;
        Some(substitute(&self.open(&found, &param, &id), &bindings))
    }

    /// The type the surrounding code wants an expression to have.
    pub fn expected_type(&self, node: Node<'a>) -> Option<TypeRef> {
        let parent = node.parent()?;
        match parent.kind() {
            "argument_list" => {
                let call = parent.parent()?;
                let args = Self::args(call);
                let position = args.iter().position(|a| *a == node)?;
                let (candidates, _) = self.candidates(call);
                let found = candidates.iter().find(|f| f.member().accepts(args.len()))?;
                let param = self.param_type(found, position, args.len())?;
                // Variables of the outer method are not known yet.
                let own: Subst = found
                    .member()
                    .type_params
                    .iter()
                    .map(|p| (p.name.clone(), TypeRef::unknown()))
                    .collect();
                Some(substitute(&param, &own))
            }
            "variable_declarator" => {
                let declaration = parent.parent()?;
                let ty = declaration.child_by_field_name("type")?;
                (self.text(ty) != "var").then(|| self.type_at(ty))
            }
            "assignment_expression" => {
                let left = parent.child_by_field_name("left")?;
                (left != node).then(|| self.infer(left))
            }
            "return_statement" | "lambda_expression" => {
                let mut scope = if parent.kind() == "lambda_expression" {
                    Some(parent)
                } else {
                    parent.parent()
                };
                while let Some(s) = scope {
                    match s.kind() {
                        "method_declaration" => {
                            return s.child_by_field_name("type").map(|t| self.type_at(t));
                        }
                        "lambda_expression" => {
                            let function = self.graph.functional_method(&self.functional_type(s)?)?;
                            return Some(self.graph.member_type(&function, &function.member().ty));
                        }
                        _ => scope = s.parent(),
                    }
                }
                None
            }
            "parenthesized_expression" | "ternary_expression" => self.expected_type(parent),
            _ => None,
        }
    }

    // ---- symbols ---------------------------------------------------------

    /// What the identifier `node` refers to.
    pub fn symbol(&self, node: Node<'a>) -> Option<Symbol> {
        let parent = node.parent()?;
        let name = self.text(node);
        let is = |field: &str| parent.child_by_field_name(field) == Some(node);
        match parent.kind() {
            _ if type_kind(parent).is_some() && is("name") => {
                return self
                    .graph
                    .types
                    .find(&self.enclosing_type(node))
                    .map(Symbol::Type);
            }
            "method_declaration"
            | "constructor_declaration"
            | "annotation_type_element_declaration"
            | "enum_constant"
                if is("name") =>
            {
                return self.declared_member(node);
            }
            "compact_constructor_declaration" => {
                return self
                    .graph
                    .types
                    .find(&self.enclosing_type(node))
                    .map(Symbol::Type);
            }
            "variable_declarator" if is("name") => {
                let holder = parent.parent()?;
                if matches!(holder.kind(), "field_declaration" | "constant_declaration") {
                    return self.declared_member(node);
                }
            }
            "formal_parameter" if parent.parent()?.parent()?.kind() == "record_declaration" => {
                return self.declared_member(node);
            }
            "method_invocation" if is("name") => {
                return self.call(parent).map(|(found, _)| Symbol::Member(found));
            }
            "method_reference" if children(parent).next() != Some(node) => {
                let receiver = self
                    .functional_type(parent)
                    .and_then(|t| self.graph.functional_method(&t))
                    .and_then(|f| {
                        let first = f.member().params.first()?;
                        Some(self.graph.member_type(&f, &first.ty))
                    });
                return self
                    .method_reference(parent, receiver.as_ref())?
                    .0
                    .map(Symbol::Member);
            }
            "field_access" if is("field") => {
                let of = self.value(parent.child_by_field_name("object")?)?;
                if let Some(found) = of.ty().and_then(|t| self.graph.field(&self.bound(t, node), name)) {
                    return Some(Symbol::Member(found));
                }
                return match self.select(&of, name, node)? {
                    Value::Type(t) => self.graph.types.find(&t.name).map(Symbol::Type),
                    Value::Package(p) => Some(Symbol::Package(p)),
                    Value::Object(_) => None,
                };
            }
            "element_value_pair" if is("key") => {
                let annotation = parent.parent()?.parent()?.child_by_field_name("name")?;
                let ty = self.canonical(&TypeRef::new(self.text(annotation)), node);
                return self
                    .graph
                    .methods(&ty, name)
                    .into_iter()
                    .next()
                    .map(Symbol::Member);
            }
            "scoped_identifier" | "import_declaration" | "package_declaration" => {
                if let Some(symbol) = self.path_symbol(node) {
                    return Some(symbol);
                }
            }
            "labeled_statement" | "break_statement" | "continue_statement" => return None,
            _ => {}
        }
        if node.kind() == "type_identifier" {
            return self.type_symbol(node);
        }

        if let Some(found) = self.switch_constant(name, node) {
            return Some(Symbol::Member(found));
        }
        // The name in a declaration is its own first match.
        let declares = matches!(
            parent.kind(),
            "variable_declarator"
                | "formal_parameter"
                | "spread_parameter"
                | "catch_formal_parameter"
                | "resource"
                | "enhanced_for_statement"
                | "lambda_expression"
                | "inferred_parameters"
                | "instanceof_expression"
                | "type_pattern"
                | "record_pattern_component"
        );
        let here = declares.then(|| self.declared_local(node)).flatten();
        if let Some(local) = here.or_else(|| self.local(name, node)) {
            let ty = self.local_type(&local);
            return Some(Symbol::Local {
                name: name.to_owned(),
                span: span_of(local.name, self.text),
                ty,
            });
        }
        if let Some(found) = self.field(name, node) {
            return Some(Symbol::Member(found));
        }
        match self
            .graph
            .resolve_name(name, self.unit, &self.enclosing_type(node))
        {
            Some(entry) => Some(Symbol::Type(entry)),
            None => Some(Symbol::Package(name.to_owned())),
        }
    }

    /// Finds the variable that is declared at `name` itself.
    fn declared_local(&self, name: Node<'a>) -> Option<Local<'a>> {
        // Seen from the end of the scope, the declaration is visible.
        let mut scope = name.parent()?;
        loop {
            let last = scope
                .child_by_field_name("body")
                .or_else(|| children(scope).last())?;
            let from = children(last).last().unwrap_or(last);
            let mut found = None;
            self.each_local(from, &mut |local| {
                let same = local.name == name;
                if same {
                    found = Some(local);
                }
                same
            });
            if found.is_some() {
                return found;
            }
            scope = scope.parent().filter(|p| type_kind(*p).is_none())?;
        }
    }

    fn declared_member(&self, name: Node<'a>) -> Option<Symbol> {
        if let Some(found) = self.overridden_here(name) {
            return Some(Symbol::Member(found));
        }
        let owner = self.graph.types.find(&self.enclosing_type(name))?;
        let offset = name.start_byte() as u32;
        let same = |m: &Member| m.span.offset == offset && !m.flags.contains(Flags::GENERATED);
        let index = owner.decl.members.iter().position(same)?;
        Some(Symbol::Member(Found {
            owner,
            index,
            generics: Subst::new(),
        }))
    }

    /// What a method of an anonymous class implements. Such a class has no name,
    /// so its methods are known by those of its supertype.
    fn overridden_here(&self, name: Node<'a>) -> Option<Found> {
        let method = name.parent().filter(|m| m.kind() == "method_declaration")?;
        let body = method.parent().filter(|b| b.kind() == "class_body")?;
        let holder = body.parent()?;
        let ty = match holder.kind() {
            "object_creation_expression" => self.type_at(holder.child_by_field_name("type")?),
            "enum_constant" => TypeRef::new(self.enclosing_type(holder)),
            _ => return None,
        };
        let params: Vec<TypeRef> = method
            .child_by_field_name("parameters")
            .into_iter()
            .flat_map(children)
            .filter(|p| matches!(p.kind(), "formal_parameter" | "spread_parameter"))
            .map(|p| self.canonical(&param_type(p, self.text), p))
            .collect();
        let mut same = self.graph.methods(&ty, self.text(name));
        same.retain(|f| f.member().params.len() == params.len() && !f.member().is_static());
        let fits = |f: &Found| {
            let theirs = f.member().params.iter().map(|p| self.graph.member_type(f, &p.ty));
            theirs.zip(&params).all(|(a, b)| same_erasure(&a, b))
        };
        match same.len() {
            0 | 1 => same.pop(),
            _ => same.into_iter().find(fits),
        }
    }

    fn type_symbol(&self, node: Node<'a>) -> Option<Symbol> {
        let parent = node.parent()?;
        // In `Map.Entry`, the identifier `Map` stands for itself only.
        let name: String = if parent.kind() == "scoped_type_identifier" {
            let upto = self.text.get(parent.start_byte()..node.end_byte())?;
            upto.chars().filter(|c| !c.is_whitespace()).collect()
        } else {
            self.text(node).to_owned()
        };
        if let Some(declared) = self.type_param(&name, node) {
            let bound = self.bound(&TypeRef::new(format!("#{name}")), node);
            let span = span_of(declared, self.text);
            return Some(Symbol::TypeParam { name, span, bound });
        }
        let entry = self
            .graph
            .resolve_name(&name, self.unit, &self.enclosing_type(node));
        let Some(entry) = entry else {
            return parent
                .kind()
                .starts_with("scoped")
                .then_some(Symbol::Package(name));
        };
        // `new Order(…)` refers to the constructor, if one is written down.
        let new = if parent.kind() == "generic_type" {
            parent.parent()
        } else {
            Some(parent)
        };
        if let Some(new) = new.filter(|n| n.kind() == "object_creation_expression")
            && let Some((found, _)) = self.instantiate(new, false)
            && !found.member().flags.contains(Flags::GENERATED)
        {
            return Some(Symbol::Member(found));
        }
        Some(Symbol::Type(entry))
    }

    /// A part of an import, a package or an annotation name.
    fn path_symbol(&self, node: Node<'a>) -> Option<Symbol> {
        let mut top = node;
        while let Some(p) = top.parent().filter(|p| p.kind() == "scoped_identifier") {
            top = p;
        }
        let statement = top.parent()?;
        let path: String = self
            .text
            .get(top.start_byte()..node.end_byte())?
            .split_whitespace()
            .collect();
        if statement.kind() != "import_declaration" {
            let entry = self
                .graph
                .resolve_name(&path, self.unit, &self.enclosing_type(node));
            return Some(entry.map_or(Symbol::Package(path), Symbol::Type));
        }
        if let Some(entry) = self.graph.types.find(&path) {
            return Some(Symbol::Type(entry));
        }
        if let Some((owner, member)) = path.rsplit_once('.')
            && self.graph.types.find(owner).is_some()
        {
            let owner = TypeRef::new(owner);
            let found = self.graph.field(&owner, member);
            return found
                .or_else(|| self.graph.methods(&owner, member).into_iter().next())
                .map(Symbol::Member);
        }
        Some(Symbol::Package(path))
    }
}

/// The expressions a block returns, not counting those of nested lambdas.
fn returned(block: Node) -> Vec<Node> {
    let mut out = Vec::new();
    let mut stack = vec![block];
    while let Some(node) = stack.pop() {
        if node.kind() == "return_statement" {
            out.extend(children(node).next());
        } else if !matches!(node.kind(), "lambda_expression" | "class_body") {
            stack.extend(children(node).collect::<Vec<_>>().into_iter().rev());
        }
    }
    out
}

fn unbound_to_unknown(ty: &TypeRef) -> TypeRef {
    if ty.variable().is_some() {
        return TypeRef::unknown();
    }
    TypeRef {
        name: ty.name.clone(),
        args: ty.args.iter().map(unbound_to_unknown).collect(),
        dims: ty.dims,
        wild: ty.wild,
    }
}
