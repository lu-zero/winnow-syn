# Roadmap

Which common derives need something that winnow-syn does not have, and in what
order to add it. A port is how we find and test a gap: see the reasons in
[CONTRIBUTING.md](../CONTRIBUTING.md). [API-DESIGN.md](./API-DESIGN.md) is
about what the API should look like.

**Status:** `thiserror` is the first port. Its source has been read, except for
most of the code that generates the impls, and
[step 1](#steps) has a [design](./API-DESIGN.md#2-attributes-read-each-entry-once-in-the-form-it-must-have)
that is not approved yet. The rest is a proposal. No code has been written.

## How this was measured

On 2026-12-01, with the latest version of each of the 2,527 crates in a local
cargo registry:

- **Real uses:** every type that uses one of the registry's derives, matched to
  the crate that defines it by dependencies and imports. `cfg_attr` is
  expanded. 78 derive crates have real uses, and 52 uses were ambiguous and
  left out.
- **Input:** winnow-syn parsed each type with the derive's own helper
  attributes. If syn reads the arguments as a list of `Meta`, the entries are
  compared. The values in those lists are parsed as expressions and compared
  when emitted. Code in strings, such as serde's `bound = "T: Trait"`, is
  compared in the same way.
- **Features:** a text search of each derive's source. These counts are
  **leads, not proof**: a match can be something else, and a missing match does
  not prove that a derive does without the feature.
- **Downloads** are from crates.io, for the last 90 days. They include CI and
  indirect dependencies.

A local registry shows what one machine builds. `diesel_derives`,
`validator_derive`, `typed-builder-macro` and others have many downloads but
no real uses here, so their needs are unknown.

## What already works

- 68 of the 78 derive crates have no rejected input, including all 11,510 types
  that use `serde_derive`.
- 25,434 attributes that syn reads as a `Meta` list are split into the same
  entries.
- 20,154 values in those lists are accepted. 1,095 are not literals, and they
  are emitted as syn has them. Only 4 are closures, blocks or method calls, so
  this does not say much about complex expressions.
- 7,272 pieces of code in strings (paths, types and where predicates) are
  parsed as syn does. This is only about parsing, not spans or errors.

This is only about **input**. A derive that gets its input can still need
something that the API does not have.

## Gaps

### 1. Attribute arguments that are not a list of entries

winnow-syn parses a helper attribute as a list of entries before the derive can
see it, so it rejects any other grammar. This is the only reason that input was
rejected: **1,424 types, from 10 derive crates**.

| derive | downloads | types rejected | crates with a rejection | example |
|---|---:|---:|---:|---|
| `thiserror` | 591M | **1,119 of 1,261** | **180 of 182** | `#[error("bad {0}", .0.len())]` |
| `derive_more` | 143M | 243 of 390 | 17 of 23 | `#[display("x")]`, `#[from(Arc<str>, String)]` |
| `displaydoc` | 304M | 38 of 50 | 14 of 16 | `#[displaydoc("x")]` |
| `n0-error` | – | 10 of 13 | 2 of 2 | `#[error("x")]` |
| `miette` | 29M | 4 of 218 | 3 of 5 | `#[label("here")]` |
| `logos` | 39M | 3 of 3 | 2 of 2 | `#[regex(r"\s+", logos::skip)]` |
| `schemars` | 123M | 3 of 931 | 2 of 12 | `#[schemars(!from, !into)]` |
| `enum-assoc`, `asn1-rs`, `docsplay` | – | 4 of 15 | 3 of 3 | `#[map_err(\|_\| Error::Invalid)]` |

**All 1,424 are accepted when no helpers are named.** Their attributes then have
their tokens but no entries. This is not a fix: a mistake in a list also gives
no entries, so it looks like an empty list.

Proposal: keep the tokens, and parse the arguments when the derive asks for
them, with the grammar that it chooses. `derive_input` would then not need the
names of the helpers.

### 2. What derives need after parsing

"Derives" is how many of the 78 match the search, and "user crates" is the sum
of the crates that use those derives. A crate can be counted more than once.

| need | derives | user crates | winnow-syn today |
|---|---:|---:|---|
| parse code in strings | 34 | 810 | The parsers work on the text. Nothing gives the tokens the span of the string, so errors point to the wrong place. |
| change generics: add parameters, bounds and predicates | 33 | 825 | The fields are public. There are no helpers. |
| read generic arguments, such as `T` in `Option<T>` or `'a` in `Cow<'a, T>` | 31 | 726 | Types are typed. Lifetimes are `Type::Opaque`, and so are const expressions. |
| compare or hash syntax nodes, for example to find duplicate bounds | 11 | 453 | None of the nodes have `PartialEq` or `Hash`. |
| report several errors together | 10 | 448 | Only for parse errors. |
| walk or change types: find a parameter, replace a lifetime | 19 | 74 | No visitors. |
| `parse_quote!` | 51 | 848 | Build tokens with `quote!`, then parse them. Whether derives need more is not known. |

Other counts do not show a gap by themselves. 55 derives have their own
argument grammar, and 35 look ahead. winnow parsers can do both, once step 1
gives a derive its tokens.

### 3. Rust syntax

- **Attributes on generic parameters** are rejected. They cause the 7
  rejections that `syn-compare` finds in 153,571 derive inputs.
- **Expressions:** the values in lists did not need more, but they do not
  include arguments like those of `#[error("…", args)]`. After a simple version
  of thiserror's own rewrite of `.0`, syn read 473 of them outside thiserror,
  and winnow-syn rejected **6**. All 6 have a method call with a turbofish, such
  as `.collect::<Vec<_>>()`. Of 19 in thiserror's tests, it rejected 1, which
  has `Fn(u8) -> u8` inside generic arguments. Arguments that syn could not
  read after the rewrite are not counted. `let … else` and `for<'a> |x| …` are
  also rejected. The [checklist](./CHECKLIST.md) has the rest.
- **Attribute paths that start with `::`**, such as `#[::a::b]`, reject the
  whole input. No type in the survey has one.
- **Items:** 20 derive crates mention functions or `impl` blocks. Their crates
  often have attribute macros too, so this is not proof that the derive needs
  them. The open enums of deser are the first real test of `item`.

### What `thiserror` needs

From reading its code and running winnow-syn on small examples:

| need | winnow-syn today |
|---|---|
| its own grammar in `#[error(…)]`, with lookahead and `.0` for a field | Nothing can read the arguments. With the tokens, lookahead can be a match on a slice, but syn also looks inside invisible groups. |
| **the form of an attribute:** `#[source]` cannot have arguments, and `#[from(…)]` is ignored because it can belong to another derive | `#[from]` and `#[from()]` look the same. |
| errors at the end of the arguments, as in `#[error()]` | They point to the whole derive (`call_site`), not to the closing delimiter. |
| errors that cover a whole attribute, field or variant | `error::compile_error_ranged` can do it, but a `SpanError` has only one span. |
| lifetimes in generic arguments, to reject `#[from] Inner<'a>` | `'a` is `Type::Opaque`, although `Type::Lifetime` exists. |
| to find type parameters in a type, and the `T` in `Option<T>` | `PathSegment::args` has the types, but `Inner` and `Inner<>` look the same. |
| to add predicates to the where clause | By hand, with `WherePredicate` or tokens. |
| names without `r#`, and whether a name is a keyword | `emit::unraw` does the first. Nothing does the second. |
| the end of each expression in the arguments | The expression parser, with the gaps above. thiserror also has its own scanner for builds without syn's `full`, and a fallback when both fail. |

Its UI tests check the text and position of errors, so the port tests these
too. They need `trybuild`, and its tests also use `anyhow`, `ref-cast` and
`rustversion`.

### What `facet` needs

From reading facet 0.46.5: `facet-macros-impl` (12,506 lines), `facet-macro-parse`
(2,088), `facet-macro-types` (983) and `facet-macros` (176). It is built on
**unsynn 0.3**, not syn, so the port is compared with a lighter parser than in
the other steps.

How it reads `#[facet(...)]`, in two stages:

1. **The derive** splits each attribute into entries of namespace, key and
   argument tokens, without knowing their grammar: `sensitive`,
   `rename = "x"`, `xml::ns = "..."`, `args::short = 'v'`, `invariants(f)`,
   `where T: Clone`. Its unsynn grammar is `Option<Ident ::> Ident` then
   `(...)`, or `=` and a value up to the next comma, or `where` and the rest.
   It reads a few built-in keys itself, as text: `rename` is
   `args.to_string().trim_matches('"')`, so `rename = foo` is accepted too.
   It emits every entry as a macro call, `::facet::__attr!(...)` or
   `::facet::__ext!(ns::key { ... })`.
2. **The grammar** of each namespace is declared as Rust types with
   `define_attr_grammar!` in the crate that owns the namespace (facet's own
   `builtin` is one). The proc macro `__make_parse_attr` compiles it into a
   `macro_rules!` dispatcher, which calls the proc macros `__dispatch_attr`,
   `__build_struct_fields`, `__attr_error` and others. Most values are passed
   to rustc as expressions, checked by type in the generated code: only
   strings, `char`, `bool` and integers are read by the macros.

| need | winnow-syn today |
|---|---|
| **the end of a value whose grammar the derive does not know**, because it is declared in another crate | The comma scan in `attrs.rs`. unsynn's `VerbatimUntil<Comma>` skips `<...>` too, but backtracks when no `>` follows, so `a < b, c` ends at the comma there and not in our scan. Both take `a < b, c > d` as one value. |
| keys with a namespace (`xml::ns`), and `where` as a key | `AttrPath` has the namespace. A keyword key needs a check. |
| about ten small proc macros whose input is generated tokens (`__ext`, `__dispatch_attr`, ...), written with iterators or unsynn | `parse_stream` with combinators; their input is not an attribute. |
| typo suggestions for unknown keys (`strsim`) | Nothing; a port keeps its own. |
| doc comments in any string form, including raw strings | `doc_text`. facet has a workaround for raw strings. |
| `#[repr(...)]`, generic parameters with bounds and defaults, `where` clauses | Supported; check them against facet's own parser. |

Its tests are not all in the package: they use `facet_testhelpers`,
`facet_testattrs` (an extension grammar, a good test of stage 2) and
`facet_reflect`, so they come from its repository, at the tag
`facet-v0.46.5`. That tag's sources are the same as the published crates. The
package has 31 test files (6,637 lines), and `compile_tests.rs` checks error
messages with 9 cases behind the `slow-tests` feature.

0.46.5 is the newest stable release. In 0.50.0-rc.7 the macro crates still use
only unsynn, with 21 commits (+514, -133 lines) since 0.46.5.

### Out of reach for now

8 derive crates use `darling`, and 4 use `synstructure`, including `yoke` and
`zerofrom`. Both libraries take and return syn's types, so these derives cannot
move by themselves. They still show what to support: both walk types.

## Steps

Each step adds what is missing **to winnow-syn**, and uses a port to test it.
The port has every feature of the derive, or uses a feature flag that the
derive already has. It is compared with the same version of the derive on
syn 3. If the derive still uses syn 2, port it to syn 3 first.

| step | add | test with | why this one |
|---|---|---|---|
| **1** | the form of an attribute, and arguments parsed on request with any grammar | all 1,424 rejected types, and the four current ports | It is the only gap that rejects input, and a small change to the parser. |
| **2** | what [`thiserror` needs](#what-thiserror-needs) | **`thiserror`** 2.0.21: 2,468 lines, syn 3, 58 tests in its package | Most downloads of the derives checked, and 99% of its crates are affected. It is small, and shows if the API works for a grammar that is not a list. |
| **3** | what [`facet` needs](#what-facet-needs), with the attribute grammars of [step 1](./API-DESIGN.md#2-attributes-read-each-entry-once-in-the-form-it-must-have) from the start | **`facet`** 0.46.5: 15,753 lines of macros, unsynn 0.3, tests from its repository | It is built for unsynn, not syn, so it shows how such a derive ports, against a lighter baseline. Its attribute grammars are declared by other crates, the strongest test of the attribute API. |
| **4** | spans for code in strings, comparing nodes, combining errors, changing generics | **`serde_derive`** 1.0.229: 8,975 lines, syn 3 | Most real uses. Its input already parses, so it tests the API. Its tests are not in the package and have to come from its repository. Start with bounds and borrowed lifetimes, which need most of these, before deciding on the whole derive. |
| **5** | type lists, `!name`, and finding type parameters | **`derive_more`** 2.1.1, one derive at a time with its feature flags: syn 2, 934 tests | It has the second most rejected types, and its grammars differ from `thiserror`'s. |
| **6** | walking and changing types | **`zeroize_derive`** 1.5.0: 870 lines, syn 2, 37 tests in `zeroize` | It is the smallest candidate that uses syn's visitors. Check that it needs them before starting. |

After each step, run the survey again. Its results can change the order.

`displaydoc` (903 lines, syn 3) is a small second test for step 1. `clap_derive`
and `strum_macros` have no rejected input. `winnow-args` already tests much of
what `clap` needs, so these two wait until a step needs them.

The current ports stay. They test every change, so that the API does not only
fit the newest port. Sorting their findings, which is
[step 3 in the API design](./API-DESIGN.md#steps), does not have to wait for
the new ports. Its attribute API has to fit step 1 here.

### Every step needs

- the missing feature in the library, with tests that fail without it
- the whole test suite of the new port, and of the four current ones
- forms that the port and syn both accept and reject, compared as we did for
  the current ports. Passing suites missed real bugs.
- no new differences in `just compare`
- the port in `just bench` next to the same derive on syn 3. A result that looks
  bad is reported, not hidden, and never fixed by removing a feature.

## Still to decide

1. **Step 1 replaces the `meta` field of `Attribute`.** The
   [design](./API-DESIGN.md#2-attributes-read-each-entry-once-in-the-form-it-must-have)
   needs agreement before any code changes.
2. **Does the survey become a tool in this repository?** Until then, the counts
   here cannot be reproduced from a checkout.
3. **Are there derives to add** that matter but are not in this registry?
