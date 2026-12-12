/// Parses a procedural macro's input.  If that fails, returns the error from
/// the macro as a `compile_error!`.
///
/// - `parse_macro_input!(tokens as Type)` parses a `Type`.
/// - `parse_macro_input!(tokens with parser)` calls a parser.
/// - `parse_macro_input!(tokens)` infers the type.
#[macro_export]
macro_rules! parse_macro_input {
    ($tokens:ident as $ty:ty) => {
        $crate::__parse_macro_input!($crate::parse::<$ty>($tokens))
    };
    ($tokens:ident with $parser:path) => {
        $crate::__parse_macro_input!($crate::parse::Parser::parse($parser, $tokens))
    };
    ($tokens:ident) => {
        $crate::parse_macro_input!($tokens as _)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __parse_macro_input {
    ($result:expr) => {
        match $result {
            $crate::__private::Ok(value) => value,
            $crate::__private::Err(error) => {
                return $crate::__private::TokenStream::from(error.into_compile_error());
            }
        }
    };
}
