#![allow(dead_code)]
use std::fmt;
use thiserror::Error;

macro_rules! make {
    ($name:ident, $t:ty, $e:expr, $msg:literal) => {
        #[derive(Error, Debug)]
        #[error($msg, $e)]
        pub struct $name {
            #[source]
            pub source: $t,
            pub code: $t,
        }
    };
}
make!(Made, std::io::Error, 1 + 2, "made {}");

macro_rules! opt {
    ($t:ty) => {
        #[derive(Error, Debug)]
        #[error("opt")]
        pub struct Opt(#[from] Option<$t>);
    };
}

#[derive(Error, Debug)]
pub enum Raw<T: fmt::Debug + fmt::Display> {
    #[error("{type} {0:?}", type = 1)]
    A(T),
    #[error("{type_:x} {x:#?} {:p}", &self, x = (|| 2)())]
    B { type_: u32, r#loop: T },
    #[error(fmt = fmt_it)]
    C(u8, T),
    #[error(fmt = crate::Helper::<u8>::go)]
    D,
    #[error(transparent)]
    E(Box<dyn std::error::Error + Send + Sync + 'static>),
}

fn fmt_it<T>(a: &u8, b: &T, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "{a}") }
struct Helper<X>(X);
impl<X> Helper<X> { fn go(f: &mut fmt::Formatter) -> fmt::Result { f.write_str("d") } }

trait Tr { type Bt; }
impl Tr for () { type Bt = std::backtrace::Backtrace; }

#[derive(Error, Debug)]
#[error("{0} {1:?} {x}", if true { 1 } else { 2 }, x = match 1 { _ => .1 })]
pub struct Tup(u8, (u8, u8), #[source] std::io::Error);

#[derive(Error, Debug)]
#[error("x {a} {b:?}", b = a as i64 + 1, a = - 3_i32)]
pub struct Named<'a, T: 'static + ?Sized> where T: fmt::Debug {
    a: &'static str,
    t: &'a T,
}

#[derive(Error, Debug)]
#[error("gen {t}")]
pub struct Gen<T, U = u8, const N: usize = 3> where for<'x> &'x T: fmt::Debug {
    t: T,
    #[source]
    s: Option<<T as std::ops::Deref>::Target>,
    u: [U; N],
}
opt!(std::io::Error);

#[derive(Error, Debug)] #[error] pub struct B1;
#[derive(Error, Debug)] #[error = "x"] pub struct B2;
#[derive(Error, Debug)] #[error()] pub struct B3;
#[derive(Error, Debug)] #[error(1)] pub struct B4;
#[derive(Error, Debug)] #[error(transparent, x)] pub struct B5(std::io::Error);
#[derive(Error, Debug)] #[error(fmt)] pub enum B6 { A }
#[derive(Error, Debug)] #[error(fmt = )] pub enum B7 { A }
#[derive(Error, Debug)] #[error(fmt = 1)] pub enum B8 { A }
#[derive(Error, Debug)] #[error(fmt = a::b x)] pub enum B9 { A }
#[derive(Error, Debug)] #[error("a")] pub struct B10(#[source(x)] std::io::Error);
#[derive(Error, Debug)] #[error("a")] pub struct B11(#[backtrace = 1] std::io::Error);
#[derive(Error, Debug)] #[error("a")] pub struct B12(#[from(x)] std::io::Error);
#[derive(Error, Debug)] #[error("a")] pub struct B13(#[source] #[from] std::io::Error, u8);
#[derive(Error, Debug)] #[error("{}", .0.1x)] pub struct B14((u8, u8));
#[derive(Error, Debug)] #[error("{}", .0u8)] pub struct B15(u8);
#[derive(Error, Debug)] #[error(fmt = r#fn)] pub enum B16 { A }
#[derive(Error, Debug)] #[error(fmt = self::f)] pub enum B17 { #[error("a")] A }
#[derive(Error, Debug)] #[error{"a"}] pub struct B18;
#[derive(Error, Debug)] #[error("a")] pub struct B19<'a>(#[source] &'a std::io::Error);
#[derive(Error, Debug)] pub enum B20 { #[error("a")] A, B }
#[derive(Error, Debug)] #[error("a")] pub union B21 { a: u8 }
#[derive(Error, Debug)] #[error(transparent)] pub enum B22 { A(std::io::Error, u8) }
