#[derive(derive_under_test::Serialize, derive_under_test::Deserialize)]
#[deser(rename_all = "camelCase")]
pub struct Account@<T> {
    account_id: u64,
    #[deser(default)]
    name: String,
    #[deser(rename = "x", alias = "y")]
    other: Option<T>,
    items: Vec<String>,
}

#[derive(derive_under_test::Serialize, derive_under_test::Deserialize)]
#[deser(tag = "type", rename_all = "snake_case")]
pub enum Event@ {
    Started,
    Failed {
        code: u32,
        #[deser(alias = "msg")]
        message: String,
    },
}

#[derive_under_test::open_enum(tag = "type", rename_all = "snake_case")]
pub trait Action@: Send + Sync {}

#[derive(derive_under_test::Serialize, derive_under_test::Deserialize)]
pub struct SendEmail@ {
    to: String,
}

#[derive_under_test::variant(rename = "email", alias = "mail")]
impl Action@ for SendEmail@ {}
