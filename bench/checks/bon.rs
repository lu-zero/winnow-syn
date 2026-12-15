//! Prints what the generated builders do.  Every case must print the same.

use std::collections::{BTreeMap, BTreeSet};

use derive_under_test::{Builder, bon, builder};

#[derive(Builder, Debug)]
struct User {
    name: String,
    is_admin: bool,
    level: Option<u32>,
}

#[builder]
fn greet(name: &str, level: Option<u32>) -> String {
    format!("{name}:{}", level.unwrap_or(0))
}

struct Service {
    name: String,
}

#[bon]
impl Service {
    #[builder]
    fn new(name: String) -> Self {
        Self { name }
    }

    #[builder]
    fn greet(&self, target: &str) -> String {
        format!("{} -> {target}", self.name)
    }
}

#[derive_under_test::__privatize]
fn hidden() -> u32 {
    7
}

fn main() {
    let user = User::builder()
        .name("Bon".into())
        .is_admin(true)
        .level(24)
        .build();
    println!("{user:?}");

    println!("{}", greet().name("Bon").level(24).call());
    println!("{}", greet().name("Nobody").call());

    let service = Service::builder().name("svc".into()).build();
    println!("{}", service.greet().target("world").call());

    let map: BTreeMap<String, u32> = derive_under_test::map! { "a": 1u32, "b": 2u32, };
    let set: BTreeSet<u32> = derive_under_test::set![1u32, 2u32,];
    println!("{map:?} {set:?}");

    println!("{}", __orig_hidden());
}
