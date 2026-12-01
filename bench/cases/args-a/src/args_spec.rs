//! The parts of winnow-args-derive's `spec` module the `Args` port needs.
//!
//! Documentation fragments are not written by this spike, but the derive's
//! shape still mentions them, so these are inert stand-ins.

use proc_macro2::{Span, TokenStream as TokenStream2};

use super::args_syn::{self, Error, Result};


pub fn enabled() -> bool {
    false
}

pub fn identity(_span: Span, filed: &str) -> String {
    filed.to_owned()
}

#[derive(Default)]
pub struct ArgsDoc {
    pub ident: String,
    pub name: String,
    pub about: String,
    pub long_about: String,
    pub after_help: String,
    pub after_long_help: String,
    pub before_help: String,
    pub before_long_help: String,
    pub usage: String,
    pub surface: Option<String>,
    pub available_if: Vec<String>,
    pub package_version: Option<String>,
    pub author: Option<String>,
    pub items: Vec<ItemDoc>,
    pub flatten: Vec<String>,
    pub sequence: Option<String>,
    pub subcommand: Option<String>,
    pub subcommand_required: bool,
    pub help_flag: bool,
    pub help_short: bool,
    pub brief_help: bool,
    pub long_only: bool,
    pub unknown_flags_value: bool,
    pub multicall: bool,
    pub default_subcommand: Option<String>,
    pub examples: Vec<[String; 3]>,
    pub headings: Vec<(String, String)>,
    pub effect: Option<String>,
    pub outputs: Vec<OutputDoc>,
    pub exit_codes: Vec<(u8, String)>,
}

#[derive(Default)]
pub struct ItemDoc;

#[derive(Default)]
pub struct OutputDoc {
    pub name: String,
    pub default: bool,
    pub framing: String,
    pub help: String,
}

pub fn write_args(_span: Span, _doc: &ArgsDoc) -> Result<()> {
    Ok(())
}
