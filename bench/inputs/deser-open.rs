
#[derive_under_test::open_enum(tag = "type", rename_all = "snake_case")]
pub trait Action@: Send + Sync {}

#[derive(derive_under_test::Serialize, derive_under_test::Deserialize)]
pub struct SendEmail@ {
    to: String,
}

#[derive_under_test::variant(rename = "email", alias = "mail")]
impl Action@ for SendEmail@ {}
