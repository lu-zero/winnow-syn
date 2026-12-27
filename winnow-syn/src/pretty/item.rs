use crate::item::{
    Abi, ConstItem, ExternCrate, FnArg, FnBody, FnItem, ForeignItem, ForeignItemKind, ForeignMod,
    ImplItem, Item, ItemKind, Macro2Item, MacroItem, ModContent, ModItem, Receiver, Safety,
    Signature, StaticItem, TraitAlias, TraitItem, TypeItem, UseKind, UsePath, UseTree, Variadic,
};
use crate::ty::Type;
use proc_macro2::TokenTree;

use super::attr::{leading_attrs, outer_attrs};
use super::data::{derive_body, visibility};
use super::generics::{
    generic_params, where_clause_for_body, where_clause_oneline, where_clause_oneline_semi,
    where_clause_semi,
};
use super::mac::{mac, requires_semi};
use super::pat::pat;
use super::token::{ident, token_literal, token_stream, token_tree};
use super::ty::ty;
use super::{delimited, Pretty, Printer, INDENT};

pub(crate) fn item(printer: &mut Printer, value: &Item) {
    leading_attrs(printer, &value.attrs);
    visibility(printer, &value.vis);
    if value.defaultness.is_some() {
        printer.word("default ");
    }
    match &value.kind {
        ItemKind::Use(tree) => {
            printer.word("use ");
            use_tree(printer, tree);
            printer.word(";");
            printer.hardbreak();
        }
        ItemKind::Mod(value) => mod_item(printer, value),
        ItemKind::ExternCrate(value) => extern_crate(printer, value),
        ItemKind::ForeignMod(value) => foreign_mod(printer, value),
        ItemKind::Fn(value) => fn_item(printer, value),
        ItemKind::Trait(value) => trait_item(printer, value),
        ItemKind::TraitAlias(value) => trait_alias(printer, value),
        ItemKind::Impl(value) => impl_item(printer, value),
        ItemKind::Type(value) => type_item(printer, value),
        ItemKind::Const(value) => const_item(printer, value),
        ItemKind::Static(value) => static_item(printer, value),
        ItemKind::Macro(value) => {
            macro_item(printer, value);
            printer.hardbreak();
        }
        ItemKind::Macro2(value) => macro2_item(printer, value),
        ItemKind::Derive(value) => derive_body(printer, value),
        ItemKind::Verbatim(tokens) => {
            token_stream(printer, tokens);
            printer.hardbreak();
        }
    }
}

fn use_path(printer: &mut Printer, value: &UsePath) {
    if value.leading_colon {
        printer.word("::");
    }
    for (index, segment) in value.segments.iter().enumerate() {
        if index > 0 {
            printer.word("::");
        }
        ident(printer, segment);
    }
}

pub(crate) fn use_tree(printer: &mut Printer, value: &UseTree) {
    match &value.kind {
        UseKind::Path(path) => use_path(printer, path),
        UseKind::Glob(path) => {
            use_path(printer, path);
            if !path.segments.is_empty() || path.leading_colon {
                printer.word("::");
            }
            printer.word("*");
        }
        UseKind::Rename { path, alias } => {
            use_path(printer, path);
            printer.word(" as ");
            ident(printer, alias);
        }
        UseKind::SelfAlias { path, alias } => {
            use_path(printer, path);
            if !path.segments.is_empty() || path.leading_colon {
                printer.word("::");
            }
            printer.word("self");
            if let Some(alias) = alias {
                printer.word(" as ");
                ident(printer, alias);
            }
        }
        UseKind::Group { path, trees } => {
            use_path(printer, path);
            if !path.segments.is_empty() || path.leading_colon {
                printer.word("::");
            }
            printer.word("{");
            printer.cbox(INDENT);
            printer.zerobreak();
            printer.ibox(0);
            for item in delimited(trees.iter()) {
                use_tree(printer, item.value);
                if !item.is_last {
                    printer.word(",");
                    printer.space();
                }
            }
            printer.end();
            printer.trailing_comma(true);
            printer.offset(-INDENT);
            printer.word("}");
            printer.end();
        }
    }
}

fn mod_item(printer: &mut Printer, value: &ModItem) {
    printer.cbox(INDENT);
    printer.word("mod ");
    ident(printer, &value.ident);
    match &value.content {
        ModContent::Inline(items) => {
            printer.word(" {");
            printer.hardbreak_if_nonempty();
            for item in items {
                self::item(printer, item);
            }
            printer.offset(-INDENT);
            printer.end();
            printer.word("}");
        }
        ModContent::File => {
            printer.word(";");
            printer.end();
        }
    }
    printer.hardbreak();
}

fn extern_crate(printer: &mut Printer, value: &ExternCrate) {
    printer.word("extern crate ");
    ident(printer, &value.ident);
    if let Some(rename) = &value.rename {
        printer.word(" as ");
        ident(printer, rename);
    }
    printer.word(";");
    printer.hardbreak();
}

fn foreign_mod(printer: &mut Printer, value: &ForeignMod) {
    printer.cbox(INDENT);
    if value.unsafety.is_some() {
        printer.word("unsafe ");
    }
    printer.word("extern");
    if let Some(abi) = &value.abi {
        printer.word(" ");
        token_literal(printer, abi);
    }
    printer.nbsp();
    printer.word("{");
    printer.hardbreak_if_nonempty();
    for item in &value.items {
        foreign_item(printer, item);
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
    printer.hardbreak();
}

pub(crate) fn foreign_item(printer: &mut Printer, value: &ForeignItem) {
    leading_attrs(printer, &value.attrs);
    visibility(printer, &value.vis);
    match &value.kind {
        ForeignItemKind::Fn(value) => {
            printer.cbox(INDENT);
            signature(printer, &value.sig);
            where_clause_semi(printer, value.sig.generics.where_clause.as_ref());
            printer.end();
            printer.hardbreak();
        }
        ForeignItemKind::Static(value) => {
            printer.cbox(0);
            static_item_body(printer, value);
            printer.word(";");
            printer.end();
            printer.hardbreak();
        }
        ForeignItemKind::Type(value) => {
            printer.cbox(0);
            printer.word("type ");
            ident(printer, &value.ident);
            generic_params(printer, &value.generics);
            type_bounds(printer, &value.bounds);
            if let Some(ty_) = &value.ty {
                printer.word(" = ");
                printer.neverbreak();
                ty(printer, ty_);
            }
            where_clause_semi(printer, value.generics.where_clause.as_ref());
            printer.end();
            printer.hardbreak();
        }
        ForeignItemKind::Macro(value) => {
            macro_item(printer, value);
            printer.hardbreak();
        }
        ForeignItemKind::Verbatim(tokens) => {
            token_stream(printer, tokens);
            printer.hardbreak();
        }
    }
}

fn fn_item(printer: &mut Printer, value: &FnItem) {
    printer.cbox(INDENT);
    signature(printer, &value.sig);
    match &value.body {
        FnBody::Block(group) => {
            where_clause_for_body(printer, value.sig.generics.where_clause.as_ref());
            match crate::expr::parse_block(TokenTree::Group(group.clone()).into()) {
                Ok(block) => {
                    printer.word("{");
                    printer.hardbreak_if_nonempty();
                    for (index, stmt) in block.stmts.iter().enumerate() {
                        super::expr::stmt(printer, stmt, index + 1 == block.stmts.len());
                    }
                    printer.offset(-INDENT);
                    printer.end();
                    printer.word("}");
                }
                Err(_) => {
                    token_tree(printer, &TokenTree::Group(group.clone()));
                    printer.end();
                }
            }
        }
        FnBody::Semicolon => {
            where_clause_semi(printer, value.sig.generics.where_clause.as_ref());
            printer.end();
        }
    }
    printer.hardbreak();
}

fn trait_item(printer: &mut Printer, value: &TraitItem) {
    printer.cbox(INDENT);
    if value.unsafety.is_some() {
        printer.word("unsafe ");
    }
    if value.auto.is_some() {
        printer.word("auto ");
    }
    printer.word("trait ");
    ident(printer, &value.ident);
    generic_params(printer, &value.generics);
    for (index, bound) in value.supertraits.iter().enumerate() {
        if index == 0 {
            printer.word(": ");
        } else {
            printer.word(" + ");
        }
        ty(printer, bound);
    }
    where_clause_for_body(printer, value.generics.where_clause.as_ref());
    printer.word("{");
    printer.hardbreak_if_nonempty();
    for item in &value.items {
        self::item(printer, item);
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
    printer.hardbreak();
}

fn trait_alias(printer: &mut Printer, value: &TraitAlias) {
    printer.cbox(INDENT);
    printer.word("trait ");
    ident(printer, &value.ident);
    generic_params(printer, &value.generics);
    printer.word(" = ");
    printer.neverbreak();
    for (index, bound) in value.bounds.iter().enumerate() {
        if index > 0 {
            printer.space();
            printer.word("+ ");
        }
        ty(printer, bound);
    }
    where_clause_semi(printer, value.generics.where_clause.as_ref());
    printer.end();
    printer.hardbreak();
}

fn impl_item(printer: &mut Printer, value: &ImplItem) {
    printer.cbox(INDENT);
    printer.ibox(-INDENT);
    printer.cbox(INDENT);
    if value.unsafety.is_some() {
        printer.word("unsafe ");
    }
    printer.word("impl");
    generic_params(printer, &value.generics);
    printer.end();
    printer.nbsp();
    if value.negative.is_some() {
        printer.word("!");
    }
    if let Some(trait_) = &value.trait_ {
        ty(printer, trait_);
        printer.space();
        printer.word("for ");
    }
    ty(printer, &value.self_ty);
    printer.end();
    where_clause_for_body(printer, value.generics.where_clause.as_ref());
    printer.word("{");
    printer.hardbreak_if_nonempty();
    for item in &value.items {
        self::item(printer, item);
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word("}");
    printer.hardbreak();
}

fn type_item(printer: &mut Printer, value: &TypeItem) {
    printer.cbox(INDENT);
    printer.word("type ");
    ident(printer, &value.ident);
    generic_params(printer, &value.generics);
    type_bounds(printer, &value.bounds);
    if let Some(ty_) = &value.ty {
        if value.late_where {
            printer.word(" = ");
            printer.neverbreak();
            printer.ibox(-INDENT);
            ty(printer, ty_);
            printer.end();
            where_clause_oneline_semi(printer, value.generics.where_clause.as_ref());
        } else {
            where_clause_oneline(printer, value.generics.where_clause.as_ref());
            printer.word("= ");
            printer.neverbreak();
            printer.ibox(-INDENT);
            ty(printer, ty_);
            printer.end();
            printer.word(";");
        }
    } else {
        where_clause_oneline_semi(printer, value.generics.where_clause.as_ref());
    }
    printer.end();
    printer.hardbreak();
}

fn type_bounds(printer: &mut Printer, bounds: &[Type]) {
    for (index, bound) in bounds.iter().enumerate() {
        if index == 0 {
            printer.word(": ");
        } else {
            printer.space();
            printer.word("+ ");
        }
        ty(printer, bound);
    }
}

fn const_item(printer: &mut Printer, value: &ConstItem) {
    printer.cbox(0);
    printer.word("const ");
    ident(printer, &value.ident);
    printer.word(": ");
    ty(printer, &value.ty);
    if let Some(expr) = &value.expr {
        printer.word(" = ");
        printer.neverbreak();
        token_stream(printer, expr);
    }
    printer.word(";");
    printer.end();
    printer.hardbreak();
}

fn static_item(printer: &mut Printer, value: &StaticItem) {
    printer.cbox(0);
    static_item_body(printer, value);
    if let Some(expr) = &value.expr {
        printer.word(" = ");
        printer.neverbreak();
        token_stream(printer, expr);
    }
    printer.word(";");
    printer.end();
    printer.hardbreak();
}

fn static_item_body(printer: &mut Printer, value: &StaticItem) {
    safety(printer, value.safety);
    printer.word("static ");
    if value.mutability.is_some() {
        printer.word("mut ");
    }
    ident(printer, &value.ident);
    printer.word(": ");
    ty(printer, &value.ty);
}

fn macro_item(printer: &mut Printer, value: &MacroItem) {
    mac(
        printer,
        &value.path,
        value.ident.as_ref(),
        value.delimiter,
        &value.args,
    );
    if requires_semi(value.delimiter) || value.semicolon {
        printer.word(";");
    }
}

fn macro2_item(printer: &mut Printer, value: &Macro2Item) {
    printer.word("macro ");
    ident(printer, &value.ident);
    if let Some(args) = &value.args {
        token_tree(printer, &TokenTree::Group(args.clone()));
    }
    printer.word(" ");
    token_tree(printer, &TokenTree::Group(value.body.clone()));
    printer.hardbreak();
}

pub(crate) fn signature(printer: &mut Printer, value: &Signature) {
    if value.constness.is_some() {
        printer.word("const ");
    }
    if value.asyncness.is_some() {
        printer.word("async ");
    }
    safety(printer, value.safety);
    abi(printer, value.abi.as_ref());
    printer.word("fn ");
    ident(printer, &value.ident);
    generic_params(printer, &value.generics);
    printer.word("(");
    printer.neverbreak();
    printer.cbox(0);
    printer.zerobreak();
    for item in delimited(value.inputs.iter()) {
        fn_arg(printer, item.value);
        printer.trailing_comma(item.is_last && value.variadic.is_none());
    }
    if let Some(variadic) = &value.variadic {
        self::variadic(printer, variadic);
    }
    printer.offset(-INDENT);
    printer.end();
    printer.word(")");
    printer.cbox(-INDENT);
    if let Some(output) = &value.output {
        printer.word(" -> ");
        ty(printer, output);
    }
    printer.end();
}

fn safety(printer: &mut Printer, value: Option<Safety>) {
    match value {
        Some(Safety::Safe(_)) => printer.word("safe "),
        Some(Safety::Unsafe(_)) => printer.word("unsafe "),
        None => {}
    }
}

fn abi(printer: &mut Printer, value: Option<&Abi>) {
    if let Some(value) = value {
        printer.word("extern");
        if let Some(name) = &value.name {
            printer.word(" ");
            token_literal(printer, name);
        }
        printer.nbsp();
    }
}

fn fn_arg(printer: &mut Printer, value: &FnArg) {
    match value {
        FnArg::Receiver(value) => receiver(printer, value),
        FnArg::Typed(value) => {
            outer_attrs(printer, &value.attrs);
            pat(printer, &value.pat);
            printer.word(": ");
            ty(printer, &value.ty);
        }
    }
}

fn receiver(printer: &mut Printer, value: &Receiver) {
    outer_attrs(printer, &value.attrs);
    if let Some((_, lifetime)) = &value.reference {
        printer.word("&");
        if let Some(lifetime) = lifetime {
            super::token::lifetime(printer, lifetime);
            printer.nbsp();
        }
    }
    if value.mutability.is_some() {
        printer.word("mut ");
    }
    printer.word("self");
    if let Some(ty_) = &value.ty {
        printer.word(": ");
        ty(printer, ty_);
    }
}

fn variadic(printer: &mut Printer, value: &Variadic) {
    outer_attrs(printer, &value.attrs);
    printer.word("...");
    printer.zerobreak();
}

impl Pretty for Item {
    fn pretty(&self, printer: &mut Printer) {
        item(printer, self);
    }
}

impl Pretty for ForeignItem {
    fn pretty(&self, printer: &mut Printer) {
        foreign_item(printer, self);
    }
}

impl Pretty for Signature {
    fn pretty(&self, printer: &mut Printer) {
        signature(printer, self);
    }
}

impl Pretty for UseTree {
    fn pretty(&self, printer: &mut Printer) {
        use_tree(printer, self);
    }
}

impl Pretty for MacroItem {
    fn pretty(&self, printer: &mut Printer) {
        macro_item(printer, self);
        printer.hardbreak();
    }
}

impl Pretty for Macro2Item {
    fn pretty(&self, printer: &mut Printer) {
        macro2_item(printer, self);
    }
}
