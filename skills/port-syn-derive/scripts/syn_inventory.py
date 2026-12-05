#!/usr/bin/env python3
"""Lists what a derive uses from syn, with where each use goes in winnow-syn.

usage: syn_inventory.py DERIVE_CRATE_DIR [--lines]

Reads the crate's Cargo.toml for syn's features and every .rs file under src/.
Each item names the rosetta.md row or section to read. "no counterpart" items
need a copy in the port, as miette-b's and thiserror-b's tokens.rs have.
"""

import re
import sys
import tomllib
from collections import defaultdict
from pathlib import Path

# Item (last path segment, a macro, or a method) -> where it goes.
MAP = {
    "DeriveInput": "derive::derive_input_with_helpers(tokens, &[]) -> DeriveInput",
    "parse_macro_input": "derive::derive_input_with_helpers (Entry point)",
    "Data": "derive::Data", "DataStruct": "derive::Data::Struct(fields)",
    "DataEnum": "derive::Data::Enum(variants)", "DataUnion": "derive::Data::Union(fields)",
    "Fields": "derive::Fields", "FieldsNamed": "derive::Fields::Named(Vec<Field>)",
    "FieldsUnnamed": "derive::Fields::Unnamed(Vec<Field>)", "Field": "derive::Field",
    "Variant": "derive::Variant", "Visibility": "derive::visibility / Field::vis tokens",
    "Generics": "generics::Generics", "GenericParam": "generics::GenericParam",
    "TypeParam": "generics::GenericParam::Type", "LifetimeParam": "generics::GenericParam::Lifetime",
    "ConstParam": "generics::GenericParam::Const", "WhereClause": "generics::WhereClause",
    "WherePredicate": "generics::WherePredicate", "split_for_impl": "emit::generics_for_impl",
    "make_where_clause": "add predicates to generics_for_impl's tokens (Recipes: Where clauses)",
    "type_params": "generics.params filtered on GenericParam::Type",
    "Type": "ty::Type (inspect) / Field::ty_tokens (emit)", "TypePath": "ty::Type::Path(PathType)",
    "Path": "ty::PathType in types, path::Path from path::parse_path", "PathArguments": "ty::PathSegment::args",
    "Attribute": "attrs::Attribute", "Meta": "Attribute::kind() -> MetaKind",
    "MetaList": "MetaKind::List(group)", "MetaNameValue": "MetaKind::Value(tokens)",
    "parse_nested_meta": "attr.parse_args(list(option)) (Recipes: Attribute grammars)",
    "parse_args": "Attribute::parse_args(parser)", "parse_args_with": "Attribute::parse_args(parser)",
    "is_ident": "attr.path == \"name\" / AttrPath::is", "get_ident": "AttrPath::ident",
    "Ident": "proc_macro2::Ident (re-exported)", "unraw": "emit::unraw(&ident.to_string())",
    "IdentExt": "emit::unraw", "LitStr": "attrs::lit_str for the value; no counterpart for the token",
    "LitInt": "no counterpart: copy int_parts from miette-b's tokens.rs",
    "Lit": "no counterpart: match TokenTree::Literal", "Index": "no counterpart: copy miette-b's tokens.rs Index",
    "Member": "no counterpart: copy miette-b's tokens.rs Member", "Expr": "attrs::expr / attrs::opaque keep the tokens",
    "Error": "SpanError, or a port error type (Recipes: Errors)", "Result": "winnow_syn::Result",
    "new_spanned": "SpanError::ranged / error::compile_error_ranged", "combine": "a port error type (Recipes: Errors)",
    "to_compile_error": "error::render(&e).to_compile_error()", "into_compile_error": "error::render(&e).to_compile_error()",
    "Spanned": "error::Spanned; spans differ (Recipes: Spans)", "spanned": "error::Spanned (Recipes: Spans)",
    "parse_quote": "parse_stream(quote!(..), parser) / ty::parse_type", "parse2": "parse_stream(tokens, parser)",
    "parse_str": "parse_stream(text.parse()?, parser)", "Parse": "a fn(&mut Tokens) -> Result<T> grammar",
    "ParseStream": "&mut Tokens<'_>", "Punctuated": "attrs::list(item) -> Vec<T>",
    "Token": "winnow_syn::P(c) / key(input)?.is(\"word\")", "custom_keyword": "key(input)?.is(\"word\")",
    "parenthesized": "attrs::parens(inner)", "bracketed": "match MetaKind::List(group) and its delimiter",
    "braced": "match TokenTree::Group with Delimiter::Brace", "Lookahead1": "input.first() + match, or dispatch!",
    "lookahead1": "input.first() + match, or dispatch!", "peek": "input.first() + match, or winnow::combinator::peek",
    "visit": "no counterpart: walk ty::Type yourself", "Visit": "no counterpart: walk ty::Type yourself",
    "visit_mut": "no counterpart", "fold": "no counterpart",
    "Speculative": "winnow: checkpoint() and reset(), or alt", "fork": "winnow: checkpoint() and reset(), or alt",
    "GenericArgument": "ty::PathSegment::args (Type), path::GenericArg", "AngleBracketedGenericArguments": "ty::PathSegment::args",
    "Lifetime": "Ident without the ' (Type::Lifetime, GenericParam::Lifetime); emit::lifetime_tokens",
    "LitFloat": "no counterpart: match TokenTree::Literal", "LitChar": "attrs::unquote_char",
    "ExprPath": "attrs::expr keeps the tokens; expr::parse_expr parses them", "Stmt": "expr::Stmt (feature expr)",
    "Paren": "Delimiter::Parenthesis on a Group", "Brace": "Delimiter::Brace on a Group",
    "Bracket": "Delimiter::Bracket on a Group", "token": "Token![..] types: winnow_syn::P(c)",
    "End": "winnow::combinator::eof, or input.is_empty()", "Parser": "a winnow Parser; parse_stream(tokens, parser)",
    "Block": "expr::Block (feature expr)", "Item": "item::parse_item (feature item)", "BinOp": "expr (feature expr)",
}

USE = re.compile(r"\buse\s+(?:::)?syn::")
PATH = re.compile(r"\bsyn::((?:\w+::)*\w+)(?!\s*::\s*\{)")
MACRO = re.compile(r"\b(parse_macro_input|parse_quote|parse_quote_spanned|Token|custom_keyword|custom_punctuation"
                   r"|parenthesized|bracketed|braced)!")
METHOD = re.compile(r"\.(parse_nested_meta|parse_args|parse_args_with|split_for_impl|make_where_clause|type_params"
                    r"|new_spanned|combine|to_compile_error|into_compile_error|unraw|is_ident|get_ident|lookahead1)\(")


def use_trees(text):
    """The text after `use syn::` up to its `;`, for every such `use`."""
    for match in USE.finditer(text):
        end = text.find(";", match.end())
        yield match.start(), text[match.end():end]


def leaves(tree):
    """The last segment of every path in a `use` tree, without `self` and globs."""
    names = re.findall(r"(\w+)\s*(?=[,}]|\s+as\b|$)", " ".join(tree.split()))
    return [n for n in names if n not in ("self", "as", "_")]


def item(path):
    """`Fields::Named` is about `Fields`, and `Error::new` about `Error`."""
    segments = path.split("::")
    return next((s for s in segments if s in MAP), segments[-1])


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    crate = Path(sys.argv[1])
    show_lines = "--lines" in sys.argv
    manifest = tomllib.loads((crate / "Cargo.toml").read_text())
    for table in ("dependencies", "build-dependencies"):
        syn = manifest.get(table, {}).get("syn")
        if syn is not None:
            spec = syn if isinstance(syn, dict) else {"version": syn}
            print(f"syn in [{table}]: version {spec.get('version')}, features {spec.get('features', [])},"
                  f" default-features {spec.get('default-features', True)}")
    uses = defaultdict(list)
    for path in sorted(crate.glob("src/**/*.rs")):
        text = path.read_text()
        rel = path.relative_to(crate)
        found = []
        trees = list(use_trees(text))
        for start, tree in trees:
            found += [(n, start) for n in leaves(tree)]
        in_use = [(start, start + len(tree) + 9) for start, tree in trees]
        found += [(item(m.group(1)), m.start()) for m in PATH.finditer(text)
                  if not any(a <= m.start() < b for a, b in in_use)]
        found += [(m.group(1), m.start()) for m in MACRO.finditer(text)]
        found += [(m.group(1), m.start()) for m in METHOD.finditer(text)]
        for name, offset in found:
            uses[name].append(f"{rel}:{text.count(chr(10), 0, offset) + 1}")
    known = sorted((n for n in uses if n in MAP), key=lambda n: -len(uses[n]))
    unknown = sorted((n for n in uses if n not in MAP), key=lambda n: -len(uses[n]))
    print(f"\n{len(uses)} items from syn. Each line: uses, item, where it goes.\n")
    for name in known:
        print(f"{len(uses[name]):4} {name:20} {MAP[name]}")
        if show_lines:
            print("       " + " ".join(sorted(set(uses[name]))))
    if unknown:
        print("\nNot in the map: look them up in rosetta.md, or read how the port of a similar derive did it.\n")
        for name in unknown:
            print(f"{len(uses[name]):4} {name:20} {' '.join(sorted(set(uses[name]))[:3])}")
    gaps = [n for n in known if MAP[n].startswith("no counterpart")]
    if gaps:
        print("\nNo counterpart yet, so the port needs its own: " + ", ".join(gaps))


if __name__ == "__main__":
    main()
