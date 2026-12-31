//! Feature `visit`: mutable traversal of the AST, like syn's `VisitMut`.
//!
//! Every node the walk reaches has a `visit_*_mut` method with a default body
//! that walks its children.  Override a method and do not call the default to
//! stop the walk below that node, which is how syn prunes a subtree.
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
//! Raw [`TokenStream`] fields are left untouched, as in `visit`.

use crate::attrs::Attribute;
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
    ItemKind, Macro2Item, MacroItem, ModItem, Receiver, Signature, StaticItem, TraitAlias,
    TraitItem, TypeItem, TypedArg, UseTree, Variadic,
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

/// A mutable walk over the AST.  See the [module documentation](self).
pub trait VisitMut {
    /// A name, in a path, a pattern, a field, or anywhere else one appears.
    /// See [`Visit::visit_ident`](crate::visit::Visit::visit_ident).
    fn visit_ident_mut(&mut self, i: &mut Ident) {
        visit_ident_mut(self, i);
    }

    /// A lifetime, without its `'`.
    /// See [`Visit::visit_lifetime`](crate::visit::Visit::visit_lifetime).
    fn visit_lifetime_mut(&mut self, i: &mut Ident) {
        visit_lifetime_mut(self, i);
    }

    /// See [`Visit::visit_type`](crate::visit::Visit::visit_type).
    #[cfg(feature = "types")]
    fn visit_type_mut(&mut self, i: &mut Type) {
        visit_type_mut(self, i);
    }

    /// See [`Visit::visit_type_path`](crate::visit::Visit::visit_type_path).
    #[cfg(feature = "types")]
    fn visit_type_path_mut(&mut self, i: &mut Path) {
        visit_type_path_mut(self, i);
    }

    /// See [`Visit::visit_type_reference`](crate::visit::Visit::visit_type_reference).
    #[cfg(feature = "types")]
    fn visit_type_reference_mut(&mut self, i: &mut Type) {
        visit_type_reference_mut(self, i);
    }

    /// See [`Visit::visit_type_ptr`](crate::visit::Visit::visit_type_ptr).
    #[cfg(feature = "types")]
    fn visit_type_ptr_mut(&mut self, i: &mut Type) {
        visit_type_ptr_mut(self, i);
    }

    /// See [`Visit::visit_type_tuple`](crate::visit::Visit::visit_type_tuple).
    #[cfg(feature = "types")]
    fn visit_type_tuple_mut(&mut self, i: &mut [Type]) {
        visit_type_tuple_mut(self, i);
    }

    /// See [`Visit::visit_type_array`](crate::visit::Visit::visit_type_array).
    #[cfg(feature = "types")]
    fn visit_type_array_mut(&mut self, i: &mut Type) {
        visit_type_array_mut(self, i);
    }

    /// See [`Visit::visit_type_slice`](crate::visit::Visit::visit_type_slice).
    #[cfg(feature = "types")]
    fn visit_type_slice_mut(&mut self, i: &mut Type) {
        visit_type_slice_mut(self, i);
    }

    /// See [`Visit::visit_type_macro`](crate::visit::Visit::visit_type_macro).
    #[cfg(feature = "types")]
    fn visit_type_macro_mut(&mut self, i: &mut Type) {
        visit_type_macro_mut(self, i);
    }

    /// See [`Visit::visit_type_fn_ptr`](crate::visit::Visit::visit_type_fn_ptr).
    #[cfg(feature = "types")]
    fn visit_type_fn_ptr_mut(&mut self, i: &mut Type) {
        visit_type_fn_ptr_mut(self, i);
    }

    /// See [`Visit::visit_bare_fn_arg`](crate::visit::Visit::visit_bare_fn_arg).
    #[cfg(feature = "types")]
    fn visit_bare_fn_arg_mut(&mut self, i: &mut BareFnArg) {
        visit_bare_fn_arg_mut(self, i);
    }

    /// See [`Visit::visit_parenthesized_generic_arguments`](crate::visit::Visit::visit_parenthesized_generic_arguments).
    #[cfg(feature = "types")]
    fn visit_parenthesized_generic_arguments_mut(&mut self, i: &mut Type) {
        visit_parenthesized_generic_arguments_mut(self, i);
    }

    /// See [`Visit::visit_type_forall`](crate::visit::Visit::visit_type_forall).
    #[cfg(feature = "types")]
    fn visit_type_forall_mut(&mut self, i: &mut Type) {
        visit_type_forall_mut(self, i);
    }

    /// See [`Visit::visit_type_maybe`](crate::visit::Visit::visit_type_maybe).
    #[cfg(feature = "types")]
    fn visit_type_maybe_mut(&mut self, i: &mut Type) {
        visit_type_maybe_mut(self, i);
    }

    /// See [`Visit::visit_type_trait_object`](crate::visit::Visit::visit_type_trait_object).
    #[cfg(feature = "types")]
    fn visit_type_trait_object_mut(&mut self, i: &mut Type) {
        visit_type_trait_object_mut(self, i);
    }

    /// See [`Visit::visit_type_impl_trait`](crate::visit::Visit::visit_type_impl_trait).
    #[cfg(feature = "types")]
    fn visit_type_impl_trait_mut(&mut self, i: &mut Type) {
        visit_type_impl_trait_mut(self, i);
    }

    /// See [`Visit::visit_type_precise_capture`](crate::visit::Visit::visit_type_precise_capture).
    #[cfg(feature = "types")]
    fn visit_type_precise_capture_mut(&mut self, i: &mut Type) {
        visit_type_precise_capture_mut(self, i);
    }

    /// See [`Visit::visit_type_paren`](crate::visit::Visit::visit_type_paren).
    #[cfg(feature = "types")]
    fn visit_type_paren_mut(&mut self, i: &mut Type) {
        visit_type_paren_mut(self, i);
    }

    /// See [`Visit::visit_type_group`](crate::visit::Visit::visit_type_group).
    #[cfg(feature = "types")]
    fn visit_type_group_mut(&mut self, i: &mut Type) {
        visit_type_group_mut(self, i);
    }

    /// See [`Visit::visit_path`](crate::visit::Visit::visit_path).
    #[cfg(feature = "types")]
    fn visit_path_mut(&mut self, i: &mut Path) {
        visit_path_mut(self, i);
    }

    /// See [`Visit::visit_qself`](crate::visit::Visit::visit_qself).
    #[cfg(feature = "types")]
    fn visit_qself_mut(&mut self, i: &mut QSelf) {
        visit_qself_mut(self, i);
    }

    /// See [`Visit::visit_path_segment`](crate::visit::Visit::visit_path_segment).
    #[cfg(feature = "types")]
    fn visit_path_segment_mut(&mut self, i: &mut PathSegment) {
        visit_path_segment_mut(self, i);
    }

    /// See [`Visit::visit_path_arguments`](crate::visit::Visit::visit_path_arguments).
    #[cfg(feature = "types")]
    fn visit_path_arguments_mut(&mut self, i: &mut GenericArgs) {
        visit_path_arguments_mut(self, i);
    }

    /// See [`Visit::visit_generic_argument`](crate::visit::Visit::visit_generic_argument).
    #[cfg(feature = "types")]
    fn visit_generic_argument_mut(&mut self, i: &mut GenericArg) {
        visit_generic_argument_mut(self, i);
    }

    /// See [`Visit::visit_const_arg`](crate::visit::Visit::visit_const_arg).
    #[cfg(feature = "types")]
    fn visit_const_arg_mut(&mut self, i: &mut ConstArg) {
        visit_const_arg_mut(self, i);
    }

    /// See [`Visit::visit_binding`](crate::visit::Visit::visit_binding).
    #[cfg(feature = "types")]
    fn visit_binding_mut(&mut self, i: &mut Binding) {
        visit_binding_mut(self, i);
    }

    /// See [`Visit::visit_assoc_bound`](crate::visit::Visit::visit_assoc_bound).
    #[cfg(feature = "types")]
    fn visit_assoc_bound_mut(&mut self, i: &mut AssocBound) {
        visit_assoc_bound_mut(self, i);
    }

    /// See [`Visit::visit_generics`](crate::visit::Visit::visit_generics).
    #[cfg(feature = "generics")]
    fn visit_generics_mut(&mut self, i: &mut Generics) {
        visit_generics_mut(self, i);
    }

    /// See [`Visit::visit_generic_param`](crate::visit::Visit::visit_generic_param).
    #[cfg(feature = "generics")]
    fn visit_generic_param_mut(&mut self, i: &mut GenericParam) {
        visit_generic_param_mut(self, i);
    }

    /// See [`Visit::visit_type_param`](crate::visit::Visit::visit_type_param).
    #[cfg(feature = "generics")]
    fn visit_type_param_mut(&mut self, i: &mut GenericParam) {
        visit_type_param_mut(self, i);
    }

    /// See [`Visit::visit_lifetime_param`](crate::visit::Visit::visit_lifetime_param).
    #[cfg(feature = "generics")]
    fn visit_lifetime_param_mut(&mut self, i: &mut GenericParam) {
        visit_lifetime_param_mut(self, i);
    }

    /// See [`Visit::visit_const_param`](crate::visit::Visit::visit_const_param).
    #[cfg(feature = "generics")]
    fn visit_const_param_mut(&mut self, i: &mut GenericParam) {
        visit_const_param_mut(self, i);
    }

    /// See [`Visit::visit_where_clause`](crate::visit::Visit::visit_where_clause).
    #[cfg(feature = "generics")]
    fn visit_where_clause_mut(&mut self, i: &mut WhereClause) {
        visit_where_clause_mut(self, i);
    }

    /// See [`Visit::visit_where_predicate`](crate::visit::Visit::visit_where_predicate).
    #[cfg(feature = "generics")]
    fn visit_where_predicate_mut(&mut self, i: &mut WherePredicate) {
        visit_where_predicate_mut(self, i);
    }

    /// See [`Visit::visit_bound_lifetimes`](crate::visit::Visit::visit_bound_lifetimes).
    #[cfg(feature = "types")]
    fn visit_bound_lifetimes_mut(&mut self, i: &mut [ForLifetime]) {
        visit_bound_lifetimes_mut(self, i);
    }

    /// See [`Visit::visit_bound`](crate::visit::Visit::visit_bound).
    #[cfg(feature = "generics")]
    fn visit_bound_mut(&mut self, i: &mut Bound) {
        visit_bound_mut(self, i);
    }

    /// See [`Visit::visit_attribute`](crate::visit::Visit::visit_attribute).
    fn visit_attribute_mut(&mut self, i: &mut Attribute) {
        visit_attribute_mut(self, i);
    }

    /// See [`Visit::visit_meta`](crate::visit::Visit::visit_meta).
    fn visit_meta_mut(&mut self, i: &mut crate::attrs::MetaItem) {
        visit_meta_mut(self, i);
    }

    /// See [`Visit::visit_meta_list`](crate::visit::Visit::visit_meta_list).
    fn visit_meta_list_mut(&mut self, i: &mut crate::attrs::MetaItem) {
        visit_meta_list_mut(self, i);
    }

    /// See [`Visit::visit_meta_path`](crate::visit::Visit::visit_meta_path).
    fn visit_meta_path_mut(&mut self, i: &mut crate::attrs::AttrPath) {
        visit_meta_path_mut(self, i);
    }

    /// See [`Visit::visit_meta_name_value`](crate::visit::Visit::visit_meta_name_value).
    fn visit_meta_name_value_mut(&mut self, i: &mut crate::attrs::MetaItem) {
        visit_meta_name_value_mut(self, i);
    }

    /// See [`Visit::visit_derive_input`](crate::visit::Visit::visit_derive_input).
    #[cfg(feature = "derive")]
    fn visit_derive_input_mut(&mut self, i: &mut DeriveInput) {
        visit_derive_input_mut(self, i);
    }

    /// See [`Visit::visit_data`](crate::visit::Visit::visit_data).
    #[cfg(feature = "derive")]
    fn visit_data_mut(&mut self, i: &mut Data) {
        visit_data_mut(self, i);
    }

    /// See [`Visit::visit_fields`](crate::visit::Visit::visit_fields).
    #[cfg(feature = "derive")]
    fn visit_fields_mut(&mut self, i: &mut Fields) {
        visit_fields_mut(self, i);
    }

    /// See [`Visit::visit_field`](crate::visit::Visit::visit_field).
    #[cfg(feature = "derive")]
    fn visit_field_mut(&mut self, i: &mut Field) {
        visit_field_mut(self, i);
    }

    /// See [`Visit::visit_variant`](crate::visit::Visit::visit_variant).
    #[cfg(feature = "derive")]
    fn visit_variant_mut(&mut self, i: &mut Variant) {
        visit_variant_mut(self, i);
    }

    /// See [`Visit::visit_file`](crate::visit::Visit::visit_file).
    #[cfg(feature = "item")]
    fn visit_file_mut(&mut self, i: &mut File) {
        visit_file_mut(self, i);
    }

    /// See [`Visit::visit_item`](crate::visit::Visit::visit_item).
    #[cfg(feature = "item")]
    fn visit_item_mut(&mut self, i: &mut Item) {
        visit_item_mut(self, i);
    }

    /// See [`Visit::visit_item_kind`](crate::visit::Visit::visit_item_kind).
    #[cfg(feature = "item")]
    fn visit_item_kind_mut(&mut self, i: &mut ItemKind) {
        visit_item_kind_mut(self, i);
    }

    /// See [`Visit::visit_item_fn`](crate::visit::Visit::visit_item_fn).
    #[cfg(feature = "item")]
    fn visit_item_fn_mut(&mut self, i: &mut FnItem) {
        visit_item_fn_mut(self, i);
    }

    /// See [`Visit::visit_fn_body`](crate::visit::Visit::visit_fn_body).
    #[cfg(feature = "item")]
    fn visit_fn_body_mut(&mut self, i: &mut FnBody) {
        visit_fn_body_mut(self, i);
    }

    /// See [`Visit::visit_signature`](crate::visit::Visit::visit_signature).
    #[cfg(feature = "item")]
    fn visit_signature_mut(&mut self, i: &mut Signature) {
        visit_signature_mut(self, i);
    }

    /// See [`Visit::visit_fn_arg`](crate::visit::Visit::visit_fn_arg).
    #[cfg(feature = "item")]
    fn visit_fn_arg_mut(&mut self, i: &mut FnArg) {
        visit_fn_arg_mut(self, i);
    }

    /// See [`Visit::visit_variadic`](crate::visit::Visit::visit_variadic).
    #[cfg(feature = "item")]
    fn visit_variadic_mut(&mut self, i: &mut Variadic) {
        visit_variadic_mut(self, i);
    }

    /// See [`Visit::visit_receiver`](crate::visit::Visit::visit_receiver).
    #[cfg(feature = "item")]
    fn visit_receiver_mut(&mut self, i: &mut Receiver) {
        visit_receiver_mut(self, i);
    }

    /// See [`Visit::visit_pat_type`](crate::visit::Visit::visit_pat_type).
    #[cfg(feature = "item")]
    fn visit_pat_type_mut(&mut self, i: &mut TypedArg) {
        visit_pat_type_mut(self, i);
    }

    /// See [`Visit::visit_return_type`](crate::visit::Visit::visit_return_type).
    #[cfg(feature = "item")]
    fn visit_return_type_mut(&mut self, i: Option<&mut Type>) {
        visit_return_type_mut(self, i);
    }

    /// See [`Visit::visit_item_impl`](crate::visit::Visit::visit_item_impl).
    #[cfg(feature = "item")]
    fn visit_item_impl_mut(&mut self, i: &mut ImplItem) {
        visit_item_impl_mut(self, i);
    }

    /// See [`Visit::visit_impl_item`](crate::visit::Visit::visit_impl_item).
    #[cfg(feature = "item")]
    fn visit_impl_item_mut(&mut self, i: &mut Item) {
        visit_impl_item_mut(self, i);
    }

    /// See [`Visit::visit_impl_item_fn`](crate::visit::Visit::visit_impl_item_fn).
    #[cfg(feature = "item")]
    fn visit_impl_item_fn_mut(&mut self, i: &mut FnItem) {
        visit_impl_item_fn_mut(self, i);
    }

    /// See [`Visit::visit_item_trait`](crate::visit::Visit::visit_item_trait).
    #[cfg(feature = "item")]
    fn visit_item_trait_mut(&mut self, i: &mut TraitItem) {
        visit_item_trait_mut(self, i);
    }

    /// See [`Visit::visit_trait_item`](crate::visit::Visit::visit_trait_item).
    #[cfg(feature = "item")]
    fn visit_trait_item_mut(&mut self, i: &mut Item) {
        visit_trait_item_mut(self, i);
    }

    /// See [`Visit::visit_trait_alias`](crate::visit::Visit::visit_trait_alias).
    #[cfg(feature = "item")]
    fn visit_trait_alias_mut(&mut self, i: &mut TraitAlias) {
        visit_trait_alias_mut(self, i);
    }

    /// See [`Visit::visit_mod_item`](crate::visit::Visit::visit_mod_item).
    #[cfg(feature = "item")]
    fn visit_mod_item_mut(&mut self, i: &mut ModItem) {
        visit_mod_item_mut(self, i);
    }

    /// See [`Visit::visit_use_tree`](crate::visit::Visit::visit_use_tree).
    #[cfg(feature = "item")]
    fn visit_use_tree_mut(&mut self, i: &mut UseTree) {
        visit_use_tree_mut(self, i);
    }

    /// See [`Visit::visit_extern_crate`](crate::visit::Visit::visit_extern_crate).
    #[cfg(feature = "item")]
    fn visit_extern_crate_mut(&mut self, i: &mut ExternCrate) {
        visit_extern_crate_mut(self, i);
    }

    /// See [`Visit::visit_foreign_mod`](crate::visit::Visit::visit_foreign_mod).
    #[cfg(feature = "item")]
    fn visit_foreign_mod_mut(&mut self, i: &mut ForeignMod) {
        visit_foreign_mod_mut(self, i);
    }

    /// See [`Visit::visit_foreign_item`](crate::visit::Visit::visit_foreign_item).
    #[cfg(feature = "item")]
    fn visit_foreign_item_mut(&mut self, i: &mut ForeignItem) {
        visit_foreign_item_mut(self, i);
    }

    /// See [`Visit::visit_type_item`](crate::visit::Visit::visit_type_item).
    #[cfg(feature = "item")]
    fn visit_type_item_mut(&mut self, i: &mut TypeItem) {
        visit_type_item_mut(self, i);
    }

    /// See [`Visit::visit_const_item`](crate::visit::Visit::visit_const_item).
    #[cfg(feature = "item")]
    fn visit_const_item_mut(&mut self, i: &mut ConstItem) {
        visit_const_item_mut(self, i);
    }

    /// See [`Visit::visit_static_item`](crate::visit::Visit::visit_static_item).
    #[cfg(feature = "item")]
    fn visit_static_item_mut(&mut self, i: &mut StaticItem) {
        visit_static_item_mut(self, i);
    }

    /// See [`Visit::visit_macro_item`](crate::visit::Visit::visit_macro_item).
    #[cfg(feature = "item")]
    fn visit_macro_item_mut(&mut self, i: &mut MacroItem) {
        visit_macro_item_mut(self, i);
    }

    /// See [`Visit::visit_macro2_item`](crate::visit::Visit::visit_macro2_item).
    #[cfg(feature = "item")]
    fn visit_macro2_item_mut(&mut self, i: &mut Macro2Item) {
        visit_macro2_item_mut(self, i);
    }

    /// See [`Visit::visit_expr`](crate::visit::Visit::visit_expr).
    #[cfg(feature = "expr")]
    fn visit_expr_mut(&mut self, i: &mut Expr) {
        visit_expr_mut(self, i);
    }

    /// See [`Visit::visit_block`](crate::visit::Visit::visit_block).
    #[cfg(feature = "expr")]
    fn visit_block_mut(&mut self, i: &mut Block) {
        visit_block_mut(self, i);
    }

    /// See [`Visit::visit_stmt`](crate::visit::Visit::visit_stmt).
    #[cfg(feature = "expr")]
    fn visit_stmt_mut(&mut self, i: &mut Stmt) {
        visit_stmt_mut(self, i);
    }

    /// See [`Visit::visit_stmt_kind`](crate::visit::Visit::visit_stmt_kind).
    #[cfg(feature = "expr")]
    fn visit_stmt_kind_mut(&mut self, i: &mut StmtKind) {
        visit_stmt_kind_mut(self, i);
    }

    /// See [`Visit::visit_cond`](crate::visit::Visit::visit_cond).
    #[cfg(feature = "expr")]
    fn visit_cond_mut(&mut self, i: &mut Cond) {
        visit_cond_mut(self, i);
    }

    /// See [`Visit::visit_match_arm`](crate::visit::Visit::visit_match_arm).
    #[cfg(feature = "expr")]
    fn visit_match_arm_mut(&mut self, i: &mut MatchArm) {
        visit_match_arm_mut(self, i);
    }

    /// See [`Visit::visit_struct_field`](crate::visit::Visit::visit_struct_field).
    #[cfg(feature = "expr")]
    fn visit_struct_field_mut(&mut self, i: &mut StructField) {
        visit_struct_field_mut(self, i);
    }

    /// See [`Visit::visit_closure_param`](crate::visit::Visit::visit_closure_param).
    #[cfg(feature = "expr")]
    fn visit_closure_param_mut(&mut self, i: &mut ClosureParam) {
        visit_closure_param_mut(self, i);
    }

    /// See [`Visit::visit_member`](crate::visit::Visit::visit_member).
    #[cfg(feature = "expr")]
    fn visit_member_mut(&mut self, i: &mut Member) {
        visit_member_mut(self, i);
    }

    /// See [`Visit::visit_label`](crate::visit::Visit::visit_label).
    #[cfg(feature = "expr")]
    fn visit_label_mut(&mut self, i: &mut Label) {
        visit_label_mut(self, i);
    }

    /// See [`Visit::visit_pat`](crate::visit::Visit::visit_pat).
    #[cfg(feature = "pat")]
    fn visit_pat_mut(&mut self, i: &mut Pat) {
        visit_pat_mut(self, i);
    }

    /// See [`Visit::visit_pat_ident`](crate::visit::Visit::visit_pat_ident).
    #[cfg(feature = "pat")]
    fn visit_pat_ident_mut(&mut self, i: &mut PatBinding) {
        visit_pat_ident_mut(self, i);
    }

    /// See [`Visit::visit_ref_pat`](crate::visit::Visit::visit_ref_pat).
    #[cfg(feature = "pat")]
    fn visit_ref_pat_mut(&mut self, i: &mut RefPat) {
        visit_ref_pat_mut(self, i);
    }

    /// See [`Visit::visit_pat_struct`](crate::visit::Visit::visit_pat_struct).
    #[cfg(feature = "pat")]
    fn visit_pat_struct_mut(&mut self, i: &mut StructPat) {
        visit_pat_struct_mut(self, i);
    }

    /// See [`Visit::visit_field_pat`](crate::visit::Visit::visit_field_pat).
    #[cfg(feature = "pat")]
    fn visit_field_pat_mut(&mut self, i: &mut FieldPat) {
        visit_field_pat_mut(self, i);
    }

    /// See [`Visit::visit_pat_tuple_struct`](crate::visit::Visit::visit_pat_tuple_struct).
    #[cfg(feature = "pat")]
    fn visit_pat_tuple_struct_mut(&mut self, i: &mut TupleStructPat) {
        visit_pat_tuple_struct_mut(self, i);
    }

    /// See [`Visit::visit_pat_range`](crate::visit::Visit::visit_pat_range).
    #[cfg(feature = "pat")]
    fn visit_pat_range_mut(&mut self, i: &mut RangePat) {
        visit_pat_range_mut(self, i);
    }

    /// See [`Visit::visit_pat_macro`](crate::visit::Visit::visit_pat_macro).
    #[cfg(feature = "pat")]
    fn visit_pat_macro_mut(&mut self, i: &mut MacroPat) {
        visit_pat_macro_mut(self, i);
    }

    /// See [`Visit::visit_type_pat`](crate::visit::Visit::visit_type_pat).
    #[cfg(feature = "pat")]
    fn visit_type_pat_mut(&mut self, i: &mut TypePat) {
        visit_type_pat_mut(self, i);
    }

    /// See [`Visit::visit_pat_with_guard`](crate::visit::Visit::visit_pat_with_guard).
    #[cfg(feature = "pat")]
    fn visit_pat_with_guard_mut(&mut self, i: &mut PatWithGuard) {
        visit_pat_with_guard_mut(self, i);
    }

    /// See [`Visit::visit_guard`](crate::visit::Visit::visit_guard).
    #[cfg(feature = "pat")]
    fn visit_guard_mut(&mut self, i: &mut Guard) {
        visit_guard_mut(self, i);
    }
}

/// The default body of [`VisitMut::visit_ident_mut`].
pub fn visit_ident_mut<V: VisitMut + ?Sized>(_v: &mut V, _i: &mut Ident) {}

/// The default body of [`VisitMut::visit_lifetime_mut`].
pub fn visit_lifetime_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Ident) {
    v.visit_ident_mut(i);
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_mut`].
pub fn visit_type_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    match i {
        Type::Path(p) => v.visit_type_path_mut(p),
        Type::Ref { .. } => v.visit_type_reference_mut(i),
        Type::Ptr { .. } => v.visit_type_ptr_mut(i),
        Type::Tuple { elems, .. } => v.visit_type_tuple_mut(elems),
        Type::Array { .. } => v.visit_type_array_mut(i),
        Type::Slice(_) => v.visit_type_slice_mut(i),
        Type::Macro { .. } => v.visit_type_macro_mut(i),
        Type::BareFn { .. } => v.visit_type_fn_ptr_mut(i),
        Type::TraitFn { .. } => v.visit_parenthesized_generic_arguments_mut(i),
        Type::Forall { .. } => v.visit_type_forall_mut(i),
        Type::Lifetime(l) => v.visit_lifetime_mut(l),
        Type::Maybe(_) => v.visit_type_maybe_mut(i),
        Type::TraitObject { .. } => v.visit_type_trait_object_mut(i),
        Type::ImplTrait(_) => v.visit_type_impl_trait_mut(i),
        Type::PreciseCapture(_) => v.visit_type_precise_capture_mut(i),
        Type::Paren(_) => v.visit_type_paren_mut(i),
        Type::Group { .. } => v.visit_type_group_mut(i),
        Type::SelfType(ident) => v.visit_ident_mut(ident),
        Type::Never(_) | Type::Infer(_) | Type::Opaque(_) => {}
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_path_mut`].
pub fn visit_type_path_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Path) {
    v.visit_path_mut(i);
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_reference_mut`].
pub fn visit_type_reference_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    let Type::Ref {
        lifetime, inner, ..
    } = i
    else {
        return;
    };
    if let Some(l) = lifetime {
        v.visit_lifetime_mut(l);
    }
    v.visit_type_mut(inner);
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_ptr_mut`].
pub fn visit_type_ptr_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Ptr { inner, .. } = i {
        v.visit_type_mut(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_tuple_mut`].
pub fn visit_type_tuple_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut [Type]) {
    for ty in i {
        v.visit_type_mut(ty);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_array_mut`].
pub fn visit_type_array_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Array { elem, .. } = i {
        v.visit_type_mut(elem);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_slice_mut`].
pub fn visit_type_slice_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Slice(inner) = i {
        v.visit_type_mut(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_macro_mut`].
pub fn visit_type_macro_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Macro { path, .. } = i {
        v.visit_path_mut(path);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_fn_ptr_mut`].
pub fn visit_type_fn_ptr_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    let Type::BareFn { inputs, output, .. } = i else {
        return;
    };
    for arg in inputs {
        v.visit_bare_fn_arg_mut(arg);
    }
    if let Some(out) = output {
        v.visit_type_mut(out);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_bare_fn_arg_mut`].
pub fn visit_bare_fn_arg_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut BareFnArg) {
    if let Some(name) = &mut i.name {
        v.visit_ident_mut(name);
    }
    v.visit_type_mut(&mut i.ty);
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_parenthesized_generic_arguments_mut`].
pub fn visit_parenthesized_generic_arguments_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    let Type::TraitFn {
        path,
        inputs,
        output,
    } = i
    else {
        return;
    };
    v.visit_path_mut(path);
    for ty in inputs {
        v.visit_type_mut(ty);
    }
    if let Some(out) = output {
        v.visit_type_mut(out);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_forall_mut`].
pub fn visit_type_forall_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Forall { lifetimes, inner } = i {
        v.visit_bound_lifetimes_mut(lifetimes);
        v.visit_type_mut(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_maybe_mut`].
pub fn visit_type_maybe_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Maybe(inner) = i {
        v.visit_type_mut(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_trait_object_mut`].
pub fn visit_type_trait_object_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::TraitObject { bounds, .. } = i {
        for bound in bounds {
            v.visit_type_mut(bound);
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_impl_trait_mut`].
pub fn visit_type_impl_trait_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::ImplTrait(bounds) = i {
        for bound in bounds {
            v.visit_type_mut(bound);
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_precise_capture_mut`].
pub fn visit_type_precise_capture_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::PreciseCapture(args) = i {
        for arg in args {
            v.visit_generic_argument_mut(arg);
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_paren_mut`].
pub fn visit_type_paren_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Paren(inner) = i {
        v.visit_type_mut(inner);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_type_group_mut`].
pub fn visit_type_group_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Type) {
    if let Type::Group { elem, .. } = i {
        v.visit_type_mut(elem);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_path_mut`].
pub fn visit_path_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Path) {
    if let Some(q) = &mut i.qself {
        v.visit_qself_mut(q);
    }
    for segment in &mut i.segments {
        v.visit_path_segment_mut(segment);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_qself_mut`].
pub fn visit_qself_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut QSelf) {
    v.visit_type_mut(&mut i.ty);
    if let Some(trait_) = &mut i.trait_ {
        v.visit_path_mut(trait_);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_path_segment_mut`].
pub fn visit_path_segment_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut PathSegment) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_path_arguments_mut(&mut i.args);
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_path_arguments_mut`].
pub fn visit_path_arguments_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut GenericArgs) {
    for arg in &mut i.args {
        v.visit_generic_argument_mut(arg);
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_generic_argument_mut`].
pub fn visit_generic_argument_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut GenericArg) {
    match i {
        GenericArg::Lifetime(l) => v.visit_lifetime_mut(l),
        GenericArg::Type(ty) => v.visit_type_mut(ty),
        GenericArg::Const(c) => v.visit_const_arg_mut(c),
        GenericArg::Binding(b) => v.visit_binding_mut(b),
        GenericArg::Bound(b) => v.visit_assoc_bound_mut(b),
        GenericArg::Infer(_) => {}
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_const_arg_mut`].
pub fn visit_const_arg_mut<V: VisitMut + ?Sized>(_v: &mut V, _i: &mut ConstArg) {}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_binding_mut`].
pub fn visit_binding_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Binding) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_path_arguments_mut(&mut i.args);
    v.visit_type_mut(&mut i.value);
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_assoc_bound_mut`].
pub fn visit_assoc_bound_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut AssocBound) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_path_arguments_mut(&mut i.args);
    for bound in &mut i.bounds {
        v.visit_type_mut(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_generics_mut`].
pub fn visit_generics_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Generics) {
    for param in &mut i.params {
        v.visit_generic_param_mut(param);
    }
    if let Some(where_clause) = &mut i.where_clause {
        v.visit_where_clause_mut(where_clause);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_generic_param_mut`].
pub fn visit_generic_param_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut GenericParam) {
    match i {
        GenericParam::Lifetime { .. } => v.visit_lifetime_param_mut(i),
        GenericParam::Type { .. } => v.visit_type_param_mut(i),
        GenericParam::Const { .. } => v.visit_const_param_mut(i),
    }
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_type_param_mut`].
pub fn visit_type_param_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut GenericParam) {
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
        v.visit_attribute_mut(attr);
    }
    v.visit_ident_mut(ident);
    for bound in bounds {
        v.visit_bound_mut(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_lifetime_param_mut`].
pub fn visit_lifetime_param_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut GenericParam) {
    let GenericParam::Lifetime {
        attrs,
        ident,
        bounds,
    } = i
    else {
        return;
    };
    for attr in attrs {
        v.visit_attribute_mut(attr);
    }
    v.visit_lifetime_mut(ident);
    for bound in bounds {
        v.visit_bound_mut(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_const_param_mut`].
pub fn visit_const_param_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut GenericParam) {
    let GenericParam::Const {
        attrs, ident, ty, ..
    } = i
    else {
        return;
    };
    for attr in attrs {
        v.visit_attribute_mut(attr);
    }
    v.visit_ident_mut(ident);
    v.visit_type_mut(ty);
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_where_clause_mut`].
pub fn visit_where_clause_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut WhereClause) {
    for predicate in &mut i.predicates {
        v.visit_where_predicate_mut(predicate);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_where_predicate_mut`].
pub fn visit_where_predicate_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut WherePredicate) {
    v.visit_type_mut(&mut i.bounded);
    for bound in &mut i.bounds {
        v.visit_bound_mut(bound);
    }
}

#[cfg(feature = "generics")]
/// The default body of [`VisitMut::visit_bound_mut`].
pub fn visit_bound_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Bound) {
    match i {
        Bound::Lifetime(ident) => v.visit_lifetime_mut(ident),
        Bound::Trait(ty) => v.visit_type_mut(ty),
        Bound::Maybe { bound, .. } => v.visit_bound_mut(bound),
        Bound::For {
            lifetimes, bounds, ..
        } => {
            v.visit_bound_lifetimes_mut(lifetimes);
            for bound in bounds {
                v.visit_bound_mut(bound);
            }
        }
    }
}

#[cfg(feature = "types")]
/// The default body of [`VisitMut::visit_bound_lifetimes_mut`].
pub fn visit_bound_lifetimes_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut [ForLifetime]) {
    for lifetime in i {
        for attr in &mut lifetime.attrs {
            v.visit_attribute_mut(attr);
        }
        v.visit_lifetime_mut(&mut lifetime.ident);
        for bound in &mut lifetime.bounds {
            v.visit_lifetime_mut(bound);
        }
    }
}

/// The default body of [`VisitMut::visit_attribute_mut`].
pub fn visit_attribute_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Attribute) {
    if i.meta().is_empty() {
        return;
    }
    let mut meta = i.meta().to_vec();
    for entry in &mut meta {
        v.visit_meta_mut(entry);
    }
    i.set_meta(meta);
}

/// The default body of [`VisitMut::visit_meta_mut`].
pub fn visit_meta_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut crate::attrs::MetaItem) {
    if matches!(
        &i.kind,
        crate::attrs::MetaKind::Flag | crate::attrs::MetaKind::Opaque(_)
    ) {
        v.visit_meta_path_mut(&mut i.path);
    } else if matches!(&i.kind, crate::attrs::MetaKind::Value(_)) {
        v.visit_meta_name_value_mut(i);
    } else {
        v.visit_meta_list_mut(i);
    }
}

/// The default body of [`VisitMut::visit_meta_list_mut`].
pub fn visit_meta_list_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut crate::attrs::MetaItem) {
    v.visit_meta_path_mut(&mut i.path);
}

/// The default body of [`VisitMut::visit_meta_path_mut`].
pub fn visit_meta_path_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut crate::attrs::AttrPath) {
    for segment in &mut i.segments {
        v.visit_ident_mut(segment);
    }
}

/// The default body of [`VisitMut::visit_meta_name_value_mut`].
pub fn visit_meta_name_value_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut crate::attrs::MetaItem) {
    v.visit_meta_path_mut(&mut i.path);
}

#[cfg(feature = "derive")]
/// The default body of [`VisitMut::visit_derive_input_mut`].
pub fn visit_derive_input_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut DeriveInput) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    v.visit_ident_mut(&mut i.ident);
    v.visit_generics_mut(&mut i.generics);
    v.visit_data_mut(&mut i.data);
}

#[cfg(feature = "derive")]
/// The default body of [`VisitMut::visit_data_mut`].
pub fn visit_data_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Data) {
    match i {
        Data::Struct(fields) | Data::Union(fields) => v.visit_fields_mut(fields),
        Data::Enum(variants) => {
            for variant in variants {
                v.visit_variant_mut(variant);
            }
        }
    }
}

#[cfg(feature = "derive")]
/// The default body of [`VisitMut::visit_fields_mut`].
pub fn visit_fields_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Fields) {
    match i {
        Fields::Named(fields) | Fields::Unnamed(fields) => {
            for field in fields {
                v.visit_field_mut(field);
            }
        }
        Fields::Unit => {}
    }
}

#[cfg(feature = "derive")]
/// The default body of [`VisitMut::visit_field_mut`].
pub fn visit_field_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Field) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    if let Some(ident) = &mut i.ident {
        v.visit_ident_mut(ident);
    }
    v.visit_type_mut(&mut i.ty);
}

#[cfg(feature = "derive")]
/// The default body of [`VisitMut::visit_variant_mut`].
pub fn visit_variant_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Variant) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    v.visit_ident_mut(&mut i.ident);
    v.visit_fields_mut(&mut i.fields);
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_file_mut`].
pub fn visit_file_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut File) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    for item in &mut i.items {
        v.visit_item_mut(item);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_item_mut`].
pub fn visit_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Item) {
    // A struct, enum or union keeps its attributes in its DeriveInput too:
    // visit that copy once, then keep the item's copy for emission in step.
    if matches!(&i.kind, ItemKind::Derive(_)) {
        v.visit_item_kind_mut(&mut i.kind);
        if let ItemKind::Derive(d) = &i.kind {
            i.attrs = d.attrs.clone();
        }
        return;
    }
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    v.visit_item_kind_mut(&mut i.kind);
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_item_kind_mut`].
pub fn visit_item_kind_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ItemKind) {
    match i {
        ItemKind::Use(tree) => v.visit_use_tree_mut(tree),
        ItemKind::Mod(m) => v.visit_mod_item_mut(m),
        ItemKind::ExternCrate(e) => v.visit_extern_crate_mut(e),
        ItemKind::ForeignMod(f) => v.visit_foreign_mod_mut(f),
        ItemKind::Fn(f) => v.visit_item_fn_mut(f),
        ItemKind::Trait(t) => v.visit_item_trait_mut(t),
        ItemKind::TraitAlias(t) => v.visit_trait_alias_mut(t),
        ItemKind::Impl(block) => v.visit_item_impl_mut(block),
        ItemKind::Type(t) => v.visit_type_item_mut(t),
        ItemKind::Const(c) => v.visit_const_item_mut(c),
        ItemKind::Static(s) => v.visit_static_item_mut(s),
        ItemKind::Macro(m) => v.visit_macro_item_mut(m),
        ItemKind::Macro2(m) => v.visit_macro2_item_mut(m),
        ItemKind::Derive(d) => v.visit_derive_input_mut(d),
        ItemKind::Verbatim(_) => {}
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_item_fn_mut`].
pub fn visit_item_fn_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut FnItem) {
    v.visit_signature_mut(&mut i.sig);
    v.visit_fn_body_mut(&mut i.body);
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_fn_body_mut`].
///
/// The block is parsed, walked and written back only when the walk changed
/// its tokens; a body that does not parse keeps its tokens untouched.
pub fn visit_fn_body_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut FnBody) {
    let FnBody::Block(group) = i else {
        return;
    };
    let Ok(mut block) = crate::expr::parse_block(TokenTree::Group(group.clone()).into()) else {
        return;
    };
    let Some(before) = block_stream(&block) else {
        return;
    };
    v.visit_block_mut(&mut block);
    let Some(after) = block_stream(&block) else {
        return;
    };
    if before.to_string() != after.to_string() {
        let span = group.span();
        let mut group_new = Group::new(Delimiter::Brace, after);
        group_new.set_span(span);
        *group = group_new;
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_signature_mut`].
pub fn visit_signature_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Signature) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_generics_mut(&mut i.generics);
    for arg in &mut i.inputs {
        v.visit_fn_arg_mut(arg);
    }
    if let Some(variadic) = &mut i.variadic {
        v.visit_variadic_mut(variadic);
    }
    v.visit_return_type_mut(i.output.as_mut());
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_fn_arg_mut`].
pub fn visit_fn_arg_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut FnArg) {
    match i {
        FnArg::Receiver(receiver) => v.visit_receiver_mut(receiver),
        FnArg::Typed(arg) => v.visit_pat_type_mut(arg),
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_variadic_mut`].
pub fn visit_variadic_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Variadic) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_receiver_mut`].
pub fn visit_receiver_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Receiver) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    if let Some((_, Some(lifetime))) = &mut i.reference {
        v.visit_lifetime_mut(lifetime);
    }
    if let Some(ty) = &mut i.ty {
        v.visit_type_mut(ty);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_pat_type_mut`].
pub fn visit_pat_type_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut TypedArg) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    // The pattern is kept twice: parsed, and as written for emission.
    let before = crate::emit::pat_tokens(&i.pat).to_string();
    v.visit_pat_mut(&mut i.pat);
    let after = crate::emit::pat_tokens(&i.pat);
    if after.to_string() != before {
        i.pat_tokens = after;
    }
    // The type is kept twice as well: parsed, and as written for emission.
    let before = crate::emit::type_tokens(&i.ty).to_string();
    v.visit_type_mut(&mut i.ty);
    let after = crate::emit::type_tokens(&i.ty);
    if after.to_string() != before {
        i.ty_tokens = after;
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_return_type_mut`].
pub fn visit_return_type_mut<V: VisitMut + ?Sized>(v: &mut V, i: Option<&mut Type>) {
    if let Some(ty) = i {
        v.visit_type_mut(ty);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_item_impl_mut`].
pub fn visit_item_impl_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ImplItem) {
    v.visit_generics_mut(&mut i.generics);
    if let Some(trait_) = &mut i.trait_ {
        v.visit_type_mut(trait_);
    }
    v.visit_type_mut(&mut i.self_ty);
    for item in &mut i.items {
        v.visit_impl_item_mut(item);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_impl_item_mut`].
pub fn visit_impl_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Item) {
    if let ItemKind::Fn(f) = &mut i.kind {
        for attr in &mut i.attrs {
            v.visit_attribute_mut(attr);
        }
        v.visit_impl_item_fn_mut(f);
    } else {
        v.visit_item_mut(i);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_impl_item_fn_mut`].
pub fn visit_impl_item_fn_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut FnItem) {
    v.visit_signature_mut(&mut i.sig);
    v.visit_fn_body_mut(&mut i.body);
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_item_trait_mut`].
pub fn visit_item_trait_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut TraitItem) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_generics_mut(&mut i.generics);
    for supertrait in &mut i.supertraits {
        v.visit_type_mut(supertrait);
    }
    for item in &mut i.items {
        v.visit_trait_item_mut(item);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_trait_item_mut`].
pub fn visit_trait_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Item) {
    v.visit_item_mut(i);
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_trait_alias_mut`].
pub fn visit_trait_alias_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut TraitAlias) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_generics_mut(&mut i.generics);
    for bound in &mut i.bounds {
        v.visit_type_mut(bound);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_mod_item_mut`].
pub fn visit_mod_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ModItem) {
    v.visit_ident_mut(&mut i.ident);
    if let crate::item::ModContent::Inline(items) = &mut i.content {
        for item in items {
            v.visit_item_mut(item);
        }
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_use_tree_mut`].
pub fn visit_use_tree_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut UseTree) {
    use crate::item::UseKind;
    match &mut i.kind {
        UseKind::Path(path) | UseKind::Glob(path) => {
            for segment in &mut path.segments {
                v.visit_ident_mut(segment);
            }
        }
        UseKind::Rename { path, alias } => {
            for segment in &mut path.segments {
                v.visit_ident_mut(segment);
            }
            v.visit_ident_mut(alias);
        }
        UseKind::SelfAlias { path, alias } => {
            for segment in &mut path.segments {
                v.visit_ident_mut(segment);
            }
            if let Some(alias) = alias {
                v.visit_ident_mut(alias);
            }
        }
        UseKind::Group { path, trees } => {
            for segment in &mut path.segments {
                v.visit_ident_mut(segment);
            }
            for tree in trees {
                v.visit_use_tree_mut(tree);
            }
        }
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_extern_crate_mut`].
pub fn visit_extern_crate_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ExternCrate) {
    v.visit_ident_mut(&mut i.ident);
    if let Some(rename) = &mut i.rename {
        v.visit_ident_mut(rename);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_foreign_mod_mut`].
pub fn visit_foreign_mod_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ForeignMod) {
    for item in &mut i.items {
        v.visit_foreign_item_mut(item);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_foreign_item_mut`].
pub fn visit_foreign_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ForeignItem) {
    use crate::item::ForeignItemKind;
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    match &mut i.kind {
        ForeignItemKind::Fn(f) => v.visit_item_fn_mut(f),
        ForeignItemKind::Static(s) => v.visit_static_item_mut(s),
        ForeignItemKind::Type(t) => v.visit_type_item_mut(t),
        ForeignItemKind::Macro(m) => v.visit_macro_item_mut(m),
        ForeignItemKind::Verbatim(_) => {}
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_type_item_mut`].
pub fn visit_type_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut TypeItem) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_generics_mut(&mut i.generics);
    for bound in &mut i.bounds {
        v.visit_type_mut(bound);
    }
    if let Some(ty) = &mut i.ty {
        v.visit_type_mut(ty);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_const_item_mut`].
pub fn visit_const_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ConstItem) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_type_mut(&mut i.ty);
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_static_item_mut`].
pub fn visit_static_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut StaticItem) {
    v.visit_ident_mut(&mut i.ident);
    v.visit_type_mut(&mut i.ty);
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_macro_item_mut`].
pub fn visit_macro_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut MacroItem) {
    v.visit_path_mut(&mut i.path);
    if let Some(ident) = &mut i.ident {
        v.visit_ident_mut(ident);
    }
}

#[cfg(feature = "item")]
/// The default body of [`VisitMut::visit_macro2_item_mut`].
pub fn visit_macro2_item_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Macro2Item) {
    v.visit_ident_mut(&mut i.ident);
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_expr_mut`].
pub fn visit_expr_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Expr) {
    match i {
        Expr::Lit(_) | Expr::Infer { .. } => {}
        Expr::Path(path) => v.visit_path_mut(path),
        Expr::Macro { path, .. } => v.visit_path_mut(path),
        Expr::Unary { expr, .. }
        | Expr::Try { expr, .. }
        | Expr::Await { expr, .. }
        | Expr::Borrow { expr, .. }
        | Expr::RawAddr { expr, .. }
        | Expr::Paren { expr, .. }
        | Expr::Group { expr, .. }
        | Expr::TryBlock { expr, .. }
        | Expr::Unsafe { expr, .. }
        | Expr::Async { expr, .. } => v.visit_expr_mut(expr),
        Expr::Labeled { label, expr } => {
            v.visit_label_mut(label);
            v.visit_expr_mut(expr);
        }
        Expr::Binary { left, right, .. } | Expr::Assign { left, right, .. } => {
            v.visit_expr_mut(left);
            v.visit_expr_mut(right);
        }
        Expr::Cast { expr, ty, .. } => {
            v.visit_expr_mut(expr);
            v.visit_type_mut(ty);
        }
        Expr::Range { start, end, .. } => {
            if let Some(start) = start {
                v.visit_expr_mut(start);
            }
            if let Some(end) = end {
                v.visit_expr_mut(end);
            }
        }
        Expr::Call { func, args, .. } => {
            v.visit_expr_mut(func);
            for arg in args {
                v.visit_expr_mut(arg);
            }
        }
        Expr::MethodCall {
            recv,
            method,
            turbofish,
            args,
            ..
        } => {
            v.visit_expr_mut(recv);
            v.visit_ident_mut(method);
            v.visit_path_arguments_mut(turbofish);
            for arg in args {
                v.visit_expr_mut(arg);
            }
        }
        Expr::Field { base, member, .. } => {
            v.visit_expr_mut(base);
            v.visit_member_mut(member);
        }
        Expr::Index { base, index, .. } => {
            v.visit_expr_mut(base);
            v.visit_expr_mut(index);
        }
        Expr::Tuple { elems, .. } | Expr::Array { elems, .. } => {
            for elem in elems {
                v.visit_expr_mut(elem);
            }
        }
        Expr::Repeat { elem, len, .. } => {
            v.visit_expr_mut(elem);
            v.visit_expr_mut(len);
        }
        Expr::Struct {
            path, fields, rest, ..
        } => {
            v.visit_path_mut(path);
            for field in fields {
                v.visit_struct_field_mut(field);
            }
            if let Some(rest) = rest {
                v.visit_expr_mut(rest);
            }
        }
        Expr::Block(block) => v.visit_block_mut(block),
        Expr::Closure {
            binder,
            params,
            output,
            body,
            ..
        } => {
            if let Some(binder) = binder {
                v.visit_bound_lifetimes_mut(binder);
            }
            for param in params {
                v.visit_closure_param_mut(param);
            }
            if let Some(output) = output {
                v.visit_type_mut(output);
            }
            v.visit_expr_mut(body);
        }
        Expr::If {
            cond, then, else_, ..
        } => {
            v.visit_cond_mut(cond);
            v.visit_block_mut(then);
            if let Some(else_) = else_ {
                v.visit_expr_mut(else_);
            }
        }
        Expr::Match { expr, arms, .. } => {
            v.visit_expr_mut(expr);
            for arm in arms {
                v.visit_match_arm_mut(arm);
            }
        }
        Expr::Loop { label, body, .. } => {
            if let Some(label) = label {
                v.visit_label_mut(label);
            }
            v.visit_block_mut(body);
        }
        Expr::While {
            label, cond, body, ..
        } => {
            if let Some(label) = label {
                v.visit_label_mut(label);
            }
            v.visit_cond_mut(cond);
            v.visit_block_mut(body);
        }
        Expr::For {
            label,
            pat,
            expr,
            body,
            ..
        } => {
            if let Some(label) = label {
                v.visit_label_mut(label);
            }
            visit_pattern_tokens_mut(v, pat);
            v.visit_expr_mut(expr);
            v.visit_block_mut(body);
        }
        Expr::Return { expr, .. } => {
            if let Some(expr) = expr {
                v.visit_expr_mut(expr);
            }
        }
        Expr::Become { expr, .. } => v.visit_expr_mut(expr),
        Expr::Break { label, expr, .. } => {
            if let Some(label) = label {
                v.visit_ident_mut(label);
            }
            if let Some(expr) = expr {
                v.visit_expr_mut(expr);
            }
        }
        Expr::Continue { label, .. } => {
            if let Some(label) = label {
                v.visit_ident_mut(label);
            }
        }
        Expr::Yield { expr, .. } => {
            if let Some(expr) = expr {
                v.visit_expr_mut(expr);
            }
        }
        Expr::ConstBlock { block, .. } => v.visit_block_mut(block),
        Expr::Attributed { attrs, expr } => {
            for attr in attrs {
                v.visit_attribute_mut(attr);
            }
            v.visit_expr_mut(expr);
        }
        Expr::Opaque(_) => {}
    }
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_block_mut`].
pub fn visit_block_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Block) {
    for stmt in &mut i.stmts {
        v.visit_stmt_mut(stmt);
    }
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
/// The default body of [`VisitMut::visit_stmt_mut`].
pub fn visit_stmt_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Stmt) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    v.visit_stmt_kind_mut(&mut i.kind);
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_stmt_kind_mut`].
pub fn visit_stmt_kind_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut StmtKind) {
    match i {
        StmtKind::Expr(expr) => v.visit_expr_mut(expr),
        StmtKind::Let {
            pat,
            ty,
            expr,
            else_,
        } => {
            visit_pattern_tokens_mut(v, pat);
            if let Some((_, ty)) = ty {
                v.visit_type_mut(ty);
            }
            if let Some(expr) = expr {
                v.visit_expr_mut(expr);
            }
            if let Some(else_) = else_ {
                v.visit_block_mut(else_);
            }
        }
        StmtKind::Item(tokens) => visit_item_tokens_mut(v, tokens),
        StmtKind::Empty => {}
    }
}

/// Visit a pattern kept as raw tokens and write it back when it changed.
#[cfg(feature = "expr")]
fn visit_pattern_tokens_mut<V: VisitMut + ?Sized>(v: &mut V, tokens: &mut TokenStream) {
    #[cfg(feature = "pat")]
    {
        let Ok(mut pat) = crate::pat::parse_pattern(tokens.clone()) else {
            return;
        };
        let before = crate::emit::pat_tokens(&pat).to_string();
        v.visit_pat_mut(&mut pat);
        let after = crate::emit::pat_tokens(&pat);
        if after.to_string() != before {
            *tokens = after;
        }
    }
    #[cfg(not(feature = "pat"))]
    let _ = (v, tokens);
}

/// Visit an item kept as raw tokens and write it back when it changed.
#[cfg(feature = "expr")]
fn visit_item_tokens_mut<V: VisitMut + ?Sized>(v: &mut V, tokens: &mut TokenStream) {
    #[cfg(feature = "item")]
    {
        let Ok(mut item) = crate::item::parse_item_stream(tokens.clone()) else {
            return;
        };
        let before = crate::emit::item_tokens(&item).to_string();
        v.visit_item_mut(&mut item);
        let after = crate::emit::item_tokens(&item);
        if after.to_string() != before {
            *tokens = after;
        }
    }
    #[cfg(not(feature = "item"))]
    let _ = (v, tokens);
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_cond_mut`].
pub fn visit_cond_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Cond) {
    match i {
        Cond::Expr(expr) => v.visit_expr_mut(expr),
        Cond::Let { pat, expr, .. } => {
            visit_pattern_tokens_mut(v, pat);
            v.visit_expr_mut(expr);
        }
        Cond::Chain(conds) => {
            for cond in conds {
                v.visit_cond_mut(cond);
            }
        }
    }
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_match_arm_mut`].
pub fn visit_match_arm_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut MatchArm) {
    visit_pattern_tokens_mut(v, &mut i.pat);
    if let Some(guard) = &mut i.guard {
        v.visit_cond_mut(guard);
    }
    v.visit_expr_mut(&mut i.body);
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_struct_field_mut`].
pub fn visit_struct_field_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut StructField) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    v.visit_member_mut(&mut i.member);
    v.visit_expr_mut(&mut i.expr);
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_closure_param_mut`].
pub fn visit_closure_param_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut ClosureParam) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    visit_pattern_tokens_mut(v, &mut i.pat);
    if let Some((_, ty)) = &mut i.ty {
        v.visit_type_mut(ty);
    }
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_member_mut`].
pub fn visit_member_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Member) {
    if let Member::Named(ident) = i {
        v.visit_ident_mut(ident);
    }
}

#[cfg(feature = "expr")]
/// The default body of [`VisitMut::visit_label_mut`].
pub fn visit_label_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Label) {
    v.visit_ident_mut(&mut i.name);
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_pat_mut`].
pub fn visit_pat_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Pat) {
    match &mut i.kind {
        PatKind::Wildcard | PatKind::Rest | PatKind::Lit(_) | PatKind::Opaque(_) => {}
        PatKind::Ident(binding) => v.visit_pat_ident_mut(binding),
        PatKind::Path(path) => v.visit_path_mut(path),
        PatKind::Struct(p) => v.visit_pat_struct_mut(p),
        PatKind::TupleStruct(p) => v.visit_pat_tuple_struct_mut(p),
        PatKind::Tuple(pats) | PatKind::Slice(pats) | PatKind::Or { cases: pats, .. } => {
            for pat in pats {
                v.visit_pat_mut(pat);
            }
        }
        PatKind::Grouped(pat) => v.visit_pat_mut(pat),
        PatKind::Type(t) => v.visit_type_pat_mut(t),
        PatKind::Ref(p) => v.visit_ref_pat_mut(p),
        PatKind::Range(p) => v.visit_pat_range_mut(p),
        PatKind::Macro(p) => v.visit_pat_macro_mut(p),
    }
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_pat_ident_mut`].
pub fn visit_pat_ident_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut PatBinding) {
    v.visit_ident_mut(&mut i.ident);
    if let Some(subpat) = &mut i.subpat {
        v.visit_pat_mut(subpat);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_ref_pat_mut`].
pub fn visit_ref_pat_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut RefPat) {
    v.visit_pat_mut(&mut i.pat);
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_pat_struct_mut`].
pub fn visit_pat_struct_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut StructPat) {
    v.visit_path_mut(&mut i.path);
    for field in &mut i.fields {
        v.visit_field_pat_mut(field);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_field_pat_mut`].
pub fn visit_field_pat_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut FieldPat) {
    for attr in &mut i.attrs {
        v.visit_attribute_mut(attr);
    }
    match &mut i.kind {
        FieldPatKind::Field { member, pat, .. } => {
            v.visit_member_mut(member);
            v.visit_pat_mut(pat);
        }
        FieldPatKind::Shorthand(binding) => v.visit_pat_ident_mut(binding),
    }
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_pat_tuple_struct_mut`].
pub fn visit_pat_tuple_struct_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut TupleStructPat) {
    v.visit_path_mut(&mut i.path);
    for pat in &mut i.fields {
        v.visit_pat_mut(pat);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_pat_range_mut`].
pub fn visit_pat_range_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut RangePat) {
    if let Some(start) = &mut i.start {
        v.visit_pat_mut(start);
    }
    if let Some(end) = &mut i.end {
        v.visit_pat_mut(end);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_pat_macro_mut`].
pub fn visit_pat_macro_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut MacroPat) {
    v.visit_path_mut(&mut i.path);
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_type_pat_mut`].
pub fn visit_type_pat_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut TypePat) {
    v.visit_pat_mut(&mut i.pat);
    v.visit_type_mut(&mut i.ty);
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_pat_with_guard_mut`].
pub fn visit_pat_with_guard_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut PatWithGuard) {
    v.visit_pat_mut(&mut i.pat);
    if let Some(guard) = &mut i.guard {
        v.visit_guard_mut(guard);
    }
}

#[cfg(feature = "pat")]
/// The default body of [`VisitMut::visit_guard_mut`].
pub fn visit_guard_mut<V: VisitMut + ?Sized>(v: &mut V, i: &mut Guard) {
    let Ok(mut expr) = crate::expr::parse_expr(i.expr.clone()) else {
        return;
    };
    let before = crate::emit::expr_tokens(&expr).to_string();
    v.visit_expr_mut(&mut expr);
    let after = crate::emit::expr_tokens(&expr);
    if after.to_string() != before {
        i.expr = after;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "types")]
    struct ReplaceU8;

    #[cfg(feature = "types")]
    impl VisitMut for ReplaceU8 {
        fn visit_type_mut(&mut self, i: &mut Type) {
            if let Type::Path(path) = i {
                if path.segments.last().is_some_and(|s| s.ident == "u8") {
                    *i = crate::ty::parse_type("u32".parse().unwrap()).unwrap();
                    return;
                }
            }
            visit_type_mut(self, i);
        }
    }

    #[cfg(feature = "types")]
    #[test]
    fn rewrites_a_type_in_place() {
        let mut ty = crate::ty::parse_type("&'a Vec<u8>".parse().unwrap()).unwrap();
        ReplaceU8.visit_type_mut(&mut ty);
        assert_eq!(
            crate::emit::type_tokens(&ty).to_string(),
            "& 'a Vec < u32 >"
        );

        // The walk descends into a group node.
        let mut ty = Type::Group {
            span: Span::call_site(),
            elem: Box::new(crate::ty::parse_type("&'a u8".parse().unwrap()).unwrap()),
        };
        ReplaceU8.visit_type_mut(&mut ty);
        assert_eq!(crate::emit::type_tokens(&ty).to_string(), "& 'a u32");
    }

    #[cfg(feature = "types")]
    struct RenameFnArg;

    #[cfg(feature = "types")]
    impl VisitMut for RenameFnArg {
        fn visit_bare_fn_arg_mut(&mut self, i: &mut BareFnArg) {
            if let Some(name) = &mut i.name {
                *name = Ident::new("renamed", name.span());
            }
            visit_bare_fn_arg_mut(self, i);
        }
    }

    #[cfg(feature = "types")]
    #[test]
    fn rewrites_a_named_fn_pointer_argument() {
        let mut ty = crate::ty::parse_type("fn(x: u8)".parse().unwrap()).unwrap();
        RenameFnArg.visit_type_mut(&mut ty);
        assert_eq!(
            crate::emit::type_tokens(&ty).to_string(),
            "fn (renamed : u8)"
        );
    }

    #[cfg(feature = "expr")]
    struct RenameLabels;

    #[cfg(feature = "expr")]
    impl VisitMut for RenameLabels {
        fn visit_label_mut(&mut self, i: &mut Label) {
            i.name = Ident::new("z", i.name.span());
        }
    }

    #[cfg(feature = "expr")]
    #[test]
    fn rewrites_labels() {
        let mut expr =
            crate::expr::parse_expr("'a: loop { 'b: while x {} }".parse().unwrap()).unwrap();
        RenameLabels.visit_expr_mut(&mut expr);
        let text = crate::emit::expr_tokens(&expr).to_string();
        assert!(text.contains("'z : loop"), "{text}");
        assert!(text.contains("'z : while"), "{text}");
    }

    #[cfg(feature = "item")]
    struct RenameLifetime;

    #[cfg(feature = "item")]
    impl VisitMut for RenameLifetime {
        fn visit_lifetime_mut(&mut self, i: &mut Ident) {
            if i == "a" {
                *i = Ident::new("renamed", i.span());
            }
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn rewrites_a_lifetime_in_a_function_body() {
        let mut item = crate::item::parse_item_stream(
            "fn f() { let x: &'a u8 = &y; fn inner(w: &'a u8) {} }"
                .parse()
                .unwrap(),
        )
        .unwrap();
        RenameLifetime.visit_item_mut(&mut item);
        let text = crate::emit::item_tokens(&item).to_string();
        assert_eq!(text.matches("'renamed").count(), 2, "{text}");
        assert!(!text.contains("'a"), "{text}");
    }

    #[cfg(feature = "item")]
    struct RenameBinding;

    #[cfg(feature = "item")]
    impl VisitMut for RenameBinding {
        fn visit_ident_mut(&mut self, i: &mut Ident) {
            if i == "x" {
                *i = Ident::new("renamed", i.span());
            }
        }
    }

    #[cfg(feature = "item")]
    #[test]
    fn rewrites_a_pattern_in_a_function_body() {
        let mut item =
            crate::item::parse_item_stream("fn f() { let x @ Some(_) = y; }".parse().unwrap())
                .unwrap();
        RenameBinding.visit_item_mut(&mut item);
        let text = crate::emit::item_tokens(&item).to_string();
        assert!(text.contains("renamed @ Some"), "{text}");
    }

    struct NoOp;

    impl VisitMut for NoOp {}

    #[test]
    fn a_no_op_walk_keeps_an_attribute_as_written() {
        let all = crate::token_vec("#![a(b)] #[f(g(h),)]".parse().unwrap());
        let mut attrs = crate::attrs::attributes(&mut all.as_slice()).unwrap();
        let before: Vec<_> = attrs
            .iter()
            .map(|attr| {
                (
                    attr.tokens().to_string(),
                    format!("{:?}", attr.span()),
                    format!("{:?}", attr.close_span()),
                )
            })
            .collect();
        for attr in &mut attrs {
            NoOp.visit_attribute_mut(attr);
        }
        let after: Vec<_> = attrs
            .iter()
            .map(|attr| {
                (
                    attr.tokens().to_string(),
                    format!("{:?}", attr.span()),
                    format!("{:?}", attr.close_span()),
                )
            })
            .collect();
        assert_eq!(before, after);
        assert!(after[0].0.starts_with("#!"), "{:?}", after[0].0);
    }

    #[cfg(feature = "item")]
    #[test]
    fn rewrites_a_files_items() {
        let mut file = crate::item::parse_file("fn f(x: u8) {}".parse().unwrap()).unwrap();
        RenameBinding.visit_file_mut(&mut file);
        let text = crate::emit::item_tokens(&file.items[0]).to_string();
        assert!(text.contains("renamed"), "{text}");
    }

    #[cfg(feature = "item")]
    #[test]
    fn rewrites_a_fn_arg_pattern() {
        let mut item = crate::item::parse_item_stream("fn f(x: u8) {}".parse().unwrap()).unwrap();
        RenameBinding.visit_item_mut(&mut item);
        let text = crate::emit::item_tokens(&item).to_string();
        assert!(text.contains("fn f (renamed : u8)"), "{text}");
    }

    #[cfg(feature = "item")]
    #[test]
    fn an_unparsed_function_body_keeps_its_tokens() {
        let mut item = crate::item::parse_item_stream("fn f() { a b }".parse().unwrap()).unwrap();
        let before = crate::emit::item_tokens(&item).to_string();
        RenameLifetime.visit_item_mut(&mut item);
        assert_eq!(crate::emit::item_tokens(&item).to_string(), before);
    }
}
