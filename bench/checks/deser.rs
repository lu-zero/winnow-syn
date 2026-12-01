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

fn main() {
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
