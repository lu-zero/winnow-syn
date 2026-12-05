//! Prints what the generated impls do.  Every case must print the same.

#[derive(Debug, derive_under_test::Serialize, derive_under_test::Deserialize)]
#[deser(rename_all = "camelCase")]
struct Account {
    account_id: u64,
    balance: f64,
    #[deser(default)]
    is_closed: bool,
    #[deser(skip)]
    internal: u32,
}

#[derive(Debug, derive_under_test::Serialize, derive_under_test::Deserialize)]
#[deser(tag = "kind", content = "data")]
enum Event {
    Created { at: u64, by: String },
    Updated(u64),
    Deleted,
    #[deser(other)]
    Unknown(String),
}

#[derive(Debug, derive_under_test::Serialize, derive_under_test::Deserialize)]
struct Envelope<'a> {
    account: Account,
    #[deser(default)]
    note: Option<&'a str>,
    events: Vec<Event>,
}

#[derive(Debug, derive_under_test::Serialize, derive_under_test::Deserialize)]
#[deser(tag = "type")]
enum Tagged {
    Item {
        #[deser(rename(serialize = "out", deserialize = "in"))]
        renamed: u32,
        #[deser(default = (1, 2).0)]
        defaulted: u32,
    },
}

#[derive(Debug, derive_under_test::Serialize, derive_under_test::Deserialize)]
enum Limit {
    #[deser(rename = 18446744073709551615)]
    Max,
    #[deser(rename = -9223372036854775808)]
    Min,
}

#[derive(Debug, derive_under_test::Deserialize)]
struct Defaults {
    #[deser(default = (3, 4).1)]
    value: u32,
}

fn main() {
    let tagged = Tagged::Item { renamed: 1, defaulted: 5 };
    println!("{}", deser_json::to_string(&tagged).unwrap());
    for input in [
        r#"{"type":"Item","in":2}"#,
        r#"{"type":"Item","in":2,"defaulted":3}"#,
        r#"{"type":"Item","out":2}"#,
    ] {
        match deser_json::from_str::<Tagged>(input) {
            Ok(value) => println!("{value:?}"),
            Err(error) => println!("error: {error}"),
        }
    }
    println!("{:?}", deser_json::from_str::<Defaults>("{}").unwrap());
    println!("{}", deser_json::to_string(&[Limit::Max, Limit::Min]).unwrap());
    for input in ["18446744073709551615", "-9223372036854775808", "9223372036854775807"] {
        match deser_json::from_str::<Limit>(input) {
            Ok(value) => println!("{value:?}"),
            Err(error) => println!("error: {error}"),
        }
    }

    let envelope = Envelope {
        account: Account { account_id: 7, balance: 1.5, is_closed: true, internal: 9 },
        note: Some("hi"),
        events: vec![
            Event::Created { at: 1, by: "me".into() },
            Event::Updated(2),
            Event::Deleted,
        ],
    };
    let json = deser_json::to_string(&envelope).unwrap();
    println!("{json}");
    for input in [
        json.as_str(),
        r#"{"account":{"accountId":1,"balance":2.0},"events":[]}"#,
        r#"{"account":{"accountId":"x","balance":2.0},"events":[]}"#,
        r#"{"account":{"balance":2.0},"events":[]}"#,
        r#"{"events":[]}"#,
    ] {
        match deser_json::from_str::<Envelope<'_>>(input) {
            Ok(value) => println!("{value:?}"),
            Err(error) => println!("error: {error}"),
        }
    }
}
