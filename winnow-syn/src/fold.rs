//! Feature `visit`: consuming transformation of the AST, like syn's `Fold`.
//!
//! Every node the fold reaches has a `fold_*` method that takes it by value
//! and returns the rebuilt node.  Override a method and do not call the default
//! to replace a subtree without walking it, which is how syn prunes a fold.
//!
//! The node mapping is the same as in `visit`: lifetimes are
//! [`Ident`]s without the `'`, `TypePath` is `Type::Path`,
//! `TypeReference` is `Type::Ref`, `TypeFnPtr` is
//! `Type::BareFn`, `BoundLifetimes` is a
//! [`ForLifetime`] list, `ReturnType` is `Option<Type>`, `ImplItemFn` is
//! `FnItem`, `ImplItem` is the
//! `Item` inside `ImplItem`, and
//! `MetaList` is a `MetaItem` with a list kind.
//!
//! Raw [`TokenStream`] fields are kept as they are, as in `visit`.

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
    ConstItem, ExternCrate, File, FnArg, FnBody, FnItem, ForeignItem, ForeignMod, ImplItem, Item,
    ItemKind, Macro2Item, MacroItem, ModContent, ModItem, Receiver, Signature, StaticItem,
    TraitAlias, TraitItem, TypeItem, TypedArg, UseKind, UsePath, UseTree, Variadic,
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
#[cfg(feature = "expr")]
use quote::ToTokens;

/// A consuming walk over the AST.  See the [module documentation](self).
pub trait Fold {
    /// See [`Visit::visit_ident`](crate::visit::Visit::visit_ident).
    fn fold_ident(&mut self, i: Ident) -> Ident {
        fold_ident(self, i)
    }

    /// See [`Visit::visit_lifetime`](crate::visit::Visit::visit_lifetime).
    fn fold_lifetime(&mut self, i: Ident) -> Ident {
        fold_lifetime(self, i)
    }

    /// See [`Visit::visit_type`](crate::visit::Visit::visit_type).
    #[cfg(feature = "types")]
    fn fold_type(&mut self, i: Type) -> Type {
        fold_type(self, i)
    }

    /// See [`Visit::visit_type_path`](crate::visit::Visit::visit_type_path).
    #[cfg(feature = "types")]
    fn fold_type_path(&mut self, i: Path) -> Path {
        fold_type_path(self, i)
    }

    /// See [`Visit::visit_type_reference`](crate::visit::Visit::visit_type_reference).
    #[cfg(feature = "types")]
    fn fold_type_reference(&mut self, i: Type) -> Type {
        fold_type_reference(self, i)
    }

    /// See [`Visit::visit_type_ptr`](crate::visit::Visit::visit_type_ptr).
    #[cfg(feature = "types")]
    fn fold_type_ptr(&mut self, i: Type) -> Type {
        fold_type_ptr(self, i)
    }

    /// See [`Visit::visit_type_tuple`](crate::visit::Visit::visit_type_tuple).
    #[cfg(feature = "types")]
    fn fold_type_tuple(&mut self, i: Vec<Type>) -> Vec<Type> {
        fold_type_tuple(self, i)
    }

    /// See [`Visit::visit_type_array`](crate::visit::Visit::visit_type_array).
    #[cfg(feature = "types")]
    fn fold_type_array(&mut self, i: Type) -> Type {
        fold_type_array(self, i)
    }

    /// See [`Visit::visit_type_slice`](crate::visit::Visit::visit_type_slice).
    #[cfg(feature = "types")]
    fn fold_type_slice(&mut self, i: Type) -> Type {
        fold_type_slice(self, i)
    }

    /// See [`Visit::visit_type_macro`](crate::visit::Visit::visit_type_macro).
    #[cfg(feature = "types")]
    fn fold_type_macro(&mut self, i: Type) -> Type {
        fold_type_macro(self, i)
    }

    /// See [`Visit::visit_type_fn_ptr`](crate::visit::Visit::visit_type_fn_ptr).
    #[cfg(feature = "types")]
    fn fold_type_fn_ptr(&mut self, i: Type) -> Type {
        fold_type_fn_ptr(self, i)
    }

    /// See [`Visit::visit_bare_fn_arg`](crate::visit::Visit::visit_bare_fn_arg).
    #[cfg(feature = "types")]
    fn fold_bare_fn_arg(&mut self, i: BareFnArg) -> BareFnArg {
        fold_bare_fn_arg(self, i)
    }

    /// See [`Visit::visit_parenthesized_generic_arguments`](crate::visit::Visit::visit_parenthesized_generic_arguments).
    #[cfg(feature = "types")]
    fn fold_parenthesized_generic_arguments(&mut self, i: Type) -> Type {
        fold_parenthesized_generic_arguments(self, i)
    }

    /// See [`Visit::visit_type_forall`](crate::visit::Visit::visit_type_forall).
    #[cfg(feature = "types")]
    fn fold_type_forall(&mut self, i: Type) -> Type {
        fold_type_forall(self, i)
    }

    /// See [`Visit::visit_type_maybe`](crate::visit::Visit::visit_type_maybe).
    #[cfg(feature = "types")]
    fn fold_type_maybe(&mut self, i: Type) -> Type {
        fold_type_maybe(self, i)
    }

    /// See [`Visit::visit_type_trait_object`](crate::visit::Visit::visit_type_trait_object).
    #[cfg(feature = "types")]
    fn fold_type_trait_object(&mut self, i: Type) -> Type {
        fold_type_trait_object(self, i)
    }

    /// See [`Visit::visit_type_impl_trait`](crate::visit::Visit::visit_type_impl_trait).
    #[cfg(feature = "types")]
    fn fold_type_impl_trait(&mut self, i: Type) -> Type {
        fold_type_impl_trait(self, i)
    }

    /// See [`Visit::visit_type_precise_capture`](crate::visit::Visit::visit_type_precise_capture).
    #[cfg(feature = "types")]
    fn fold_type_precise_capture(&mut self, i: Type) -> Type {
        fold_type_precise_capture(self, i)
    }

    /// See [`Visit::visit_type_paren`](crate::visit::Visit::visit_type_paren).
    #[cfg(feature = "types")]
    fn fold_type_paren(&mut self, i: Type) -> Type {
        fold_type_paren(self, i)
    }

    /// See [`Visit::visit_type_group`](crate::visit::Visit::visit_type_group).
    #[cfg(feature = "types")]
    fn fold_type_group(&mut self, i: Type) -> Type {
        fold_type_group(self, i)
    }

    /// See [`Visit::visit_path`](crate::visit::Visit::visit_path).
    #[cfg(feature = "types")]
    fn fold_path(&mut self, i: Path) -> Path {
        fold_path(self, i)
    }

    /// See [`Visit::visit_qself`](crate::visit::Visit::visit_qself).
    #[cfg(feature = "types")]
    fn fold_qself(&mut self, i: QSelf) -> QSelf {
        fold_qself(self, i)
    }

    /// See [`Visit::visit_path_segment`](crate::visit::Visit::visit_path_segment).
    #[cfg(feature = "types")]
    fn fold_path_segment(&mut self, i: PathSegment) -> PathSegment {
        fold_path_segment(self, i)
    }

    /// See [`Visit::visit_path_arguments`](crate::visit::Visit::visit_path_arguments).
    #[cfg(feature = "types")]
    fn fold_path_arguments(&mut self, i: GenericArgs) -> GenericArgs {
        fold_path_arguments(self, i)
    }

    /// See [`Visit::visit_generic_argument`](crate::visit::Visit::visit_generic_argument).
    #[cfg(feature = "types")]
    fn fold_generic_argument(&mut self, i: GenericArg) -> GenericArg {
        fold_generic_argument(self, i)
    }

    /// See [`Visit::visit_const_arg`](crate::visit::Visit::visit_const_arg).
    #[cfg(feature = "types")]
    fn fold_const_arg(&mut self, i: ConstArg) -> ConstArg {
        fold_const_arg(self, i)
    }

    /// See [`Visit::visit_binding`](crate::visit::Visit::visit_binding).
    #[cfg(feature = "types")]
    fn fold_binding(&mut self, i: Binding) -> Binding {
        fold_binding(self, i)
    }

    /// See [`Visit::visit_assoc_bound`](crate::visit::Visit::visit_assoc_bound).
    #[cfg(feature = "types")]
    fn fold_assoc_bound(&mut self, i: AssocBound) -> AssocBound {
        fold_assoc_bound(self, i)
    }

    /// See [`Visit::visit_generics`](crate::visit::Visit::visit_generics).
    #[cfg(feature = "generics")]
    fn fold_generics(&mut self, i: Generics) -> Generics {
        fold_generics(self, i)
    }

    /// See [`Visit::visit_generic_param`](crate::visit::Visit::visit_generic_param).
    #[cfg(feature = "generics")]
    fn fold_generic_param(&mut self, i: GenericParam) -> GenericParam {
        fold_generic_param(self, i)
    }

    /// See [`Visit::visit_type_param`](crate::visit::Visit::visit_type_param).
    #[cfg(feature = "generics")]
    fn fold_type_param(&mut self, i: GenericParam) -> GenericParam {
        fold_type_param(self, i)
    }

    /// See [`Visit::visit_lifetime_param`](crate::visit::Visit::visit_lifetime_param).
    #[cfg(feature = "generics")]
    fn fold_lifetime_param(&mut self, i: GenericParam) -> GenericParam {
        fold_lifetime_param(self, i)
    }

    /// See [`Visit::visit_const_param`](crate::visit::Visit::visit_const_param).
    #[cfg(feature = "generics")]
    fn fold_const_param(&mut self, i: GenericParam) -> GenericParam {
        fold_const_param(self, i)
    }

    /// See [`Visit::visit_where_clause`](crate::visit::Visit::visit_where_clause).
    #[cfg(feature = "generics")]
    fn fold_where_clause(&mut self, i: WhereClause) -> WhereClause {
        fold_where_clause(self, i)
    }

    /// See [`Visit::visit_where_predicate`](crate::visit::Visit::visit_where_predicate).
    #[cfg(feature = "generics")]
    fn fold_where_predicate(&mut self, i: WherePredicate) -> WherePredicate {
        fold_where_predicate(self, i)
    }

    /// See [`Visit::visit_bound_lifetimes`](crate::visit::Visit::visit_bound_lifetimes).
    #[cfg(feature = "types")]
    fn fold_bound_lifetimes(&mut self, i: Vec<ForLifetime>) -> Vec<ForLifetime> {
        fold_bound_lifetimes(self, i)
    }

    /// See [`Visit::visit_bound`](crate::visit::Visit::visit_bound).
    #[cfg(feature = "generics")]
    fn fold_bound(&mut self, i: Bound) -> Bound {
        fold_bound(self, i)
    }

    /// See [`Visit::visit_attribute`](crate::visit::Visit::visit_attribute).
    fn fold_attribute(&mut self, i: Attribute) -> Attribute {
        fold_attribute(self, i)
    }

    /// See [`Visit::visit_meta`](crate::visit::Visit::visit_meta).
    fn fold_meta(&mut self, i: MetaItem) -> MetaItem {
        fold_meta(self, i)
    }

    /// See [`Visit::visit_meta_list`](crate::visit::Visit::visit_meta_list).
    fn fold_meta_list(&mut self, i: MetaItem) -> MetaItem {
        fold_meta_list(self, i)
    }

    /// See [`Visit::visit_meta_path`](crate::visit::Visit::visit_meta_path).
    fn fold_meta_path(&mut self, i: AttrPath) -> AttrPath {
        fold_meta_path(self, i)
    }

    /// See [`Visit::visit_meta_name_value`](crate::visit::Visit::visit_meta_name_value).
    fn fold_meta_name_value(&mut self, i: MetaItem) -> MetaItem {
        fold_meta_name_value(self, i)
    }

    /// See [`Visit::visit_derive_input`](crate::visit::Visit::visit_derive_input).
    #[cfg(feature = "derive")]
    fn fold_derive_input(&mut self, i: DeriveInput) -> DeriveInput {
        fold_derive_input(self, i)
    }

    /// See [`Visit::visit_data`](crate::visit::Visit::visit_data).
    #[cfg(feature = "derive")]
    fn fold_data(&mut self, i: Data) -> Data {
        fold_data(self, i)
    }

    /// See [`Visit::visit_fields`](crate::visit::Visit::visit_fields).
    #[cfg(feature = "derive")]
    fn fold_fields(&mut self, i: Fields) -> Fields {
        fold_fields(self, i)
    }

    /// See [`Visit::visit_field`](crate::visit::Visit::visit_field).
    #[cfg(feature = "derive")]
    fn fold_field(&mut self, i: Field) -> Field {
        fold_field(self, i)
    }

    /// See [`Visit::visit_variant`](crate::visit::Visit::visit_variant).
    #[cfg(feature = "derive")]
    fn fold_variant(&mut self, i: Variant) -> Variant {
        fold_variant(self, i)
    }

    /// See [`Visit::visit_file`](crate::visit::Visit::visit_file).
    #[cfg(feature = "item")]
    fn fold_file(&mut self, i: File) -> File {
        fold_file(self, i)
    }

    /// See [`Visit::visit_item`](crate::visit::Visit::visit_item).
    #[cfg(feature = "item")]
    fn fold_item(&mut self, i: Item) -> Item {
        fold_item(self, i)
    }

    /// See [`Visit::visit_item_kind`](crate::visit::Visit::visit_item_kind).
    #[cfg(feature = "item")]
    fn fold_item_kind(&mut self, i: ItemKind) -> ItemKind {
        fold_item_kind(self, i)
    }

    /// See [`Visit::visit_item_fn`](crate::visit::Visit::visit_item_fn).
    #[cfg(feature = "item")]
    fn fold_item_fn(&mut self, i: FnItem) -> FnItem {
        fold_item_fn(self, i)
    }

    /// See [`Visit::visit_fn_body`](crate::visit::Visit::visit_fn_body).
    #[cfg(feature = "item")]
    fn fold_fn_body(&mut self, i: FnBody) -> FnBody {
        fold_fn_body(self, i)
    }

    /// See [`Visit::visit_signature`](crate::visit::Visit::visit_signature).
    #[cfg(feature = "item")]
    fn fold_signature(&mut self, i: Signature) -> Signature {
        fold_signature(self, i)
    }

    /// See [`Visit::visit_fn_arg`](crate::visit::Visit::visit_fn_arg).
    #[cfg(feature = "item")]
    fn fold_fn_arg(&mut self, i: FnArg) -> FnArg {
        fold_fn_arg(self, i)
    }

    /// See [`Visit::visit_variadic`](crate::visit::Visit::visit_variadic).
    #[cfg(feature = "item")]
    fn fold_variadic(&mut self, i: Variadic) -> Variadic {
        fold_variadic(self, i)
    }

    /// See [`Visit::visit_receiver`](crate::visit::Visit::visit_receiver).
    #[cfg(feature = "item")]
    fn fold_receiver(&mut self, i: Receiver) -> Receiver {
        fold_receiver(self, i)
    }

    /// See [`Visit::visit_pat_type`](crate::visit::Visit::visit_pat_type).
    #[cfg(feature = "item")]
    fn fold_pat_type(&mut self, i: TypedArg) -> TypedArg {
        fold_pat_type(self, i)
    }

    /// See [`Visit::visit_return_type`](crate::visit::Visit::visit_return_type).
    #[cfg(feature = "item")]
    fn fold_return_type(&mut self, i: Option<Type>) -> Option<Type> {
        fold_return_type(self, i)
    }

    /// See [`Visit::visit_item_impl`](crate::visit::Visit::visit_item_impl).
    #[cfg(feature = "item")]
    fn fold_item_impl(&mut self, i: ImplItem) -> ImplItem {
        fold_item_impl(self, i)
    }

    /// See [`Visit::visit_impl_item`](crate::visit::Visit::visit_impl_item).
    #[cfg(feature = "item")]
    fn fold_impl_item(&mut self, i: Item) -> Item {
        fold_impl_item(self, i)
    }

    /// See [`Visit::visit_impl_item_fn`](crate::visit::Visit::visit_impl_item_fn).
    #[cfg(feature = "item")]
    fn fold_impl_item_fn(&mut self, i: FnItem) -> FnItem {
        fold_impl_item_fn(self, i)
    }

    /// See [`Visit::visit_item_trait`](crate::visit::Visit::visit_item_trait).
    #[cfg(feature = "item")]
    fn fold_item_trait(&mut self, i: TraitItem) -> TraitItem {
        fold_item_trait(self, i)
    }

    /// See [`Visit::visit_trait_item`](crate::visit::Visit::visit_trait_item).
    #[cfg(feature = "item")]
    fn fold_trait_item(&mut self, i: Item) -> Item {
        fold_trait_item(self, i)
    }

    /// See [`Visit::visit_trait_alias`](crate::visit::Visit::visit_trait_alias).
    #[cfg(feature = "item")]
    fn fold_trait_alias(&mut self, i: TraitAlias) -> TraitAlias {
        fold_trait_alias(self, i)
    }

    /// See [`Visit::visit_mod_item`](crate::visit::Visit::visit_mod_item).
    #[cfg(feature = "item")]
    fn fold_mod_item(&mut self, i: ModItem) -> ModItem {
        fold_mod_item(self, i)
    }

    /// See [`Visit::visit_use_tree`](crate::visit::Visit::visit_use_tree).
    #[cfg(feature = "item")]
    fn fold_use_tree(&mut self, i: UseTree) -> UseTree {
        fold_use_tree(self, i)
    }

    /// See [`Visit::visit_extern_crate`](crate::visit::Visit::visit_extern_crate).
    #[cfg(feature = "item")]
    fn fold_extern_crate(&mut self, i: ExternCrate) -> ExternCrate {
        fold_extern_crate(self, i)
    }

    /// See [`Visit::visit_foreign_mod`](crate::visit::Visit::visit_foreign_mod).
    #[cfg(feature = "item")]
    fn fold_foreign_mod(&mut self, i: ForeignMod) -> ForeignMod {
        fold_foreign_mod(self, i)
    }

    /// See [`Visit::visit_foreign_item`](crate::visit::Visit::visit_foreign_item).
    #[cfg(feature = "item")]
    fn fold_foreign_item(&mut self, i: ForeignItem) -> ForeignItem {
        fold_foreign_item(self, i)
    }

    /// See [`Visit::visit_type_item`](crate::visit::Visit::visit_type_item).
    #[cfg(feature = "item")]
    fn fold_type_item(&mut self, i: TypeItem) -> TypeItem {
        fold_type_item(self, i)
    }

    /// See [`Visit::visit_const_item`](crate::visit::Visit::visit_const_item).
    #[cfg(feature = "item")]
    fn fold_const_item(&mut self, i: ConstItem) -> ConstItem {
        fold_const_item(self, i)
    }

    /// See [`Visit::visit_static_item`](crate::visit::Visit::visit_static_item).
    #[cfg(feature = "item")]
    fn fold_static_item(&mut self, i: StaticItem) -> StaticItem {
        fold_static_item(self, i)
    }

    /// See [`Visit::visit_macro_item`](crate::visit::Visit::visit_macro_item).
    #[cfg(feature = "item")]
    fn fold_macro_item(&mut self, i: MacroItem) -> MacroItem {
        fold_macro_item(self, i)
    }

    /// See [`Visit::visit_macro2_item`](crate::visit::Visit::visit_macro2_item).
    #[cfg(feature = "item")]
    fn fold_macro2_item(&mut self, i: Macro2Item) -> Macro2Item {
        fold_macro2_item(self, i)
    }

    /// See [`Visit::visit_expr`](crate::visit::Visit::visit_expr).
    #[cfg(feature = "expr")]
    fn fold_expr(&mut self, i: Expr) -> Expr {
        fold_expr(self, i)
    }

    /// See [`Visit::visit_block`](crate::visit::Visit::visit_block).
    #[cfg(feature = "expr")]
    fn fold_block(&mut self, i: Block) -> Block {
        fold_block(self, i)
    }

    /// See [`Visit::visit_stmt`](crate::visit::Visit::visit_stmt).
    #[cfg(feature = "expr")]
    fn fold_stmt(&mut self, i: Stmt) -> Stmt {
        fold_stmt(self, i)
    }

    /// See [`Visit::visit_stmt_kind`](crate::visit::Visit::visit_stmt_kind).
    #[cfg(feature = "expr")]
    fn fold_stmt_kind(&mut self, i: StmtKind) -> StmtKind {
        fold_stmt_kind(self, i)
    }

    /// See [`Visit::visit_cond`](crate::visit::Visit::visit_cond).
    #[cfg(feature = "expr")]
    fn fold_cond(&mut self, i: Cond) -> Cond {
        fold_cond(self, i)
    }

    /// See [`Visit::visit_match_arm`](crate::visit::Visit::visit_match_arm).
    #[cfg(feature = "expr")]
    fn fold_match_arm(&mut self, i: MatchArm) -> MatchArm {
        fold_match_arm(self, i)
    }

    /// See [`Visit::visit_struct_field`](crate::visit::Visit::visit_struct_field).
    #[cfg(feature = "expr")]
    fn fold_struct_field(&mut self, i: StructField) -> StructField {
        fold_struct_field(self, i)
    }

    /// See [`Visit::visit_closure_param`](crate::visit::Visit::visit_closure_param).
    #[cfg(feature = "expr")]
    fn fold_closure_param(&mut self, i: ClosureParam) -> ClosureParam {
        fold_closure_param(self, i)
    }

    /// See [`Visit::visit_member`](crate::visit::Visit::visit_member).
    #[cfg(feature = "expr")]
    fn fold_member(&mut self, i: Member) -> Member {
        fold_member(self, i)
    }

    /// See [`Visit::visit_label`](crate::visit::Visit::visit_label).
    #[cfg(feature = "expr")]
    fn fold_label(&mut self, i: Label) -> Label {
        fold_label(self, i)
    }

    /// See [`Visit::visit_pat`](crate::visit::Visit::visit_pat).
    #[cfg(feature = "pat")]
    fn fold_pat(&mut self, i: Pat) -> Pat {
        fold_pat(self, i)
    }

    /// See [`Visit::visit_pat_ident`](crate::visit::Visit::visit_pat_ident).
    #[cfg(feature = "pat")]
    fn fold_pat_ident(&mut self, i: PatBinding) -> PatBinding {
        fold_pat_ident(self, i)
    }

    /// See [`Visit::visit_ref_pat`](crate::visit::Visit::visit_ref_pat).
    #[cfg(feature = "pat")]
    fn fold_ref_pat(&mut self, i: RefPat) -> RefPat {
        fold_ref_pat(self, i)
    }

    /// See [`Visit::visit_pat_struct`](crate::visit::Visit::visit_pat_struct).
    #[cfg(feature = "pat")]
    fn fold_pat_struct(&mut self, i: StructPat) -> StructPat {
        fold_pat_struct(self, i)
    }

    /// See [`Visit::visit_field_pat`](crate::visit::Visit::visit_field_pat).
    #[cfg(feature = "pat")]
    fn fold_field_pat(&mut self, i: FieldPat) -> FieldPat {
        fold_field_pat(self, i)
    }

    /// See [`Visit::visit_pat_tuple_struct`](crate::visit::Visit::visit_pat_tuple_struct).
    #[cfg(feature = "pat")]
    fn fold_pat_tuple_struct(&mut self, i: TupleStructPat) -> TupleStructPat {
        fold_pat_tuple_struct(self, i)
    }

    /// See [`Visit::visit_pat_range`](crate::visit::Visit::visit_pat_range).
    #[cfg(feature = "pat")]
    fn fold_pat_range(&mut self, i: RangePat) -> RangePat {
        fold_pat_range(self, i)
    }

    /// See [`Visit::visit_pat_macro`](crate::visit::Visit::visit_pat_macro).
    #[cfg(feature = "pat")]
    fn fold_pat_macro(&mut self, i: MacroPat) -> MacroPat {
        fold_pat_macro(self, i)
    }

    /// See [`Visit::visit_type_pat`](crate::visit::Visit::visit_type_pat).
    #[cfg(feature = "pat")]
    fn fold_type_pat(&mut self, i: TypePat) -> TypePat {
        fold_type_pat(self, i)
    }

    /// See [`Visit::visit_pat_with_guard`](crate::visit::Visit::visit_pat_with_guard).
    #[cfg(feature = "pat")]
    fn fold_pat_with_guard(&mut self, i: PatWithGuard) -> PatWithGuard {
        fold_pat_with_guard(self, i)
    }

    /// See [`Visit::visit_guard`](crate::visit::Visit::visit_guard).
    #[cfg(feature = "pat")]
    fn fold_guard(&mut self, i: Guard) -> Guard {
        fold_guard(self, i)
    }
}

/// The default body of [`Fold::fold_ident`].
pub fn fold_ident<V: Fold + ?Sized>(_v: &mut V, i: Ident) -> Ident {
    i
}

/// The default body of [`Fold::fold_lifetime`].
pub fn fold_lifetime<V: Fold + ?Sized>(v: &mut V, i: Ident) -> Ident {
    v.fold_ident(i)
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type`].
pub fn fold_type<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Path(p) => Type::Path(v.fold_type_path(p)),
        t @ Type::Ref { .. } => v.fold_type_reference(t),
        t @ Type::Ptr { .. } => v.fold_type_ptr(t),
        Type::Tuple { span, elems } => Type::Tuple {
            span,
            elems: v.fold_type_tuple(elems),
        },
        t @ Type::Array { .. } => v.fold_type_array(t),
        t @ Type::Slice(_) => v.fold_type_slice(t),
        t @ Type::Macro { .. } => v.fold_type_macro(t),
        t @ Type::BareFn { .. } => v.fold_type_fn_ptr(t),
        t @ Type::TraitFn { .. } => v.fold_parenthesized_generic_arguments(t),
        t @ Type::Forall { .. } => v.fold_type_forall(t),
        Type::Lifetime(l) => Type::Lifetime(v.fold_lifetime(l)),
        t @ Type::Maybe(_) => v.fold_type_maybe(t),
        t @ Type::TraitObject { .. } => v.fold_type_trait_object(t),
        t @ Type::ImplTrait(_) => v.fold_type_impl_trait(t),
        t @ Type::PreciseCapture(_) => v.fold_type_precise_capture(t),
        t @ Type::Paren(_) => v.fold_type_paren(t),
        t @ Type::Group { .. } => v.fold_type_group(t),
        Type::SelfType(ident) => Type::SelfType(v.fold_ident(ident)),
        Type::Never(span) => Type::Never(span),
        Type::Infer(span) => Type::Infer(span),
        Type::Opaque(tokens) => Type::Opaque(tokens),
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_path`].
pub fn fold_type_path<V: Fold + ?Sized>(v: &mut V, i: Path) -> Path {
    v.fold_path(i)
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_reference`].
pub fn fold_type_reference<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Ref {
            lifetime,
            mutable,
            inner,
        } => Type::Ref {
            lifetime: lifetime.map(|l| v.fold_lifetime(l)),
            mutable,
            inner: Box::new(v.fold_type(*inner)),
        },
        other @ (Type::Path(_)
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_ptr`].
pub fn fold_type_ptr<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Ptr { mutable, inner } => Type::Ptr {
            mutable,
            inner: Box::new(v.fold_type(*inner)),
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_tuple`].
pub fn fold_type_tuple<V: Fold + ?Sized>(v: &mut V, i: Vec<Type>) -> Vec<Type> {
    i.into_iter().map(|ty| v.fold_type(ty)).collect()
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_array`].
pub fn fold_type_array<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Array { elem, len } => Type::Array {
            elem: Box::new(v.fold_type(*elem)),
            len,
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_slice`].
pub fn fold_type_slice<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Slice(inner) => Type::Slice(Box::new(v.fold_type(*inner))),
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_macro`].
pub fn fold_type_macro<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Macro {
            path,
            bang,
            delimiter,
            args,
        } => Type::Macro {
            path: v.fold_path(path),
            bang,
            delimiter,
            args,
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_fn_ptr`].
pub fn fold_type_fn_ptr<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::BareFn {
            unsafety,
            abi,
            inputs,
            variadic,
            output,
        } => Type::BareFn {
            unsafety,
            abi,
            inputs: inputs
                .into_iter()
                .map(|arg| v.fold_bare_fn_arg(arg))
                .collect(),
            variadic,
            output: output.map(|ty| Box::new(v.fold_type(*ty))),
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_bare_fn_arg`].
pub fn fold_bare_fn_arg<V: Fold + ?Sized>(v: &mut V, i: BareFnArg) -> BareFnArg {
    BareFnArg {
        name: i.name.map(|name| v.fold_ident(name)),
        colon: i.colon,
        ty: v.fold_type(i.ty),
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_parenthesized_generic_arguments`].
pub fn fold_parenthesized_generic_arguments<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::TraitFn {
            path,
            inputs,
            output,
        } => Type::TraitFn {
            path: v.fold_path(path),
            inputs: inputs.into_iter().map(|ty| v.fold_type(ty)).collect(),
            output: output.map(|ty| Box::new(v.fold_type(*ty))),
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_forall`].
pub fn fold_type_forall<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Forall { lifetimes, inner } => Type::Forall {
            lifetimes: v.fold_bound_lifetimes(lifetimes),
            inner: Box::new(v.fold_type(*inner)),
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_maybe`].
pub fn fold_type_maybe<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Maybe(inner) => Type::Maybe(Box::new(v.fold_type(*inner))),
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_trait_object`].
pub fn fold_type_trait_object<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::TraitObject { dyn_, bounds } => Type::TraitObject {
            dyn_,
            bounds: bounds.into_iter().map(|b| v.fold_type(b)).collect(),
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_impl_trait`].
pub fn fold_type_impl_trait<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::ImplTrait(bounds) => {
            Type::ImplTrait(bounds.into_iter().map(|b| v.fold_type(b)).collect())
        }
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_precise_capture`].
pub fn fold_type_precise_capture<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::PreciseCapture(args) => Type::PreciseCapture(
            args.into_iter()
                .map(|arg| v.fold_generic_argument(arg))
                .collect(),
        ),
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::Paren(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_paren`].
pub fn fold_type_paren<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Paren(inner) => Type::Paren(Box::new(v.fold_type(*inner))),
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Group { .. }
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_type_group`].
pub fn fold_type_group<V: Fold + ?Sized>(v: &mut V, i: Type) -> Type {
    match i {
        Type::Group { span, elem } => Type::Group {
            span,
            elem: Box::new(v.fold_type(*elem)),
        },
        other @ (Type::Path(_)
        | Type::Ref { .. }
        | Type::Ptr { .. }
        | Type::SelfType(_)
        | Type::Tuple { .. }
        | Type::Array { .. }
        | Type::Slice(_)
        | Type::Macro { .. }
        | Type::BareFn { .. }
        | Type::TraitFn { .. }
        | Type::Forall { .. }
        | Type::Lifetime(_)
        | Type::Maybe(_)
        | Type::TraitObject { .. }
        | Type::ImplTrait(_)
        | Type::PreciseCapture(_)
        | Type::Paren(_)
        | Type::Never(_)
        | Type::Infer(_)
        | Type::Opaque(_)) => other,
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_path`].
pub fn fold_path<V: Fold + ?Sized>(v: &mut V, mut i: Path) -> Path {
    i.qself = i.qself.map(|q| Box::new(v.fold_qself(*q)));
    i.segments = i
        .segments
        .into_iter()
        .map(|segment| v.fold_path_segment(segment))
        .collect();
    i
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_qself`].
pub fn fold_qself<V: Fold + ?Sized>(v: &mut V, mut i: QSelf) -> QSelf {
    i.ty = Box::new(v.fold_type(*i.ty));
    i.trait_ = i.trait_.map(|path| v.fold_path(path));
    i
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_path_segment`].
pub fn fold_path_segment<V: Fold + ?Sized>(v: &mut V, mut i: PathSegment) -> PathSegment {
    i.ident = v.fold_ident(i.ident);
    i.args = v.fold_path_arguments(i.args);
    i
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_path_arguments`].
pub fn fold_path_arguments<V: Fold + ?Sized>(v: &mut V, mut i: GenericArgs) -> GenericArgs {
    i.args = i
        .args
        .into_iter()
        .map(|arg| v.fold_generic_argument(arg))
        .collect();
    i
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_generic_argument`].
pub fn fold_generic_argument<V: Fold + ?Sized>(v: &mut V, i: GenericArg) -> GenericArg {
    match i {
        GenericArg::Lifetime(l) => GenericArg::Lifetime(v.fold_lifetime(l)),
        GenericArg::Type(ty) => GenericArg::Type(v.fold_type(ty)),
        GenericArg::Const(c) => GenericArg::Const(v.fold_const_arg(c)),
        GenericArg::Binding(b) => GenericArg::Binding(v.fold_binding(b)),
        GenericArg::Bound(b) => GenericArg::Bound(v.fold_assoc_bound(b)),
        GenericArg::Infer(span) => GenericArg::Infer(span),
    }
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_const_arg`].
pub fn fold_const_arg<V: Fold + ?Sized>(_v: &mut V, i: ConstArg) -> ConstArg {
    i
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_binding`].
pub fn fold_binding<V: Fold + ?Sized>(v: &mut V, mut i: Binding) -> Binding {
    i.ident = v.fold_ident(i.ident);
    i.args = v.fold_path_arguments(i.args);
    i.value = v.fold_type(i.value);
    i
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_assoc_bound`].
pub fn fold_assoc_bound<V: Fold + ?Sized>(v: &mut V, mut i: AssocBound) -> AssocBound {
    i.ident = v.fold_ident(i.ident);
    i.args = v.fold_path_arguments(i.args);
    i.bounds = i.bounds.into_iter().map(|b| v.fold_type(b)).collect();
    i
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_generics`].
pub fn fold_generics<V: Fold + ?Sized>(v: &mut V, mut i: Generics) -> Generics {
    i.params = i
        .params
        .into_iter()
        .map(|param| v.fold_generic_param(param))
        .collect();
    i.where_clause = i.where_clause.map(|clause| v.fold_where_clause(clause));
    i
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_generic_param`].
pub fn fold_generic_param<V: Fold + ?Sized>(v: &mut V, i: GenericParam) -> GenericParam {
    match i {
        p @ GenericParam::Lifetime { .. } => v.fold_lifetime_param(p),
        p @ GenericParam::Type { .. } => v.fold_type_param(p),
        p @ GenericParam::Const { .. } => v.fold_const_param(p),
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_type_param`].
pub fn fold_type_param<V: Fold + ?Sized>(v: &mut V, i: GenericParam) -> GenericParam {
    match i {
        GenericParam::Type {
            attrs,
            ident,
            bounds,
            default,
        } => GenericParam::Type {
            attrs: attrs.into_iter().map(|a| v.fold_attribute(a)).collect(),
            ident: v.fold_ident(ident),
            bounds: bounds.into_iter().map(|b| v.fold_bound(b)).collect(),
            default,
        },
        other @ (GenericParam::Lifetime { .. } | GenericParam::Const { .. }) => other,
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_lifetime_param`].
pub fn fold_lifetime_param<V: Fold + ?Sized>(v: &mut V, i: GenericParam) -> GenericParam {
    match i {
        GenericParam::Lifetime {
            attrs,
            ident,
            bounds,
        } => GenericParam::Lifetime {
            attrs: attrs.into_iter().map(|a| v.fold_attribute(a)).collect(),
            ident: v.fold_lifetime(ident),
            bounds: bounds.into_iter().map(|b| v.fold_bound(b)).collect(),
        },
        other @ (GenericParam::Type { .. } | GenericParam::Const { .. }) => other,
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_const_param`].
pub fn fold_const_param<V: Fold + ?Sized>(v: &mut V, i: GenericParam) -> GenericParam {
    match i {
        GenericParam::Const {
            attrs,
            ident,
            ty,
            default,
        } => GenericParam::Const {
            attrs: attrs.into_iter().map(|a| v.fold_attribute(a)).collect(),
            ident: v.fold_ident(ident),
            ty: v.fold_type(ty),
            default,
        },
        other @ (GenericParam::Lifetime { .. } | GenericParam::Type { .. }) => other,
    }
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_where_clause`].
pub fn fold_where_clause<V: Fold + ?Sized>(v: &mut V, mut i: WhereClause) -> WhereClause {
    i.predicates = i
        .predicates
        .into_iter()
        .map(|p| v.fold_where_predicate(p))
        .collect();
    i
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_where_predicate`].
pub fn fold_where_predicate<V: Fold + ?Sized>(v: &mut V, mut i: WherePredicate) -> WherePredicate {
    i.bounded = v.fold_type(i.bounded);
    i.bounds = i.bounds.into_iter().map(|b| v.fold_bound(b)).collect();
    i
}

#[cfg(feature = "types")]
/// The default body of [`Fold::fold_bound_lifetimes`].
pub fn fold_bound_lifetimes<V: Fold + ?Sized>(v: &mut V, i: Vec<ForLifetime>) -> Vec<ForLifetime> {
    i.into_iter()
        .map(|mut lifetime| {
            lifetime.attrs = lifetime
                .attrs
                .into_iter()
                .map(|a| v.fold_attribute(a))
                .collect();
            lifetime.ident = v.fold_lifetime(lifetime.ident);
            lifetime.bounds = lifetime
                .bounds
                .into_iter()
                .map(|b| v.fold_lifetime(b))
                .collect();
            lifetime
        })
        .collect()
}

#[cfg(feature = "generics")]
/// The default body of [`Fold::fold_bound`].
pub fn fold_bound<V: Fold + ?Sized>(v: &mut V, i: Bound) -> Bound {
    match i {
        Bound::Lifetime(ident) => Bound::Lifetime(v.fold_lifetime(ident)),
        Bound::Trait(ty) => Bound::Trait(v.fold_type(ty)),
        Bound::Maybe { question, bound } => Bound::Maybe {
            question,
            bound: Box::new(v.fold_bound(*bound)),
        },
        Bound::For {
            for_span,
            lifetimes,
            bounds,
        } => Bound::For {
            for_span,
            lifetimes: v.fold_bound_lifetimes(lifetimes),
            bounds: bounds.into_iter().map(|b| v.fold_bound(b)).collect(),
        },
    }
}

/// The default body of [`Fold::fold_attribute`].
pub fn fold_attribute<V: Fold + ?Sized>(v: &mut V, mut i: Attribute) -> Attribute {
    if i.meta().is_empty() {
        return i;
    }
    let meta = i
        .meta()
        .iter()
        .cloned()
        .map(|meta| v.fold_meta(meta))
        .collect();
    i.set_meta(meta);
    i
}

/// The default body of [`Fold::fold_meta`].
pub fn fold_meta<V: Fold + ?Sized>(v: &mut V, mut i: MetaItem) -> MetaItem {
    if matches!(
        &i.kind,
        crate::attrs::MetaKind::Flag | crate::attrs::MetaKind::Opaque(_)
    ) {
        i.path = v.fold_meta_path(i.path);
        i
    } else if matches!(&i.kind, crate::attrs::MetaKind::Value(_)) {
        v.fold_meta_name_value(i)
    } else {
        v.fold_meta_list(i)
    }
}

/// The default body of [`Fold::fold_meta_list`].
pub fn fold_meta_list<V: Fold + ?Sized>(v: &mut V, mut i: MetaItem) -> MetaItem {
    i.path = v.fold_meta_path(i.path);
    i
}

/// The default body of [`Fold::fold_meta_path`].
pub fn fold_meta_path<V: Fold + ?Sized>(v: &mut V, mut i: AttrPath) -> AttrPath {
    i.segments = i
        .segments
        .into_iter()
        .map(|segment| v.fold_ident(segment))
        .collect();
    i
}

/// The default body of [`Fold::fold_meta_name_value`].
pub fn fold_meta_name_value<V: Fold + ?Sized>(v: &mut V, mut i: MetaItem) -> MetaItem {
    i.path = v.fold_meta_path(i.path);
    i
}

#[cfg(feature = "derive")]
/// The default body of [`Fold::fold_derive_input`].
pub fn fold_derive_input<V: Fold + ?Sized>(v: &mut V, mut i: DeriveInput) -> DeriveInput {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.ident = v.fold_ident(i.ident);
    i.generics = v.fold_generics(i.generics);
    i.data = v.fold_data(i.data);
    i
}

#[cfg(feature = "derive")]
/// The default body of [`Fold::fold_data`].
pub fn fold_data<V: Fold + ?Sized>(v: &mut V, i: Data) -> Data {
    match i {
        Data::Struct(fields) => Data::Struct(v.fold_fields(fields)),
        Data::Union(fields) => Data::Union(v.fold_fields(fields)),
        Data::Enum(variants) => {
            Data::Enum(variants.into_iter().map(|x| v.fold_variant(x)).collect())
        }
    }
}

#[cfg(feature = "derive")]
/// The default body of [`Fold::fold_fields`].
pub fn fold_fields<V: Fold + ?Sized>(v: &mut V, i: Fields) -> Fields {
    match i {
        Fields::Named(fields) => Fields::Named(
            fields
                .into_iter()
                .map(|field| v.fold_field(field))
                .collect(),
        ),
        Fields::Unnamed(fields) => Fields::Unnamed(
            fields
                .into_iter()
                .map(|field| v.fold_field(field))
                .collect(),
        ),
        Fields::Unit => Fields::Unit,
    }
}

#[cfg(feature = "derive")]
/// The default body of [`Fold::fold_field`].
pub fn fold_field<V: Fold + ?Sized>(v: &mut V, mut i: Field) -> Field {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.ident = i.ident.map(|ident| v.fold_ident(ident));
    i.ty = v.fold_type(i.ty);
    i
}

#[cfg(feature = "derive")]
/// The default body of [`Fold::fold_variant`].
pub fn fold_variant<V: Fold + ?Sized>(v: &mut V, mut i: Variant) -> Variant {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.ident = v.fold_ident(i.ident);
    i.fields = v.fold_fields(i.fields);
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_file`].
pub fn fold_file<V: Fold + ?Sized>(v: &mut V, mut i: File) -> File {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.items = i.items.into_iter().map(|item| v.fold_item(item)).collect();
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_item`].
pub fn fold_item<V: Fold + ?Sized>(v: &mut V, mut i: Item) -> Item {
    // A struct, enum or union keeps its attributes in its DeriveInput too:
    // fold that copy once, then keep the item's copy for emission in step.
    if matches!(&i.kind, ItemKind::Derive(_)) {
        i.kind = v.fold_item_kind(i.kind);
        if let ItemKind::Derive(d) = &i.kind {
            i.attrs = d.attrs.clone();
        }
        return i;
    }
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.kind = v.fold_item_kind(i.kind);
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_item_kind`].
pub fn fold_item_kind<V: Fold + ?Sized>(v: &mut V, i: ItemKind) -> ItemKind {
    match i {
        ItemKind::Use(tree) => ItemKind::Use(v.fold_use_tree(tree)),
        ItemKind::Mod(module) => ItemKind::Mod(v.fold_mod_item(module)),
        ItemKind::ExternCrate(extern_crate) => {
            ItemKind::ExternCrate(v.fold_extern_crate(extern_crate))
        }
        ItemKind::ForeignMod(foreign) => ItemKind::ForeignMod(v.fold_foreign_mod(foreign)),
        ItemKind::Fn(f) => ItemKind::Fn(v.fold_item_fn(f)),
        ItemKind::Trait(t) => ItemKind::Trait(v.fold_item_trait(t)),
        ItemKind::TraitAlias(t) => ItemKind::TraitAlias(v.fold_trait_alias(t)),
        ItemKind::Impl(block) => ItemKind::Impl(v.fold_item_impl(block)),
        ItemKind::Type(t) => ItemKind::Type(v.fold_type_item(t)),
        ItemKind::Const(c) => ItemKind::Const(v.fold_const_item(c)),
        ItemKind::Static(s) => ItemKind::Static(v.fold_static_item(s)),
        ItemKind::Macro(m) => ItemKind::Macro(v.fold_macro_item(m)),
        ItemKind::Macro2(m) => ItemKind::Macro2(v.fold_macro2_item(m)),
        ItemKind::Derive(d) => ItemKind::Derive(v.fold_derive_input(d)),
        ItemKind::Verbatim(tokens) => ItemKind::Verbatim(tokens),
    }
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_item_fn`].
pub fn fold_item_fn<V: Fold + ?Sized>(v: &mut V, mut i: FnItem) -> FnItem {
    i.sig = v.fold_signature(i.sig);
    i.body = v.fold_fn_body(i.body);
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_fn_body`].
///
/// The block is parsed and folded, and the body is rebuilt only when the fold
/// changed its tokens; a body that does not parse keeps its tokens untouched.
pub fn fold_fn_body<V: Fold + ?Sized>(v: &mut V, i: FnBody) -> FnBody {
    let FnBody::Block(group) = i else {
        return i;
    };
    let Ok(block) = crate::expr::parse_block(TokenTree::Group(group.clone()).into()) else {
        return FnBody::Block(group);
    };
    let Some(before) = block_stream(&block) else {
        return FnBody::Block(group);
    };
    let block = v.fold_block(block);
    let Some(after) = block_stream(&block) else {
        return FnBody::Block(group);
    };
    if before.to_string() == after.to_string() {
        return FnBody::Block(group);
    }
    let span = group.span();
    let mut group = Group::new(Delimiter::Brace, after);
    group.set_span(span);
    FnBody::Block(group)
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_signature`].
pub fn fold_signature<V: Fold + ?Sized>(v: &mut V, mut i: Signature) -> Signature {
    i.ident = v.fold_ident(i.ident);
    i.generics = v.fold_generics(i.generics);
    i.inputs = i.inputs.into_iter().map(|arg| v.fold_fn_arg(arg)).collect();
    i.variadic = i.variadic.map(|variadic| v.fold_variadic(variadic));
    i.output = v.fold_return_type(i.output);
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_fn_arg`].
pub fn fold_fn_arg<V: Fold + ?Sized>(v: &mut V, i: FnArg) -> FnArg {
    match i {
        FnArg::Receiver(receiver) => FnArg::Receiver(v.fold_receiver(receiver)),
        FnArg::Typed(arg) => FnArg::Typed(v.fold_pat_type(arg)),
    }
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_variadic`].
pub fn fold_variadic<V: Fold + ?Sized>(v: &mut V, mut i: Variadic) -> Variadic {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_receiver`].
pub fn fold_receiver<V: Fold + ?Sized>(v: &mut V, mut i: Receiver) -> Receiver {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.reference = i
        .reference
        .map(|(span, lifetime)| (span, lifetime.map(|lifetime| v.fold_lifetime(lifetime))));
    i.ty = i.ty.map(|ty| v.fold_type(ty));
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_pat_type`].
pub fn fold_pat_type<V: Fold + ?Sized>(v: &mut V, mut i: TypedArg) -> TypedArg {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    // The pattern is kept twice: parsed, and as written for emission.
    let before = crate::emit::pat_tokens(&i.pat).to_string();
    i.pat = v.fold_pat(i.pat);
    let after = crate::emit::pat_tokens(&i.pat);
    if after.to_string() != before {
        i.pat_tokens = after;
    }
    let before = crate::emit::type_tokens(&i.ty).to_string();
    i.ty = v.fold_type(i.ty);
    let after = crate::emit::type_tokens(&i.ty);
    if after.to_string() != before {
        i.ty_tokens = after;
    }
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_return_type`].
pub fn fold_return_type<V: Fold + ?Sized>(v: &mut V, i: Option<Type>) -> Option<Type> {
    i.map(|ty| v.fold_type(ty))
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_item_impl`].
pub fn fold_item_impl<V: Fold + ?Sized>(v: &mut V, mut i: ImplItem) -> ImplItem {
    i.generics = v.fold_generics(i.generics);
    i.trait_ = i.trait_.map(|ty| v.fold_type(ty));
    i.self_ty = v.fold_type(i.self_ty);
    i.items = i.items.into_iter().map(|x| v.fold_impl_item(x)).collect();
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_impl_item`].
pub fn fold_impl_item<V: Fold + ?Sized>(v: &mut V, i: Item) -> Item {
    let Item {
        span,
        attrs,
        vis,
        defaultness,
        kind,
    } = i;
    match kind {
        ItemKind::Fn(f) => Item {
            span,
            attrs: attrs.into_iter().map(|a| v.fold_attribute(a)).collect(),
            vis,
            defaultness,
            kind: ItemKind::Fn(v.fold_impl_item_fn(f)),
        },
        kind @ (ItemKind::Use(_)
        | ItemKind::Mod(_)
        | ItemKind::ExternCrate(_)
        | ItemKind::ForeignMod(_)
        | ItemKind::Trait(_)
        | ItemKind::TraitAlias(_)
        | ItemKind::Impl(_)
        | ItemKind::Type(_)
        | ItemKind::Const(_)
        | ItemKind::Static(_)
        | ItemKind::Macro(_)
        | ItemKind::Macro2(_)
        | ItemKind::Derive(_)
        | ItemKind::Verbatim(_)) => v.fold_item(Item {
            span,
            attrs,
            vis,
            defaultness,
            kind,
        }),
    }
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_impl_item_fn`].
pub fn fold_impl_item_fn<V: Fold + ?Sized>(v: &mut V, mut i: FnItem) -> FnItem {
    i.sig = v.fold_signature(i.sig);
    i.body = v.fold_fn_body(i.body);
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_item_trait`].
pub fn fold_item_trait<V: Fold + ?Sized>(v: &mut V, mut i: TraitItem) -> TraitItem {
    i.ident = v.fold_ident(i.ident);
    i.generics = v.fold_generics(i.generics);
    i.supertraits = i
        .supertraits
        .into_iter()
        .map(|ty| v.fold_type(ty))
        .collect();
    i.items = i.items.into_iter().map(|x| v.fold_trait_item(x)).collect();
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_trait_item`].
pub fn fold_trait_item<V: Fold + ?Sized>(v: &mut V, i: Item) -> Item {
    v.fold_item(i)
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_trait_alias`].
pub fn fold_trait_alias<V: Fold + ?Sized>(v: &mut V, mut i: TraitAlias) -> TraitAlias {
    i.ident = v.fold_ident(i.ident);
    i.generics = v.fold_generics(i.generics);
    i.bounds = i.bounds.into_iter().map(|b| v.fold_type(b)).collect();
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_mod_item`].
pub fn fold_mod_item<V: Fold + ?Sized>(v: &mut V, mut i: ModItem) -> ModItem {
    i.ident = v.fold_ident(i.ident);
    if let ModContent::Inline(items) = i.content {
        i.content = ModContent::Inline(items.into_iter().map(|x| v.fold_item(x)).collect());
    }
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_use_tree`].
pub fn fold_use_tree<V: Fold + ?Sized>(v: &mut V, mut i: UseTree) -> UseTree {
    i.kind = match i.kind {
        UseKind::Path(path) => UseKind::Path(fold_use_path(v, path)),
        UseKind::Glob(path) => UseKind::Glob(fold_use_path(v, path)),
        UseKind::Rename { path, alias } => UseKind::Rename {
            path: fold_use_path(v, path),
            alias: v.fold_ident(alias),
        },
        UseKind::SelfAlias { path, alias } => UseKind::SelfAlias {
            path: fold_use_path(v, path),
            alias: alias.map(|alias| v.fold_ident(alias)),
        },
        UseKind::Group { path, trees } => UseKind::Group {
            path: fold_use_path(v, path),
            trees: trees
                .into_iter()
                .map(|tree| v.fold_use_tree(tree))
                .collect(),
        },
    };
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_use_tree`], for a `use` path.
pub fn fold_use_path<V: Fold + ?Sized>(v: &mut V, mut i: UsePath) -> UsePath {
    i.segments = i
        .segments
        .into_iter()
        .map(|segment| v.fold_ident(segment))
        .collect();
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_extern_crate`].
pub fn fold_extern_crate<V: Fold + ?Sized>(v: &mut V, mut i: ExternCrate) -> ExternCrate {
    i.ident = v.fold_ident(i.ident);
    i.rename = i.rename.map(|rename| v.fold_ident(rename));
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_foreign_mod`].
pub fn fold_foreign_mod<V: Fold + ?Sized>(v: &mut V, mut i: ForeignMod) -> ForeignMod {
    i.items = i
        .items
        .into_iter()
        .map(|x| v.fold_foreign_item(x))
        .collect();
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_foreign_item`].
pub fn fold_foreign_item<V: Fold + ?Sized>(v: &mut V, mut i: ForeignItem) -> ForeignItem {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.kind = match i.kind {
        crate::item::ForeignItemKind::Fn(f) => crate::item::ForeignItemKind::Fn(v.fold_item_fn(f)),
        crate::item::ForeignItemKind::Static(s) => {
            crate::item::ForeignItemKind::Static(v.fold_static_item(s))
        }
        crate::item::ForeignItemKind::Type(t) => {
            crate::item::ForeignItemKind::Type(v.fold_type_item(t))
        }
        crate::item::ForeignItemKind::Macro(m) => {
            crate::item::ForeignItemKind::Macro(v.fold_macro_item(m))
        }
        crate::item::ForeignItemKind::Verbatim(tokens) => {
            crate::item::ForeignItemKind::Verbatim(tokens)
        }
    };
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_type_item`].
pub fn fold_type_item<V: Fold + ?Sized>(v: &mut V, mut i: TypeItem) -> TypeItem {
    i.ident = v.fold_ident(i.ident);
    i.generics = v.fold_generics(i.generics);
    i.bounds = i.bounds.into_iter().map(|b| v.fold_type(b)).collect();
    i.ty = i.ty.map(|ty| v.fold_type(ty));
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_const_item`].
pub fn fold_const_item<V: Fold + ?Sized>(v: &mut V, mut i: ConstItem) -> ConstItem {
    i.ident = v.fold_ident(i.ident);
    i.ty = v.fold_type(i.ty);
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_static_item`].
pub fn fold_static_item<V: Fold + ?Sized>(v: &mut V, mut i: StaticItem) -> StaticItem {
    i.ident = v.fold_ident(i.ident);
    i.ty = v.fold_type(i.ty);
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_macro_item`].
pub fn fold_macro_item<V: Fold + ?Sized>(v: &mut V, mut i: MacroItem) -> MacroItem {
    i.path = v.fold_path(i.path);
    i.ident = i.ident.map(|ident| v.fold_ident(ident));
    i
}

#[cfg(feature = "item")]
/// The default body of [`Fold::fold_macro2_item`].
pub fn fold_macro2_item<V: Fold + ?Sized>(v: &mut V, mut i: Macro2Item) -> Macro2Item {
    i.ident = v.fold_ident(i.ident);
    i
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_expr`].
pub fn fold_expr<V: Fold + ?Sized>(v: &mut V, i: Expr) -> Expr {
    match i {
        Expr::Lit(lit) => Expr::Lit(lit),
        Expr::Path(path) => Expr::Path(v.fold_path(path)),
        Expr::Macro {
            path,
            bang,
            delimiter,
            args,
        } => Expr::Macro {
            path: v.fold_path(path),
            bang,
            delimiter,
            args,
        },
        Expr::Unary { op, span, expr } => Expr::Unary {
            op,
            span,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Binary {
            op,
            span,
            left,
            right,
        } => Expr::Binary {
            op,
            span,
            left: Box::new(v.fold_expr(*left)),
            right: Box::new(v.fold_expr(*right)),
        },
        Expr::Assign {
            op,
            span,
            left,
            right,
        } => Expr::Assign {
            op,
            span,
            left: Box::new(v.fold_expr(*left)),
            right: Box::new(v.fold_expr(*right)),
        },
        Expr::Cast { span, expr, ty } => Expr::Cast {
            span,
            expr: Box::new(v.fold_expr(*expr)),
            ty: Box::new(v.fold_type(*ty)),
        },
        Expr::Range {
            start,
            op,
            span,
            end,
        } => Expr::Range {
            start: start.map(|e| Box::new(v.fold_expr(*e))),
            op,
            span,
            end: end.map(|e| Box::new(v.fold_expr(*e))),
        },
        Expr::Call { func, paren, args } => Expr::Call {
            func: Box::new(v.fold_expr(*func)),
            paren,
            args: args.into_iter().map(|e| v.fold_expr(e)).collect(),
        },
        Expr::MethodCall {
            recv,
            dot,
            method,
            turbofish,
            args,
        } => Expr::MethodCall {
            recv: Box::new(v.fold_expr(*recv)),
            dot,
            method: v.fold_ident(method),
            turbofish: v.fold_path_arguments(turbofish),
            args: args.into_iter().map(|e| v.fold_expr(e)).collect(),
        },
        Expr::Field { base, dot, member } => Expr::Field {
            base: Box::new(v.fold_expr(*base)),
            dot,
            member: v.fold_member(member),
        },
        Expr::Index {
            base,
            bracket,
            index,
        } => Expr::Index {
            base: Box::new(v.fold_expr(*base)),
            bracket,
            index: Box::new(v.fold_expr(*index)),
        },
        Expr::Try { expr, span } => Expr::Try {
            expr: Box::new(v.fold_expr(*expr)),
            span,
        },
        Expr::Await { expr, span } => Expr::Await {
            expr: Box::new(v.fold_expr(*expr)),
            span,
        },
        Expr::Borrow {
            span,
            mutable,
            expr,
        } => Expr::Borrow {
            span,
            mutable,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::RawAddr {
            span,
            mutable,
            expr,
        } => Expr::RawAddr {
            span,
            mutable,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Infer { span } => Expr::Infer { span },
        Expr::Paren { span, expr } => Expr::Paren {
            span,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Group { span, expr } => Expr::Group {
            span,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Tuple { span, elems } => Expr::Tuple {
            span,
            elems: elems.into_iter().map(|e| v.fold_expr(e)).collect(),
        },
        Expr::Array { span, elems } => Expr::Array {
            span,
            elems: elems.into_iter().map(|e| v.fold_expr(e)).collect(),
        },
        Expr::Repeat { span, elem, len } => Expr::Repeat {
            span,
            elem: Box::new(v.fold_expr(*elem)),
            len: Box::new(v.fold_expr(*len)),
        },
        Expr::Struct {
            path,
            brace,
            fields,
            dot2,
            rest,
        } => Expr::Struct {
            path: v.fold_path(path),
            brace,
            fields: fields
                .into_iter()
                .map(|field| v.fold_struct_field(field))
                .collect(),
            dot2,
            rest: rest.map(|e| Box::new(v.fold_expr(*e))),
        },
        Expr::Block(block) => Expr::Block(v.fold_block(block)),
        Expr::Closure {
            span,
            binder,
            async_span,
            move_span,
            params,
            output,
            body,
        } => Expr::Closure {
            span,
            binder: binder.map(|b| v.fold_bound_lifetimes(b)),
            async_span,
            move_span,
            params: params
                .into_iter()
                .map(|param| v.fold_closure_param(param))
                .collect(),
            output: output.map(|ty| Box::new(v.fold_type(*ty))),
            body: Box::new(v.fold_expr(*body)),
        },
        Expr::If {
            span,
            cond,
            then,
            else_,
        } => Expr::If {
            span,
            cond: v.fold_cond(cond),
            then: v.fold_block(then),
            else_: else_.map(|e| Box::new(v.fold_expr(*e))),
        },
        Expr::Match { span, expr, arms } => Expr::Match {
            span,
            expr: Box::new(v.fold_expr(*expr)),
            arms: arms.into_iter().map(|arm| v.fold_match_arm(arm)).collect(),
        },
        Expr::Loop { span, label, body } => Expr::Loop {
            span,
            label: label.map(|l| v.fold_label(l)),
            body: v.fold_block(body),
        },
        Expr::While {
            span,
            label,
            cond,
            body,
        } => Expr::While {
            span,
            label: label.map(|l| v.fold_label(l)),
            cond: v.fold_cond(cond),
            body: v.fold_block(body),
        },
        Expr::For {
            span,
            label,
            pat,
            expr,
            body,
        } => Expr::For {
            span,
            label: label.map(|l| v.fold_label(l)),
            pat: fold_pattern_tokens(v, pat),
            expr: Box::new(v.fold_expr(*expr)),
            body: v.fold_block(body),
        },
        Expr::Return { span, expr } => Expr::Return {
            span,
            expr: expr.map(|e| Box::new(v.fold_expr(*e))),
        },
        Expr::Become { span, expr } => Expr::Become {
            span,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Break { span, label, expr } => Expr::Break {
            span,
            label: label.map(|l| v.fold_ident(l)),
            expr: expr.map(|e| Box::new(v.fold_expr(*e))),
        },
        Expr::Continue { span, label } => Expr::Continue {
            span,
            label: label.map(|l| v.fold_ident(l)),
        },
        Expr::Labeled { label, expr } => Expr::Labeled {
            label: v.fold_label(label),
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Async {
            span,
            move_span,
            expr,
        } => Expr::Async {
            span,
            move_span,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::TryBlock { span, expr } => Expr::TryBlock {
            span,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Unsafe { span, expr } => Expr::Unsafe {
            span,
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Yield { span, expr } => Expr::Yield {
            span,
            expr: expr.map(|e| Box::new(v.fold_expr(*e))),
        },
        Expr::ConstBlock { span, block } => Expr::ConstBlock {
            span,
            block: v.fold_block(block),
        },
        Expr::Attributed { attrs, expr } => Expr::Attributed {
            attrs: attrs.into_iter().map(|a| v.fold_attribute(a)).collect(),
            expr: Box::new(v.fold_expr(*expr)),
        },
        Expr::Opaque(tokens) => Expr::Opaque(tokens),
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_block`].
pub fn fold_block<V: Fold + ?Sized>(v: &mut V, mut i: Block) -> Block {
    i.stmts = i.stmts.into_iter().map(|stmt| v.fold_stmt(stmt)).collect();
    i
}

/// A block's statements without the braces, as the expression emitter writes them.
#[cfg(feature = "item")]
fn block_stream(block: &Block) -> Option<TokenStream> {
    match crate::expr::Expr::Block(block.clone())
        .to_token_stream()
        .into_iter()
        .next()
    {
        Some(TokenTree::Group(group)) => Some(group.stream()),
        // The caller keeps the original group rather than losing the statements.
        _ => None,
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_stmt`].
pub fn fold_stmt<V: Fold + ?Sized>(v: &mut V, mut i: Stmt) -> Stmt {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.kind = v.fold_stmt_kind(i.kind);
    i
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_stmt_kind`].
pub fn fold_stmt_kind<V: Fold + ?Sized>(v: &mut V, i: StmtKind) -> StmtKind {
    match i {
        StmtKind::Expr(expr) => StmtKind::Expr(v.fold_expr(expr)),
        StmtKind::Let {
            pat,
            ty,
            expr,
            else_,
        } => StmtKind::Let {
            pat: fold_pattern_tokens(v, pat),
            ty: ty.map(|(span, ty)| (span, Box::new(v.fold_type(*ty)))),
            expr: expr.map(|e| v.fold_expr(e)),
            else_: else_.map(|b| v.fold_block(b)),
        },
        StmtKind::Item(tokens) => StmtKind::Item(fold_item_tokens(v, tokens)),
        StmtKind::Empty => StmtKind::Empty,
    }
}

/// Fold a pattern kept as raw tokens, writing it back only when it changed.
#[cfg(feature = "expr")]
fn fold_pattern_tokens<V: Fold + ?Sized>(v: &mut V, tokens: TokenStream) -> TokenStream {
    #[cfg(feature = "pat")]
    {
        let Ok(pat) = crate::pat::parse_pattern(tokens.clone()) else {
            return tokens;
        };
        let before = crate::emit::pat_tokens(&pat).to_string();
        let pat = v.fold_pat(pat);
        let after = crate::emit::pat_tokens(&pat);
        if after.to_string() != before {
            return after;
        }
        tokens
    }
    #[cfg(not(feature = "pat"))]
    {
        let _ = v;
        tokens
    }
}

/// Fold an item kept as raw tokens, writing it back only when it changed.
#[cfg(feature = "expr")]
fn fold_item_tokens<V: Fold + ?Sized>(v: &mut V, tokens: TokenStream) -> TokenStream {
    #[cfg(feature = "item")]
    {
        let Ok(item) = crate::item::parse_item_stream(tokens.clone()) else {
            return tokens;
        };
        let before = crate::emit::item_tokens(&item).to_string();
        let item = v.fold_item(item);
        let after = crate::emit::item_tokens(&item);
        if after.to_string() != before {
            return after;
        }
        tokens
    }
    #[cfg(not(feature = "item"))]
    {
        let _ = v;
        tokens
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_cond`].
pub fn fold_cond<V: Fold + ?Sized>(v: &mut V, i: Cond) -> Cond {
    match i {
        Cond::Expr(expr) => Cond::Expr(Box::new(v.fold_expr(*expr))),
        Cond::Let {
            pat,
            expr,
            let_span,
        } => Cond::Let {
            pat: fold_pattern_tokens(v, pat),
            expr: Box::new(v.fold_expr(*expr)),
            let_span,
        },
        Cond::Chain(conds) => Cond::Chain(conds.into_iter().map(|c| v.fold_cond(c)).collect()),
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_match_arm`].
pub fn fold_match_arm<V: Fold + ?Sized>(v: &mut V, mut i: MatchArm) -> MatchArm {
    i.pat = fold_pattern_tokens(v, i.pat);
    i.guard = i.guard.map(|guard| v.fold_cond(guard));
    i.body = v.fold_expr(i.body);
    i
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_struct_field`].
pub fn fold_struct_field<V: Fold + ?Sized>(v: &mut V, mut i: StructField) -> StructField {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.member = v.fold_member(i.member);
    i.expr = v.fold_expr(i.expr);
    i
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_closure_param`].
pub fn fold_closure_param<V: Fold + ?Sized>(v: &mut V, mut i: ClosureParam) -> ClosureParam {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.pat = fold_pattern_tokens(v, i.pat);
    i.ty = i.ty.map(|(span, ty)| (span, Box::new(v.fold_type(*ty))));
    i
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_member`].
pub fn fold_member<V: Fold + ?Sized>(v: &mut V, i: Member) -> Member {
    match i {
        Member::Named(ident) => Member::Named(v.fold_ident(ident)),
        Member::Unnamed(index) => Member::Unnamed(index),
    }
}

#[cfg(feature = "expr")]
/// The default body of [`Fold::fold_label`].
pub fn fold_label<V: Fold + ?Sized>(v: &mut V, mut i: Label) -> Label {
    i.name = v.fold_ident(i.name);
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_pat`].
pub fn fold_pat<V: Fold + ?Sized>(v: &mut V, mut i: Pat) -> Pat {
    i.kind = match i.kind {
        PatKind::Wildcard => PatKind::Wildcard,
        PatKind::Rest => PatKind::Rest,
        PatKind::Lit(lit) => PatKind::Lit(lit),
        PatKind::Ident(binding) => PatKind::Ident(v.fold_pat_ident(binding)),
        PatKind::Path(path) => PatKind::Path(v.fold_path(path)),
        PatKind::Struct(p) => PatKind::Struct(v.fold_pat_struct(p)),
        PatKind::TupleStruct(p) => PatKind::TupleStruct(v.fold_pat_tuple_struct(p)),
        PatKind::Tuple(pats) => PatKind::Tuple(pats.into_iter().map(|p| v.fold_pat(p)).collect()),
        PatKind::Grouped(pat) => PatKind::Grouped(Box::new(v.fold_pat(*pat))),
        PatKind::Type(t) => PatKind::Type(v.fold_type_pat(t)),
        PatKind::Slice(pats) => PatKind::Slice(pats.into_iter().map(|p| v.fold_pat(p)).collect()),
        PatKind::Ref(p) => PatKind::Ref(v.fold_ref_pat(p)),
        PatKind::Or { leading, cases } => PatKind::Or {
            leading,
            cases: cases.into_iter().map(|p| v.fold_pat(p)).collect(),
        },
        PatKind::Range(p) => PatKind::Range(v.fold_pat_range(p)),
        PatKind::Macro(p) => PatKind::Macro(v.fold_pat_macro(p)),
        PatKind::Opaque(tokens) => PatKind::Opaque(tokens),
    };
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_pat_ident`].
pub fn fold_pat_ident<V: Fold + ?Sized>(v: &mut V, mut i: PatBinding) -> PatBinding {
    i.ident = v.fold_ident(i.ident);
    i.subpat = i.subpat.map(|p| Box::new(v.fold_pat(*p)));
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_ref_pat`].
pub fn fold_ref_pat<V: Fold + ?Sized>(v: &mut V, mut i: RefPat) -> RefPat {
    i.pat = Box::new(v.fold_pat(*i.pat));
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_pat_struct`].
pub fn fold_pat_struct<V: Fold + ?Sized>(v: &mut V, mut i: StructPat) -> StructPat {
    i.path = v.fold_path(i.path);
    i.fields = i
        .fields
        .into_iter()
        .map(|field| v.fold_field_pat(field))
        .collect();
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_field_pat`].
pub fn fold_field_pat<V: Fold + ?Sized>(v: &mut V, mut i: FieldPat) -> FieldPat {
    i.attrs = i.attrs.into_iter().map(|a| v.fold_attribute(a)).collect();
    i.kind = match i.kind {
        FieldPatKind::Field {
            member,
            colon,
            pat,
            span,
        } => FieldPatKind::Field {
            member: v.fold_member(member),
            colon,
            pat: v.fold_pat(pat),
            span,
        },
        FieldPatKind::Shorthand(binding) => FieldPatKind::Shorthand(v.fold_pat_ident(binding)),
    };
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_pat_tuple_struct`].
pub fn fold_pat_tuple_struct<V: Fold + ?Sized>(v: &mut V, mut i: TupleStructPat) -> TupleStructPat {
    i.path = v.fold_path(i.path);
    i.fields = i.fields.into_iter().map(|p| v.fold_pat(p)).collect();
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_pat_range`].
pub fn fold_pat_range<V: Fold + ?Sized>(v: &mut V, mut i: RangePat) -> RangePat {
    i.start = i.start.map(|p| Box::new(v.fold_pat(*p)));
    i.end = i.end.map(|p| Box::new(v.fold_pat(*p)));
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_type_pat`].
pub fn fold_type_pat<V: Fold + ?Sized>(v: &mut V, mut i: TypePat) -> TypePat {
    i.pat = Box::new(v.fold_pat(*i.pat));
    i.ty = Box::new(v.fold_type(*i.ty));
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_pat_macro`].
pub fn fold_pat_macro<V: Fold + ?Sized>(v: &mut V, mut i: MacroPat) -> MacroPat {
    i.path = v.fold_path(i.path);
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_pat_with_guard`].
pub fn fold_pat_with_guard<V: Fold + ?Sized>(v: &mut V, mut i: PatWithGuard) -> PatWithGuard {
    i.pat = v.fold_pat(i.pat);
    i.guard = i.guard.map(|guard| v.fold_guard(guard));
    i
}

#[cfg(feature = "pat")]
/// The default body of [`Fold::fold_guard`].
pub fn fold_guard<V: Fold + ?Sized>(v: &mut V, mut i: Guard) -> Guard {
    let Ok(expr) = crate::expr::parse_expr(i.expr.clone()) else {
        return i;
    };
    let before = crate::emit::expr_tokens(&expr).to_string();
    let expr = v.fold_expr(expr);
    let after = crate::emit::expr_tokens(&expr);
    if after.to_string() != before {
        i.expr = after;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "types")]
    struct AddStatic;

    #[cfg(feature = "types")]
    impl Fold for AddStatic {
        fn fold_type(&mut self, i: Type) -> Type {
            match i {
                Type::Ref {
                    lifetime: None,
                    mutable,
                    inner,
                } => Type::Ref {
                    lifetime: Some(Ident::new("static", Span::call_site())),
                    mutable,
                    inner: Box::new(self.fold_type(*inner)),
                },
                other => fold_type(self, other),
            }
        }
    }

    #[cfg(feature = "types")]
    #[test]
    fn folds_a_type() {
        let ty = crate::ty::parse_type("&Vec<u8>".parse().unwrap()).unwrap();
        let ty = AddStatic.fold_type(ty);
        assert_eq!(
            crate::emit::type_tokens(&ty).to_string(),
            "& 'static Vec < u8 >"
        );

        // The fold descends into a group node.
        let ty = Type::Group {
            span: Span::call_site(),
            elem: Box::new(crate::ty::parse_type("&u8".parse().unwrap()).unwrap()),
        };
        let ty = AddStatic.fold_type(ty);
        assert_eq!(crate::emit::type_tokens(&ty).to_string(), "& 'static u8");
    }

    #[cfg(feature = "types")]
    struct RenameFnArg;

    #[cfg(feature = "types")]
    impl Fold for RenameFnArg {
        fn fold_bare_fn_arg(&mut self, i: BareFnArg) -> BareFnArg {
            let mut arg = fold_bare_fn_arg(self, i);
            arg.name = arg.name.map(|name| Ident::new("folded", name.span()));
            arg
        }
    }

    #[cfg(feature = "types")]
    #[test]
    fn folds_a_named_fn_pointer_argument() {
        let ty = crate::ty::parse_type("fn(x: u8)".parse().unwrap()).unwrap();
        let ty = RenameFnArg.fold_type(ty);
        assert_eq!(
            crate::emit::type_tokens(&ty).to_string(),
            "fn (folded : u8)"
        );
    }

    #[cfg(feature = "item")]
    #[derive(Default)]
    struct FoldedAttributes(Vec<String>);

    #[cfg(feature = "item")]
    impl Fold for FoldedAttributes {
        fn fold_attribute(&mut self, i: Attribute) -> Attribute {
            self.0.push(i.path().to_string());
            i
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn folds_a_files_attributes_and_items() {
        let file =
            crate::item::parse_file("#![allow(x)] #[inline] fn f() {}".parse().unwrap()).unwrap();
        let mut folder = FoldedAttributes::default();
        let file = folder.fold_file(file);
        assert_eq!(folder.0, ["allow", "inline"]);
        assert_eq!(file.attrs.len(), 1);
        assert_eq!(file.items.len(), 1);
    }

    #[cfg(feature = "item")]
    #[test]
    fn folds_a_derive_items_attributes_once() {
        let item = crate::item::parse_item_stream("#[a] #[b] struct S;".parse().unwrap()).unwrap();
        let mut folder = FoldedAttributes::default();
        let item = folder.fold_item(item);
        assert_eq!(folder.0, ["a", "b"]);
        assert_eq!(item.attrs.len(), 2);
    }

    #[cfg(feature = "item")]
    struct RenameLifetime;

    #[cfg(feature = "item")]
    impl Fold for RenameLifetime {
        fn fold_lifetime(&mut self, i: Ident) -> Ident {
            if i == "a" {
                Ident::new("renamed", i.span())
            } else {
                i
            }
        }
    }

    #[cfg(feature = "item")]
    struct RenameBinding;

    #[cfg(feature = "item")]
    impl Fold for RenameBinding {
        fn fold_ident(&mut self, i: Ident) -> Ident {
            if i == "x" {
                Ident::new("renamed", i.span())
            } else {
                i
            }
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn folds_a_fn_arg_pattern() {
        let item = crate::item::parse_item_stream("fn f(x: u8) {}".parse().unwrap()).unwrap();
        let item = RenameBinding.fold_item(item);
        let text = crate::emit::item_tokens(&item).to_string();
        assert!(text.contains("fn f (renamed : u8)"), "{text}");
    }

    #[cfg(feature = "item")]
    #[test]
    fn folds_a_lifetime_in_a_function_body() {
        let item = crate::item::parse_item_stream(
            "fn f() { let x: &'a u8 = &y; fn inner(w: &'a u8) {} }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let item = RenameLifetime.fold_item(item);
        let text = crate::emit::item_tokens(&item).to_string();
        assert_eq!(text.matches("'renamed").count(), 2, "{text}");
        assert!(!text.contains("'a"), "{text}");
    }
}
