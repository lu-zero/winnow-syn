//! Feature `attrs`: read-only traversal of the AST, like syn's `Visit`.
//!
//! Every node the walk reaches has a `visit_*` method with a default body that
//! walks its children.  Override a method and do not call the default to stop
//! the walk below that node, which is how syn prunes a subtree.
//!
//! winnow-syn models some syn nodes differently, so a few methods map to the
//! closest node instead of a type of their own:
//!
//! | syn | here |
//! |---|---|
//! | `Lifetime` | [`Ident`], without the `'` |
//! | `TypePath` | `Type::Path`, whose `Path` holds the `qself` |
//! | `TypeReference` | `Type::Ref` |
//! | `TypeFnPtr` | `Type::BareFn` |
//! | `NamedArg` | [`BareFnArg`], without its attributes |
//! | `FnPtrVariadic` | the `variadic` flag of `Type::BareFn` |
//! | `ParenthesizedGenericArguments` | `Type::TraitFn` |
//! | `BoundLifetimes` | the `for<...>` list, [`ForLifetime`] |
//! | `ReturnType` | `Option<Type>` |
//! | `ImplItemFn` | `FnItem` |
//! | `ImplItem` | `Item` inside `ImplItem` |
//! | `ItemExternCrate` | [`ExternCrate`] |
//! | `MetaList` | a `MetaItem` whose kind is `MetaKind::List` |
//!
//! Fields that hold raw [`TokenStream`]s (opaque types, macro arguments,
//! expression initializers, function bodies) are not visited: there is no AST
//! in them until the matching parser is called.

use crate::attrs::{AttrPath, Attribute, MetaItem};
#[cfg(feature = "derive")]
use crate::derive::{Data, DeriveInput, Field, Fields, Variant};
#[cfg(feature = "expr")]
use crate::expr::{
    Block, ClosureParam, Cond, Expr, Label, MatchArm, Member, Stmt, StmtKind, StructField,
};
#[cfg(feature = "generics")]
use crate::generics::{Bound, GenericParam, Generics, WhereClause, WherePredicate};
#[cfg(feature = "item")]
use crate::item::{
    ConstItem, ExternCrate, FnArg, FnItem, ForeignItem, ForeignMod, ImplItem, Item, ItemKind,
    Macro2Item, MacroItem, ModItem, Receiver, Signature, StaticItem, TraitAlias, TraitItem,
    TypeItem, TypedArg, UseTree, Variadic,
};
#[cfg(feature = "pat")]
use crate::pat::{
    Binding as PatBinding, FieldPat, FieldPatKind, Guard, MacroPat, Pat, PatKind, PatWithGuard,
    RangePat, RefPat, StructPat, TupleStructPat, TypePat,
};
#[cfg(feature = "types")]
use crate::path::{AssocBound, Binding, GenericArg, GenericArgs, Path, PathSegment, QSelf};
#[cfg(feature = "types")]
use crate::ty::{BareFnArg, ConstArg, ForLifetime, Type};
use crate::*;

/// A read-only walk over the AST.  See the [module documentation](self).
pub trait Visit<'ast> {
    /// A name, in a path, a pattern, a field, or anywhere else one appears.
    fn visit_ident(&mut self, i: &'ast Ident) {
        visit_ident(self, i);
    }

    /// A lifetime, without its `'`.
    fn visit_lifetime(&mut self, i: &'ast Ident) {
        visit_lifetime(self, i);
    }

    // ---- types ----

    /// A type, dispatching to one method per [`Type`] variant.
    #[cfg(feature = "types")]
    fn visit_type(&mut self, i: &'ast Type) {
        visit_type(self, i);
    }

    /// `Type::Path`: a path, with its `qself`.
    #[cfg(feature = "types")]
    fn visit_type_path(&mut self, i: &'ast Path) {
        visit_type_path(self, i);
    }

    /// `Type::Ref`: `&'a mut T`.
    #[cfg(feature = "types")]
    fn visit_type_reference(&mut self, i: &'ast Type) {
        visit_type_reference(self, i);
    }

    /// `Type::Ptr`: `*const T` or `*mut T`.
    #[cfg(feature = "types")]
    fn visit_type_ptr(&mut self, i: &'ast Type) {
        visit_type_ptr(self, i);
    }

    /// `Type::Tuple`.
    #[cfg(feature = "types")]
    fn visit_type_tuple(&mut self, i: &'ast [Type]) {
        visit_type_tuple(self, i);
    }

    /// `Type::Array`.  The length is raw tokens and is not visited.
    #[cfg(feature = "types")]
    fn visit_type_array(&mut self, i: &'ast Type) {
        visit_type_array(self, i);
    }

    /// `Type::Slice`.
    #[cfg(feature = "types")]
    fn visit_type_slice(&mut self, i: &'ast Type) {
        visit_type_slice(self, i);
    }

    /// `Type::Macro`.  The arguments are raw tokens and are not visited.
    #[cfg(feature = "types")]
    fn visit_type_macro(&mut self, i: &'ast Type) {
        visit_type_macro(self, i);
    }

    /// `Type::BareFn`, syn's `TypeFnPtr`.
    #[cfg(feature = "types")]
    fn visit_type_fn_ptr(&mut self, i: &'ast Type) {
        visit_type_fn_ptr(self, i);
    }

    /// One parameter of a fn pointer, `x: T` or `T`, syn's `NamedArg`.
    #[cfg(feature = "types")]
    fn visit_bare_fn_arg(&mut self, i: &'ast BareFnArg) {
        visit_bare_fn_arg(self, i);
    }

    /// `Type::TraitFn`, syn's parenthesized generic arguments.
    #[cfg(feature = "types")]
    fn visit_parenthesized_generic_arguments(&mut self, i: &'ast Type) {
        visit_parenthesized_generic_arguments(self, i);
    }

    /// `Type::Forall`: `for<'a> T`.
    #[cfg(feature = "types")]
    fn visit_type_forall(&mut self, i: &'ast Type) {
        visit_type_forall(self, i);
    }

    /// `Type::Maybe`: `?Trait` in a bound list.
    #[cfg(feature = "types")]
    fn visit_type_maybe(&mut self, i: &'ast Type) {
        visit_type_maybe(self, i);
    }

    /// `Type::TraitObject`: `dyn A + B`.
    #[cfg(feature = "types")]
    fn visit_type_trait_object(&mut self, i: &'ast Type) {
        visit_type_trait_object(self, i);
    }

    /// `Type::ImplTrait`.
    #[cfg(feature = "types")]
    fn visit_type_impl_trait(&mut self, i: &'ast Type) {
        visit_type_impl_trait(self, i);
    }

    /// `Type::PreciseCapture`: `use<'a, T>`.
    #[cfg(feature = "types")]
    fn visit_type_precise_capture(&mut self, i: &'ast Type) {
        visit_type_precise_capture(self, i);
    }

    /// `Type::Paren`.
    #[cfg(feature = "types")]
    fn visit_type_paren(&mut self, i: &'ast Type) {
        visit_type_paren(self, i);
    }

    /// `Type::Group`: an invisible group around a type.
    #[cfg(feature = "types")]
    fn visit_type_group(&mut self, i: &'ast Type) {
        visit_type_group(self, i);
    }

    // ---- paths ----

    /// A path, including its `qself` and its segments.
    #[cfg(feature = "types")]
    fn visit_path(&mut self, i: &'ast Path) {
        visit_path(self, i);
    }

    /// The `<T as Trait>` of a qualified path.
    #[cfg(feature = "types")]
    fn visit_qself(&mut self, i: &'ast QSelf) {
        visit_qself(self, i);
    }

    /// One `::`-separated segment.
    #[cfg(feature = "types")]
    fn visit_path_segment(&mut self, i: &'ast PathSegment) {
        visit_path_segment(self, i);
    }

    /// The `<...>` of a segment, syn's `PathArguments`.
    #[cfg(feature = "types")]
    fn visit_path_arguments(&mut self, i: &'ast GenericArgs) {
        visit_path_arguments(self, i);
    }

    /// One argument inside `<...>`.
    #[cfg(feature = "types")]
    fn visit_generic_argument(&mut self, i: &'ast GenericArg) {
        visit_generic_argument(self, i);
    }

    /// A const argument.  Its tokens are not parsed here.
    #[cfg(feature = "types")]
    fn visit_const_arg(&mut self, i: &'ast ConstArg) {
        visit_const_arg(self, i);
    }

    /// `Item = T` inside `<...>`.
    #[cfg(feature = "types")]
    fn visit_binding(&mut self, i: &'ast Binding) {
        visit_binding(self, i);
    }

    /// `Item: Bound` inside `<...>`.
    #[cfg(feature = "types")]
    fn visit_assoc_bound(&mut self, i: &'ast AssocBound) {
        visit_assoc_bound(self, i);
    }

    // ---- generics ----

    /// A parameter list and its `where` clause.
    #[cfg(feature = "generics")]
    fn visit_generics(&mut self, i: &'ast Generics) {
        visit_generics(self, i);
    }

    /// One parameter, dispatching by kind.
    #[cfg(feature = "generics")]
    fn visit_generic_param(&mut self, i: &'ast GenericParam) {
        visit_generic_param(self, i);
    }

    /// `GenericParam::Type`, syn's `TypeParam`.
    #[cfg(feature = "generics")]
    fn visit_type_param(&mut self, i: &'ast GenericParam) {
        visit_type_param(self, i);
    }

    /// `GenericParam::Lifetime`, syn's `LifetimeParam`.
    #[cfg(feature = "generics")]
    fn visit_lifetime_param(&mut self, i: &'ast GenericParam) {
        visit_lifetime_param(self, i);
    }

    /// `GenericParam::Const`, syn's `ConstParam`.
    #[cfg(feature = "generics")]
    fn visit_const_param(&mut self, i: &'ast GenericParam) {
        visit_const_param(self, i);
    }

    /// The `where` clause.
    #[cfg(feature = "generics")]
    fn visit_where_clause(&mut self, i: &'ast WhereClause) {
        visit_where_clause(self, i);
    }

    /// One `T: Bound` predicate.
    #[cfg(feature = "generics")]
    fn visit_where_predicate(&mut self, i: &'ast WherePredicate) {
        visit_where_predicate(self, i);
    }

    /// A `for<...>` binder, syn's `BoundLifetimes`.
    #[cfg(feature = "types")]
    fn visit_bound_lifetimes(&mut self, i: &'ast [ForLifetime]) {
        visit_bound_lifetimes(self, i);
    }

    /// One bound after `:`, `?` and `for<...>` included.
    #[cfg(feature = "generics")]
    fn visit_bound(&mut self, i: &'ast Bound) {
        visit_bound(self, i);
    }

    // ---- attributes and meta ----

    /// One `#[...]` attribute.
    fn visit_attribute(&mut self, i: &'ast Attribute) {
        visit_attribute(self, i);
    }

    /// One entry of an attribute, syn's `Meta`.
    fn visit_meta(&mut self, i: &'ast MetaItem) {
        visit_meta(self, i);
    }

    /// A `name(...)` entry, syn's `MetaList`.  Its contents are raw tokens.
    fn visit_meta_list(&mut self, i: &'ast MetaItem) {
        visit_meta_list(self, i);
    }

    /// A bare `name` entry, syn's `MetaPath`.
    fn visit_meta_path(&mut self, i: &'ast AttrPath) {
        visit_meta_path(self, i);
    }

    /// A `name = value` entry, syn's `MetaNameValue`.
    fn visit_meta_name_value(&mut self, i: &'ast MetaItem) {
        visit_meta_name_value(self, i);
    }

    // ---- derive input ----

    /// The item a derive was applied to.
    #[cfg(feature = "derive")]
    fn visit_derive_input(&mut self, i: &'ast DeriveInput) {
        visit_derive_input(self, i);
    }

    /// The fields or variants of a derive input.
    #[cfg(feature = "derive")]
    fn visit_data(&mut self, i: &'ast Data) {
        visit_data(self, i);
    }

    /// Named, unnamed or no fields.
    #[cfg(feature = "derive")]
    fn visit_fields(&mut self, i: &'ast Fields) {
        visit_fields(self, i);
    }

    /// One field.
    #[cfg(feature = "derive")]
    fn visit_field(&mut self, i: &'ast Field) {
        visit_field(self, i);
    }

    /// One enum variant.
    #[cfg(feature = "derive")]
    fn visit_variant(&mut self, i: &'ast Variant) {
        visit_variant(self, i);
    }

    // ---- items ----

    /// Any item, dispatching on its kind.
    #[cfg(feature = "item")]
    fn visit_item(&mut self, i: &'ast Item) {
        visit_item(self, i);
    }

    /// The kind of an item.
    #[cfg(feature = "item")]
    fn visit_item_kind(&mut self, i: &'ast ItemKind) {
        visit_item_kind(self, i);
    }

    /// A `fn` item.
    #[cfg(feature = "item")]
    fn visit_item_fn(&mut self, i: &'ast FnItem) {
        visit_item_fn(self, i);
    }

    /// A function signature: generics, arguments and return type.
    #[cfg(feature = "item")]
    fn visit_signature(&mut self, i: &'ast Signature) {
        visit_signature(self, i);
    }

    /// One argument of a signature.
    #[cfg(feature = "item")]
    fn visit_fn_arg(&mut self, i: &'ast FnArg) {
        visit_fn_arg(self, i);
    }

    /// The `...` of a C-variadic signature, with its attributes.
    #[cfg(feature = "item")]
    fn visit_variadic(&mut self, i: &'ast Variadic) {
        visit_variadic(self, i);
    }

    /// `self`, `&self`, `&'a mut self`, `self: Box<Self>`.
    #[cfg(feature = "item")]
    fn visit_receiver(&mut self, i: &'ast Receiver) {
        visit_receiver(self, i);
    }

    /// `pat: Type`, syn's `PatType`.
    #[cfg(feature = "item")]
    fn visit_pat_type(&mut self, i: &'ast TypedArg) {
        visit_pat_type(self, i);
    }

    /// The `-> T`, syn's `ReturnType`.
    #[cfg(feature = "item")]
    fn visit_return_type(&mut self, i: Option<&'ast Type>) {
        visit_return_type(self, i);
    }

    /// An `impl` block, syn's `ItemImpl`.
    #[cfg(feature = "item")]
    fn visit_item_impl(&mut self, i: &'ast ImplItem) {
        visit_item_impl(self, i);
    }

    /// One associated item of an `impl`, syn's `ImplItem`.
    #[cfg(feature = "item")]
    fn visit_impl_item(&mut self, i: &'ast Item) {
        visit_impl_item(self, i);
    }

    /// An associated `fn` of an `impl`, syn's `ImplItemFn`.
    #[cfg(feature = "item")]
    fn visit_impl_item_fn(&mut self, i: &'ast FnItem) {
        visit_impl_item_fn(self, i);
    }

    /// A `trait` block, syn's `ItemTrait`.
    #[cfg(feature = "item")]
    fn visit_item_trait(&mut self, i: &'ast TraitItem) {
        visit_item_trait(self, i);
    }

    /// One associated item of a `trait`, syn's `TraitItem`.
    #[cfg(feature = "item")]
    fn visit_trait_item(&mut self, i: &'ast Item) {
        visit_trait_item(self, i);
    }

    /// `trait A = B;`.
    #[cfg(feature = "item")]
    fn visit_trait_alias(&mut self, i: &'ast TraitAlias) {
        visit_trait_alias(self, i);
    }

    /// A `mod` item.
    #[cfg(feature = "item")]
    fn visit_mod_item(&mut self, i: &'ast ModItem) {
        visit_mod_item(self, i);
    }

    /// A `use` tree.
    #[cfg(feature = "item")]
    fn visit_use_tree(&mut self, i: &'ast UseTree) {
        visit_use_tree(self, i);
    }

    /// An `extern crate` item.
    #[cfg(feature = "item")]
    fn visit_extern_crate(&mut self, i: &'ast ExternCrate) {
        visit_extern_crate(self, i);
    }

    /// An `extern "C" { ... }` block.
    #[cfg(feature = "item")]
    fn visit_foreign_mod(&mut self, i: &'ast ForeignMod) {
        visit_foreign_mod(self, i);
    }

    /// One item of an `extern` block.
    #[cfg(feature = "item")]
    fn visit_foreign_item(&mut self, i: &'ast ForeignItem) {
        visit_foreign_item(self, i);
    }

    /// A `type` item or associated type.
    #[cfg(feature = "item")]
    fn visit_type_item(&mut self, i: &'ast TypeItem) {
        visit_type_item(self, i);
    }

    /// A `const` item or associated const.
    #[cfg(feature = "item")]
    fn visit_const_item(&mut self, i: &'ast ConstItem) {
        visit_const_item(self, i);
    }

    /// A `static` item.
    #[cfg(feature = "item")]
    fn visit_static_item(&mut self, i: &'ast StaticItem) {
        visit_static_item(self, i);
    }

    /// A `macro_rules!` or macro invocation item.
    #[cfg(feature = "item")]
    fn visit_macro_item(&mut self, i: &'ast MacroItem) {
        visit_macro_item(self, i);
    }

    /// A `macro` item (nightly `decl_macro`).
    #[cfg(feature = "item")]
    fn visit_macro2_item(&mut self, i: &'ast Macro2Item) {
        visit_macro2_item(self, i);
    }

    // ---- expressions ----

    /// An expression, dispatching on its variant.
    #[cfg(feature = "expr")]
    fn visit_expr(&mut self, i: &'ast Expr) {
        visit_expr(self, i);
    }

    /// A braced block.
    #[cfg(feature = "expr")]
    fn visit_block(&mut self, i: &'ast Block) {
        visit_block(self, i);
    }

    /// One statement.
    #[cfg(feature = "expr")]
    fn visit_stmt(&mut self, i: &'ast Stmt) {
        visit_stmt(self, i);
    }

    /// The body of a statement.
    #[cfg(feature = "expr")]
    fn visit_stmt_kind(&mut self, i: &'ast StmtKind) {
        visit_stmt_kind(self, i);
    }

    /// An `if` / `while` condition.
    #[cfg(feature = "expr")]
    fn visit_cond(&mut self, i: &'ast Cond) {
        visit_cond(self, i);
    }

    /// One arm of a `match`.
    #[cfg(feature = "expr")]
    fn visit_match_arm(&mut self, i: &'ast MatchArm) {
        visit_match_arm(self, i);
    }

    /// One `name: value` of a struct expression.
    #[cfg(feature = "expr")]
    fn visit_struct_field(&mut self, i: &'ast StructField) {
        visit_struct_field(self, i);
    }

    /// One parameter of a closure.
    #[cfg(feature = "expr")]
    fn visit_closure_param(&mut self, i: &'ast ClosureParam) {
        visit_closure_param(self, i);
    }

    /// A field name, `foo` or `0`.
    #[cfg(feature = "expr")]
    fn visit_member(&mut self, i: &'ast Member) {
        visit_member(self, i);
    }

    /// A loop or block label.
    #[cfg(feature = "expr")]
    fn visit_label(&mut self, i: &'ast Label) {
        visit_label(self, i);
    }

    // ---- patterns ----

    /// A pattern, dispatching on its kind.
    #[cfg(feature = "pat")]
    fn visit_pat(&mut self, i: &'ast Pat) {
        visit_pat(self, i);
    }

    /// An identifier pattern, with its `@` subpattern.
    #[cfg(feature = "pat")]
    fn visit_pat_ident(&mut self, i: &'ast PatBinding) {
        visit_pat_ident(self, i);
    }

    /// A `&` / `&&` pattern.
    #[cfg(feature = "pat")]
    fn visit_ref_pat(&mut self, i: &'ast RefPat) {
        visit_ref_pat(self, i);
    }

    /// `Foo { a, b: c, .. }`.
    #[cfg(feature = "pat")]
    fn visit_pat_struct(&mut self, i: &'ast StructPat) {
        visit_pat_struct(self, i);
    }

    /// One field of a struct pattern.
    #[cfg(feature = "pat")]
    fn visit_field_pat(&mut self, i: &'ast FieldPat) {
        visit_field_pat(self, i);
    }

    /// `Foo(a, b)`.
    #[cfg(feature = "pat")]
    fn visit_pat_tuple_struct(&mut self, i: &'ast TupleStructPat) {
        visit_pat_tuple_struct(self, i);
    }

    /// `a..=b`.
    #[cfg(feature = "pat")]
    fn visit_pat_range(&mut self, i: &'ast RangePat) {
        visit_pat_range(self, i);
    }

    /// `path!(...)`.
    #[cfg(feature = "pat")]
    fn visit_pat_macro(&mut self, i: &'ast MacroPat) {
        visit_pat_macro(self, i);
    }

    /// A `pat: Type` pattern, syn's `PatType`.
    #[cfg(feature = "pat")]
    fn visit_type_pat(&mut self, i: &'ast TypePat) {
        visit_type_pat(self, i);
    }

    /// A pattern with its `if` guard.
    #[cfg(feature = "pat")]
    fn visit_pat_with_guard(&mut self, i: &'ast PatWithGuard) {
        visit_pat_with_guard(self, i);
    }

    /// The `if <expr>` of a guarded pattern.  The expression is raw tokens.
    #[cfg(feature = "pat")]
    fn visit_guard(&mut self, i: &'ast Guard) {
        visit_guard(self, i);
    }
}

/// The default body of [`Visit::visit_ident`].
pub fn visit_ident<'ast, V: Visit<'ast> + ?Sized>(_v: &mut V, _i: &'ast Ident) {}

/// The default body of [`Visit::visit_lifetime`].
pub fn visit_lifetime<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Ident) {
    v.visit_ident(i);
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type`].
pub fn visit_type<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    match i {
        Type::Path(p) => v.visit_type_path(p),
        Type::Ref { .. } => v.visit_type_reference(i),
        Type::Ptr { .. } => v.visit_type_ptr(i),
        Type::Tuple { elems, .. } => v.visit_type_tuple(elems),
        Type::Array { .. } => v.visit_type_array(i),
        Type::Slice(_) => v.visit_type_slice(i),
        Type::Macro { .. } => v.visit_type_macro(i),
        Type::BareFn { .. } => v.visit_type_fn_ptr(i),
        Type::TraitFn { .. } => v.visit_parenthesized_generic_arguments(i),
        Type::Forall { .. } => v.visit_type_forall(i),
        Type::Lifetime(l) => v.visit_lifetime(l),
        Type::Maybe(_) => v.visit_type_maybe(i),
        Type::TraitObject { .. } => v.visit_type_trait_object(i),
        Type::ImplTrait(_) => v.visit_type_impl_trait(i),
        Type::PreciseCapture(_) => v.visit_type_precise_capture(i),
        Type::Paren(_) => v.visit_type_paren(i),
        Type::Group { .. } => v.visit_type_group(i),
        Type::SelfType(ident) => v.visit_ident(ident),
        Type::Never(_) | Type::Infer(_) | Type::Opaque(_) => {}
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_path`].
pub fn visit_type_path<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Path) {
    v.visit_path(i);
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_reference`].
pub fn visit_type_reference<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    let Type::Ref {
        lifetime, inner, ..
    } = i
    else {
        return;
    };
    if let Some(l) = lifetime {
        v.visit_lifetime(l);
    }
    v.visit_type(inner);
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_ptr`].
pub fn visit_type_ptr<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Ptr { inner, .. } = i {
        v.visit_type(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_tuple`].
pub fn visit_type_tuple<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast [Type]) {
    for ty in i {
        v.visit_type(ty);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_array`].
pub fn visit_type_array<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Array { elem, .. } = i {
        v.visit_type(elem);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_slice`].
pub fn visit_type_slice<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Slice(inner) = i {
        v.visit_type(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_macro`].
pub fn visit_type_macro<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Macro { path, .. } = i {
        v.visit_path(path);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_fn_ptr`].
pub fn visit_type_fn_ptr<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    let Type::BareFn { inputs, output, .. } = i else {
        return;
    };
    for arg in inputs {
        v.visit_bare_fn_arg(arg);
    }
    if let Some(out) = output {
        v.visit_type(out);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_bare_fn_arg`].
pub fn visit_bare_fn_arg<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast BareFnArg) {
    if let Some(name) = &i.name {
        v.visit_ident(name);
    }
    v.visit_type(&i.ty);
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_parenthesized_generic_arguments`].
pub fn visit_parenthesized_generic_arguments<'ast, V: Visit<'ast> + ?Sized>(
    v: &mut V,
    i: &'ast Type,
) {
    let Type::TraitFn {
        path,
        inputs,
        output,
    } = i
    else {
        return;
    };
    v.visit_path(path);
    for ty in inputs {
        v.visit_type(ty);
    }
    if let Some(out) = output {
        v.visit_type(out);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_forall`].
pub fn visit_type_forall<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Forall { lifetimes, inner } = i {
        v.visit_bound_lifetimes(lifetimes);
        v.visit_type(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_maybe`].
pub fn visit_type_maybe<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Maybe(inner) = i {
        v.visit_type(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_trait_object`].
pub fn visit_type_trait_object<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::TraitObject { bounds, .. } = i {
        for bound in bounds {
            v.visit_type(bound);
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_impl_trait`].
pub fn visit_type_impl_trait<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::ImplTrait(bounds) = i {
        for bound in bounds {
            v.visit_type(bound);
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_precise_capture`].
pub fn visit_type_precise_capture<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::PreciseCapture(args) = i {
        for arg in args {
            v.visit_generic_argument(arg);
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_paren`].
pub fn visit_type_paren<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Paren(inner) = i {
        v.visit_type(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_type_group`].
pub fn visit_type_group<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Type) {
    if let Type::Group { elem, .. } = i {
        v.visit_type(elem);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_path`].
pub fn visit_path<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Path) {
    if let Some(q) = &i.qself {
        v.visit_qself(q);
    }
    for segment in &i.segments {
        v.visit_path_segment(segment);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_qself`].
pub fn visit_qself<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast QSelf) {
    v.visit_type(&i.ty);
    if let Some(trait_) = &i.trait_ {
        v.visit_path(trait_);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_path_segment`].
pub fn visit_path_segment<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast PathSegment) {
    v.visit_ident(&i.ident);
    v.visit_path_arguments(&i.args);
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_path_arguments`].
pub fn visit_path_arguments<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast GenericArgs) {
    for arg in &i.args {
        v.visit_generic_argument(arg);
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_generic_argument`].
pub fn visit_generic_argument<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast GenericArg) {
    match i {
        GenericArg::Lifetime(l) => v.visit_lifetime(l),
        GenericArg::Type(ty) => v.visit_type(ty),
        GenericArg::Const(c) => v.visit_const_arg(c),
        GenericArg::Binding(b) => v.visit_binding(b),
        GenericArg::Bound(b) => v.visit_assoc_bound(b),
        GenericArg::Infer(_) => {}
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_const_arg`].
pub fn visit_const_arg<'ast, V: Visit<'ast> + ?Sized>(_v: &mut V, _i: &'ast ConstArg) {}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_binding`].
pub fn visit_binding<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Binding) {
    v.visit_ident(&i.ident);
    v.visit_path_arguments(&i.args);
    v.visit_type(&i.value);
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_assoc_bound`].
pub fn visit_assoc_bound<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast AssocBound) {
    v.visit_ident(&i.ident);
    v.visit_path_arguments(&i.args);
    for bound in &i.bounds {
        v.visit_type(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_generics`].
pub fn visit_generics<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Generics) {
    for param in &i.params {
        v.visit_generic_param(param);
    }
    if let Some(where_clause) = &i.where_clause {
        v.visit_where_clause(where_clause);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_generic_param`].
pub fn visit_generic_param<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast GenericParam) {
    match i {
        GenericParam::Lifetime { .. } => v.visit_lifetime_param(i),
        GenericParam::Type { .. } => v.visit_type_param(i),
        GenericParam::Const { .. } => v.visit_const_param(i),
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_type_param`].
pub fn visit_type_param<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast GenericParam) {
    let GenericParam::Type {
        attrs,
        ident,
        bounds,
        ..
    } = i
    else {
        return;
    };
    for attr in attrs {
        v.visit_attribute(attr);
    }
    v.visit_ident(ident);
    for bound in bounds {
        v.visit_bound(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_lifetime_param`].
pub fn visit_lifetime_param<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast GenericParam) {
    let GenericParam::Lifetime {
        attrs,
        ident,
        bounds,
    } = i
    else {
        return;
    };
    for attr in attrs {
        v.visit_attribute(attr);
    }
    v.visit_lifetime(ident);
    for bound in bounds {
        v.visit_bound(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_const_param`].
pub fn visit_const_param<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast GenericParam) {
    let GenericParam::Const {
        attrs, ident, ty, ..
    } = i
    else {
        return;
    };
    for attr in attrs {
        v.visit_attribute(attr);
    }
    v.visit_ident(ident);
    v.visit_type(ty);
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_where_clause`].
pub fn visit_where_clause<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast WhereClause) {
    for predicate in &i.predicates {
        v.visit_where_predicate(predicate);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_where_predicate`].
pub fn visit_where_predicate<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast WherePredicate) {
    v.visit_type(&i.bounded);
    for bound in &i.bounds {
        v.visit_bound(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Visit::visit_bound`].
pub fn visit_bound<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Bound) {
    match i {
        Bound::Lifetime(ident) => v.visit_lifetime(ident),
        Bound::Trait(ty) => v.visit_type(ty),
        Bound::Maybe { bound, .. } => v.visit_bound(bound),
        Bound::For {
            lifetimes, bounds, ..
        } => {
            v.visit_bound_lifetimes(lifetimes);
            for bound in bounds {
                v.visit_bound(bound);
            }
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`Visit::visit_bound_lifetimes`].
pub fn visit_bound_lifetimes<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast [ForLifetime]) {
    for lifetime in i {
        for attr in &lifetime.attrs {
            v.visit_attribute(attr);
        }
        v.visit_lifetime(&lifetime.ident);
        for bound in &lifetime.bounds {
            v.visit_lifetime(bound);
        }
    }
}

/// The default body of [`Visit::visit_attribute`].
pub fn visit_attribute<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Attribute) {
    for meta in i.meta() {
        v.visit_meta(meta);
    }
}

/// The default body of [`Visit::visit_meta`].
pub fn visit_meta<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast MetaItem) {
    match &i.kind {
        crate::attrs::MetaKind::Flag | crate::attrs::MetaKind::Opaque(_) => {
            v.visit_meta_path(&i.path)
        }
        crate::attrs::MetaKind::Value(_) => v.visit_meta_name_value(i),
        crate::attrs::MetaKind::List(_) => v.visit_meta_list(i),
    }
}

/// The default body of [`Visit::visit_meta_list`].
pub fn visit_meta_list<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast MetaItem) {
    v.visit_meta_path(&i.path);
}

/// The default body of [`Visit::visit_meta_path`].
pub fn visit_meta_path<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast AttrPath) {
    for segment in &i.segments {
        v.visit_ident(segment);
    }
}

/// The default body of [`Visit::visit_meta_name_value`].
pub fn visit_meta_name_value<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast MetaItem) {
    v.visit_meta_path(&i.path);
}

#[cfg(feature = "derive")]
/// The default body of [`Visit::visit_derive_input`].
pub fn visit_derive_input<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast DeriveInput) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    v.visit_ident(&i.ident);
    v.visit_generics(&i.generics);
    v.visit_data(&i.data);
}

#[cfg(feature = "derive")]
/// The default body of [`Visit::visit_data`].
pub fn visit_data<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Data) {
    match i {
        Data::Struct(fields) | Data::Union(fields) => v.visit_fields(fields),
        Data::Enum(variants) => {
            for variant in variants {
                v.visit_variant(variant);
            }
        }
    }
}

#[cfg(feature = "derive")]
/// The default body of [`Visit::visit_fields`].
pub fn visit_fields<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Fields) {
    for field in i.iter() {
        v.visit_field(field);
    }
}

#[cfg(feature = "derive")]
/// The default body of [`Visit::visit_field`].
pub fn visit_field<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Field) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    if let Some(ident) = &i.ident {
        v.visit_ident(ident);
    }
    v.visit_type(&i.ty);
}

#[cfg(feature = "derive")]
/// The default body of [`Visit::visit_variant`].
pub fn visit_variant<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Variant) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    v.visit_ident(&i.ident);
    v.visit_fields(&i.fields);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_item`].
pub fn visit_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Item) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    v.visit_item_kind(&i.kind);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_item_kind`].
pub fn visit_item_kind<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ItemKind) {
    match i {
        ItemKind::Use(tree) => v.visit_use_tree(tree),
        ItemKind::Mod(m) => v.visit_mod_item(m),
        ItemKind::ExternCrate(e) => v.visit_extern_crate(e),
        ItemKind::ForeignMod(f) => v.visit_foreign_mod(f),
        ItemKind::Fn(f) => v.visit_item_fn(f),
        ItemKind::Trait(t) => v.visit_item_trait(t),
        ItemKind::TraitAlias(t) => v.visit_trait_alias(t),
        ItemKind::Impl(block) => v.visit_item_impl(block),
        ItemKind::Type(t) => v.visit_type_item(t),
        ItemKind::Const(c) => v.visit_const_item(c),
        ItemKind::Static(s) => v.visit_static_item(s),
        ItemKind::Macro(m) => v.visit_macro_item(m),
        ItemKind::Macro2(m) => v.visit_macro2_item(m),
        ItemKind::Derive(d) => v.visit_derive_input(d),
        ItemKind::Verbatim(_) => {}
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_item_fn`].
pub fn visit_item_fn<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast FnItem) {
    v.visit_signature(&i.sig);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_signature`].
pub fn visit_signature<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Signature) {
    v.visit_ident(&i.ident);
    v.visit_generics(&i.generics);
    for arg in &i.inputs {
        v.visit_fn_arg(arg);
    }
    if let Some(variadic) = &i.variadic {
        v.visit_variadic(variadic);
    }
    v.visit_return_type(i.output.as_ref());
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_fn_arg`].
pub fn visit_fn_arg<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast FnArg) {
    match i {
        FnArg::Receiver(receiver) => v.visit_receiver(receiver),
        FnArg::Typed(arg) => v.visit_pat_type(arg),
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_variadic`].
pub fn visit_variadic<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Variadic) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_receiver`].
pub fn visit_receiver<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Receiver) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    if let Some((_, Some(lifetime))) = &i.reference {
        v.visit_lifetime(lifetime);
    }
    if let Some(ty) = &i.ty {
        v.visit_type(ty);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_pat_type`].
pub fn visit_pat_type<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast TypedArg) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    v.visit_pat(&i.pat);
    v.visit_type(&i.ty);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_return_type`].
pub fn visit_return_type<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: Option<&'ast Type>) {
    if let Some(ty) = i {
        v.visit_type(ty);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_item_impl`].
pub fn visit_item_impl<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ImplItem) {
    v.visit_generics(&i.generics);
    if let Some(trait_) = &i.trait_ {
        v.visit_type(trait_);
    }
    v.visit_type(&i.self_ty);
    for item in &i.items {
        v.visit_impl_item(item);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_impl_item`].
pub fn visit_impl_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Item) {
    if let ItemKind::Fn(f) = &i.kind {
        for attr in &i.attrs {
            v.visit_attribute(attr);
        }
        v.visit_impl_item_fn(f);
    } else {
        v.visit_item(i);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_impl_item_fn`].
pub fn visit_impl_item_fn<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast FnItem) {
    v.visit_signature(&i.sig);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_item_trait`].
pub fn visit_item_trait<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast TraitItem) {
    v.visit_ident(&i.ident);
    v.visit_generics(&i.generics);
    for supertrait in &i.supertraits {
        v.visit_type(supertrait);
    }
    for item in &i.items {
        v.visit_trait_item(item);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_trait_item`].
pub fn visit_trait_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Item) {
    v.visit_item(i);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_trait_alias`].
pub fn visit_trait_alias<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast TraitAlias) {
    v.visit_ident(&i.ident);
    v.visit_generics(&i.generics);
    for bound in &i.bounds {
        v.visit_type(bound);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_mod_item`].
pub fn visit_mod_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ModItem) {
    v.visit_ident(&i.ident);
    if let crate::item::ModContent::Inline(items) = &i.content {
        for item in items {
            v.visit_item(item);
        }
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_use_tree`].
pub fn visit_use_tree<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast UseTree) {
    use crate::item::UseKind;
    match &i.kind {
        UseKind::Path(path) | UseKind::Glob(path) => {
            for segment in &path.segments {
                v.visit_ident(segment);
            }
        }
        UseKind::Rename { path, alias } => {
            for segment in &path.segments {
                v.visit_ident(segment);
            }
            v.visit_ident(alias);
        }
        UseKind::SelfAlias { path, alias } => {
            for segment in &path.segments {
                v.visit_ident(segment);
            }
            if let Some(alias) = alias {
                v.visit_ident(alias);
            }
        }
        UseKind::Group { path, trees } => {
            for segment in &path.segments {
                v.visit_ident(segment);
            }
            for tree in trees {
                v.visit_use_tree(tree);
            }
        }
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_extern_crate`].
pub fn visit_extern_crate<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ExternCrate) {
    v.visit_ident(&i.ident);
    if let Some(rename) = &i.rename {
        v.visit_ident(rename);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_foreign_mod`].
pub fn visit_foreign_mod<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ForeignMod) {
    for item in &i.items {
        v.visit_foreign_item(item);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_foreign_item`].
pub fn visit_foreign_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ForeignItem) {
    use crate::item::ForeignItemKind;
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    match &i.kind {
        ForeignItemKind::Fn(f) => v.visit_item_fn(f),
        ForeignItemKind::Static(s) => v.visit_static_item(s),
        ForeignItemKind::Type(t) => v.visit_type_item(t),
        ForeignItemKind::Macro(m) => v.visit_macro_item(m),
        ForeignItemKind::Verbatim(_) => {}
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_type_item`].
pub fn visit_type_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast TypeItem) {
    v.visit_ident(&i.ident);
    v.visit_generics(&i.generics);
    for bound in &i.bounds {
        v.visit_type(bound);
    }
    if let Some(ty) = &i.ty {
        v.visit_type(ty);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_const_item`].
pub fn visit_const_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ConstItem) {
    v.visit_ident(&i.ident);
    v.visit_type(&i.ty);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_static_item`].
pub fn visit_static_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast StaticItem) {
    v.visit_ident(&i.ident);
    v.visit_type(&i.ty);
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_macro_item`].
pub fn visit_macro_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast MacroItem) {
    v.visit_path(&i.path);
    if let Some(ident) = &i.ident {
        v.visit_ident(ident);
    }
}

#[cfg(feature = "item")]
/// The default body of [`Visit::visit_macro2_item`].
pub fn visit_macro2_item<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Macro2Item) {
    v.visit_ident(&i.ident);
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_expr`].
pub fn visit_expr<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Expr) {
    match i {
        Expr::Lit(_) | Expr::Infer { .. } => {}
        Expr::Path(path) => v.visit_path(path),
        Expr::Macro { path, .. } => v.visit_path(path),
        Expr::Unary { expr, .. }
        | Expr::Try { expr, .. }
        | Expr::Await { expr, .. }
        | Expr::Borrow { expr, .. }
        | Expr::RawAddr { expr, .. }
        | Expr::Paren { expr, .. }
        | Expr::Group { expr, .. }
        | Expr::TryBlock { expr, .. }
        | Expr::Unsafe { expr, .. }
        | Expr::Async { expr, .. } => v.visit_expr(expr),
        Expr::Labeled { label, expr } => {
            v.visit_label(label);
            v.visit_expr(expr);
        }
        Expr::Binary { left, right, .. } | Expr::Assign { left, right, .. } => {
            v.visit_expr(left);
            v.visit_expr(right);
        }
        Expr::Cast { expr, ty, .. } => {
            v.visit_expr(expr);
            v.visit_type(ty);
        }
        Expr::Range { start, end, .. } => {
            if let Some(start) = start {
                v.visit_expr(start);
            }
            if let Some(end) = end {
                v.visit_expr(end);
            }
        }
        Expr::Call { func, args, .. } => {
            v.visit_expr(func);
            for arg in args {
                v.visit_expr(arg);
            }
        }
        Expr::MethodCall {
            recv,
            method,
            turbofish,
            args,
            ..
        } => {
            v.visit_expr(recv);
            v.visit_ident(method);
            v.visit_path_arguments(turbofish);
            for arg in args {
                v.visit_expr(arg);
            }
        }
        Expr::Field { base, member, .. } => {
            v.visit_expr(base);
            v.visit_member(member);
        }
        Expr::Index { base, index, .. } => {
            v.visit_expr(base);
            v.visit_expr(index);
        }
        Expr::Tuple { elems, .. } | Expr::Array { elems, .. } => {
            for elem in elems {
                v.visit_expr(elem);
            }
        }
        Expr::Repeat { elem, len, .. } => {
            v.visit_expr(elem);
            v.visit_expr(len);
        }
        Expr::Struct {
            path, fields, rest, ..
        } => {
            v.visit_path(path);
            for field in fields {
                v.visit_struct_field(field);
            }
            if let Some(rest) = rest {
                v.visit_expr(rest);
            }
        }
        Expr::Block(block) => v.visit_block(block),
        Expr::Closure {
            binder,
            params,
            output,
            body,
            ..
        } => {
            if let Some(binder) = binder {
                v.visit_bound_lifetimes(binder);
            }
            for param in params {
                v.visit_closure_param(param);
            }
            if let Some(output) = output {
                v.visit_type(output);
            }
            v.visit_expr(body);
        }
        Expr::If {
            cond, then, else_, ..
        } => {
            v.visit_cond(cond);
            v.visit_block(then);
            if let Some(else_) = else_ {
                v.visit_expr(else_);
            }
        }
        Expr::Match { expr, arms, .. } => {
            v.visit_expr(expr);
            for arm in arms {
                v.visit_match_arm(arm);
            }
        }
        Expr::Loop { label, body, .. } => {
            if let Some(label) = label {
                v.visit_label(label);
            }
            v.visit_block(body);
        }
        Expr::While {
            label, cond, body, ..
        } => {
            if let Some(label) = label {
                v.visit_label(label);
            }
            v.visit_cond(cond);
            v.visit_block(body);
        }
        Expr::For {
            label, expr, body, ..
        } => {
            if let Some(label) = label {
                v.visit_label(label);
            }
            v.visit_expr(expr);
            v.visit_block(body);
        }
        Expr::Return { expr, .. } => {
            if let Some(expr) = expr {
                v.visit_expr(expr);
            }
        }
        Expr::Become { expr, .. } => v.visit_expr(expr),
        Expr::Break { label, expr, .. } => {
            if let Some(label) = label {
                v.visit_ident(label);
            }
            if let Some(expr) = expr {
                v.visit_expr(expr);
            }
        }
        Expr::Continue { label, .. } => {
            if let Some(label) = label {
                v.visit_ident(label);
            }
        }
        Expr::Yield { expr, .. } => {
            if let Some(expr) = expr {
                v.visit_expr(expr);
            }
        }
        Expr::ConstBlock { block, .. } => v.visit_block(block),
        Expr::Attributed { attrs, expr } => {
            for attr in attrs {
                v.visit_attribute(attr);
            }
            v.visit_expr(expr);
        }
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_block`].
pub fn visit_block<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Block) {
    for stmt in &i.stmts {
        v.visit_stmt(stmt);
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_stmt`].
pub fn visit_stmt<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Stmt) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    v.visit_stmt_kind(&i.kind);
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_stmt_kind`].
pub fn visit_stmt_kind<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast StmtKind) {
    match i {
        StmtKind::Expr(expr) => v.visit_expr(expr),
        StmtKind::Let {
            ty: Some((_, ty)),
            expr,
            else_,
            ..
        } => {
            v.visit_type(ty);
            if let Some(expr) = expr {
                v.visit_expr(expr);
            }
            if let Some(else_) = else_ {
                v.visit_block(else_);
            }
        }
        StmtKind::Let { expr, else_, .. } => {
            if let Some(expr) = expr {
                v.visit_expr(expr);
            }
            if let Some(else_) = else_ {
                v.visit_block(else_);
            }
        }
        StmtKind::Item(_) | StmtKind::Empty => {}
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_cond`].
pub fn visit_cond<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Cond) {
    match i {
        Cond::Expr(expr) => v.visit_expr(expr),
        Cond::Let { expr, .. } => v.visit_expr(expr),
        Cond::Chain(conds) => {
            for cond in conds {
                v.visit_cond(cond);
            }
        }
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_match_arm`].
pub fn visit_match_arm<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast MatchArm) {
    if let Some(guard) = &i.guard {
        v.visit_cond(guard);
    }
    v.visit_expr(&i.body);
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_struct_field`].
pub fn visit_struct_field<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast StructField) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    v.visit_member(&i.member);
    v.visit_expr(&i.expr);
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_closure_param`].
pub fn visit_closure_param<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast ClosureParam) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    if let Some((_, ty)) = &i.ty {
        v.visit_type(ty);
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_member`].
pub fn visit_member<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Member) {
    if let Member::Named(ident) = i {
        v.visit_ident(ident);
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Visit::visit_label`].
pub fn visit_label<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Label) {
    v.visit_ident(&i.name);
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_pat`].
pub fn visit_pat<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast Pat) {
    match &i.kind {
        PatKind::Wildcard | PatKind::Rest | PatKind::Lit(_) | PatKind::Opaque(_) => {}
        PatKind::Ident(binding) => v.visit_pat_ident(binding),
        PatKind::Path(path) => v.visit_path(path),
        PatKind::Struct(p) => v.visit_pat_struct(p),
        PatKind::TupleStruct(p) => v.visit_pat_tuple_struct(p),
        PatKind::Tuple(pats) | PatKind::Slice(pats) | PatKind::Or { cases: pats, .. } => {
            for pat in pats {
                v.visit_pat(pat);
            }
        }
        PatKind::Grouped(pat) => v.visit_pat(pat),
        PatKind::Type(t) => v.visit_type_pat(t),
        PatKind::Ref(p) => v.visit_ref_pat(p),
        PatKind::Range(p) => v.visit_pat_range(p),
        PatKind::Macro(p) => v.visit_pat_macro(p),
    }
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_pat_ident`].
pub fn visit_pat_ident<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast PatBinding) {
    v.visit_ident(&i.ident);
    if let Some(subpat) = &i.subpat {
        v.visit_pat(subpat);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_ref_pat`].
pub fn visit_ref_pat<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast RefPat) {
    v.visit_pat(&i.pat);
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_pat_struct`].
pub fn visit_pat_struct<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast StructPat) {
    v.visit_path(&i.path);
    for field in &i.fields {
        v.visit_field_pat(field);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_field_pat`].
pub fn visit_field_pat<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast FieldPat) {
    for attr in &i.attrs {
        v.visit_attribute(attr);
    }
    match &i.kind {
        FieldPatKind::Field { member, pat, .. } => {
            v.visit_member(member);
            v.visit_pat(pat);
        }
        FieldPatKind::Shorthand(binding) => v.visit_pat_ident(binding),
    }
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_pat_tuple_struct`].
pub fn visit_pat_tuple_struct<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast TupleStructPat) {
    v.visit_path(&i.path);
    for pat in &i.fields {
        v.visit_pat(pat);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_pat_range`].
pub fn visit_pat_range<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast RangePat) {
    if let Some(start) = &i.start {
        v.visit_pat(start);
    }
    if let Some(end) = &i.end {
        v.visit_pat(end);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_pat_macro`].
pub fn visit_pat_macro<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast MacroPat) {
    v.visit_path(&i.path);
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_type_pat`].
pub fn visit_type_pat<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast TypePat) {
    v.visit_pat(&i.pat);
    v.visit_type(&i.ty);
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_pat_with_guard`].
pub fn visit_pat_with_guard<'ast, V: Visit<'ast> + ?Sized>(v: &mut V, i: &'ast PatWithGuard) {
    v.visit_pat(&i.pat);
    if let Some(guard) = &i.guard {
        v.visit_guard(guard);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`Visit::visit_guard`].
pub fn visit_guard<'ast, V: Visit<'ast> + ?Sized>(_v: &mut V, _i: &'ast Guard) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "types")]
    #[derive(Default)]
    struct BareFnArgNames(Vec<String>);

    #[cfg(feature = "types")]
    impl<'ast> Visit<'ast> for BareFnArgNames {
        fn visit_bare_fn_arg(&mut self, i: &'ast BareFnArg) {
            if let Some(name) = &i.name {
                self.0.push(name.to_string());
            }
            visit_bare_fn_arg(self, i);
        }
    }

    #[cfg(feature = "types")]
    #[test]
    fn visits_named_fn_pointer_arguments() {
        let ty = crate::ty::parse_type("fn(x: u8, y: a::B, u8)".parse().unwrap()).unwrap();
        let mut visitor = BareFnArgNames::default();
        visitor.visit_type(&ty);
        assert_eq!(visitor.0, ["x", "y"]);
    }

    #[cfg(feature = "item")]
    #[derive(Default)]
    struct Lifetimes(Vec<String>);

    #[cfg(feature = "item")]
    impl<'ast> Visit<'ast> for Lifetimes {
        fn visit_lifetime(&mut self, i: &'ast Ident) {
            self.0.push(i.to_string());
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn collects_lifetimes_in_a_signature() {
        let item = crate::item::parse_item_stream(
            "fn f<'a, T: 'static>(x: &'a T) -> &'a mut U {}"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let ItemKind::Fn(f) = &item.kind else {
            panic!("expected a function")
        };
        let mut visitor = Lifetimes::default();
        visitor.visit_signature(&f.sig);
        assert_eq!(visitor.0, ["a", "static", "a", "a"]);
    }

    #[cfg(feature = "item")]
    #[derive(Default)]
    struct TopLevel(Vec<String>);

    #[cfg(feature = "item")]
    impl<'ast> Visit<'ast> for TopLevel {
        fn visit_item(&mut self, i: &'ast Item) {
            let name = i.ident().map_or("?".to_string(), |i| i.to_string());
            self.0.push(name);
            // No call to the default: the items inside are pruned.
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn pruning_stops_nested_items() {
        let items = crate::item::parse_items(
            "mod outer { fn inner() {} } fn sibling() {}"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let mut visitor = TopLevel::default();
        for item in &items {
            visitor.visit_item(item);
        }
        assert_eq!(visitor.0, ["outer", "sibling"]);
    }

    #[cfg(feature = "item")]
    #[derive(Default)]
    struct Names(Vec<String>);

    #[cfg(feature = "item")]
    impl<'ast> Visit<'ast> for Names {
        fn visit_ident(&mut self, i: &'ast Ident) {
            self.0.push(i.to_string());
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn visits_an_extern_crate_name_and_rename() {
        let item =
            crate::item::parse_item_stream("extern crate foo as bar;".parse().unwrap()).unwrap();
        let mut visitor = Names::default();
        visitor.visit_item(&item);
        assert_eq!(visitor.0, ["foo", "bar"]);
    }

    #[cfg(feature = "item")]
    #[derive(Default)]
    struct Attributes(Vec<String>);

    #[cfg(feature = "item")]
    impl<'ast> Visit<'ast> for Attributes {
        fn visit_attribute(&mut self, i: &'ast Attribute) {
            self.0.push(i.path().to_string());
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn visits_attributes_on_impl_methods() {
        let item =
            crate::item::parse_item_stream("impl S { #[inline] fn f(&self) {} }".parse().unwrap())
                .unwrap();
        let mut visitor = Attributes::default();
        visitor.visit_item(&item);
        assert_eq!(visitor.0, ["inline"]);
    }

    #[cfg(feature = "expr")]
    #[derive(Default)]
    struct Labels(Vec<String>);

    #[cfg(feature = "expr")]
    impl<'ast> Visit<'ast> for Labels {
        fn visit_label(&mut self, i: &'ast Label) {
            self.0.push(i.name.to_string());
        }
    }

    #[cfg(feature = "expr")]
    #[test]
    fn visits_labels() {
        let expr = crate::expr::parse_expr("'a: loop { 'b: while x {} }".parse().unwrap()).unwrap();
        let mut visitor = Labels::default();
        visitor.visit_expr(&expr);
        assert_eq!(visitor.0, ["a", "b"]);
    }

    #[cfg(feature = "types")]
    #[derive(Default)]
    struct Idents(Vec<String>);

    #[cfg(feature = "types")]
    impl<'ast> Visit<'ast> for Idents {
        fn visit_ident(&mut self, i: &'ast Ident) {
            self.0.push(i.to_string());
        }
    }

    #[cfg(feature = "types")]
    #[test]
    fn visits_inside_group_nodes() {
        let tokens: Vec<TokenTree> = crate::test_support::invisible("Vec<u8>")
            .into_iter()
            .collect();
        let mut input: Input<'_> = &tokens;
        let ty = crate::ty::ty(&mut input).unwrap();
        let mut visitor = Idents::default();
        visitor.visit_type(&ty);
        assert_eq!(visitor.0, ["Vec", "u8"]);

        #[cfg(feature = "pat")]
        {
            let pat = crate::pat::parse_pattern("x: u8".parse().unwrap()).unwrap();
            let mut visitor = Idents::default();
            visitor.visit_pat(&pat);
            assert_eq!(visitor.0, ["x", "u8"]);
        }
    }
}
