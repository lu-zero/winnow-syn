//! Prints what open enums do.  Every case must print the same.

use std::fmt::Debug;

use deser::{Context, OpenEnums};
use derive_under_test::{Deserialize, Serialize, open_enum, variant};

#[open_enum]
trait Shape: Debug + Send + Sync {}

#[derive(Debug, Serialize, Deserialize)]
struct Circle {
    radius: u32,
}

#[variant(alias = "round")]
impl Shape for Circle {}

#[derive(Debug, Serialize, Deserialize)]
struct Point;

#[variant]
impl Shape for Point {}

#[open_enum(tag = "type", rename_all = "snake_case")]
trait Action: Debug + Send + Sync {}

#[derive(Debug, Serialize, Deserialize)]
#[deser(deny_unknown_fields)]
struct SendEmail {
    to: String,
}

#[variant]
impl Action for SendEmail {}

#[derive(Debug, Serialize, Deserialize)]
struct Wait {
    seconds: u32,
}

#[variant(rename = "sleep")]
impl Action for Wait {}

#[derive(Debug, Serialize, Deserialize)]
struct Scene {
    shapes: Vec<Box<dyn Shape>>,
    actions: Vec<Box<dyn Action>>,
}

fn main() {
    let mut variants = OpenEnums::new();
    variants
        .register::<dyn Shape, Circle>()
        .unwrap()
        .register::<dyn Shape, Point>()
        .unwrap()
        .register::<dyn Action, SendEmail>()
        .unwrap()
        .register::<dyn Action, Wait>()
        .unwrap();
    let config = deser_json::DeserializerConfig::builder()
        .context(Context::with(variants))
        .build();

    let scene = Scene {
        shapes: vec![Box::new(Circle { radius: 2 }), Box::new(Point)],
        actions: vec![Box::new(SendEmail { to: "me".into() }), Box::new(Wait { seconds: 3 })],
    };
    let json = deser_json::to_string(&scene).unwrap();
    println!("{json}");
    for input in [
        json.as_str(),
        r#"{"shapes":[{"round":{"radius":1}}],"actions":[]}"#,
        r#"{"shapes":[{"Square":{}}],"actions":[]}"#,
        r#"{"shapes":[],"actions":[{"type":"wait","seconds":1}]}"#,
        r#"{"shapes":[],"actions":[{"type":"send_email","to":"x","cc":"y"}]}"#,
    ] {
        match config.from_str::<Scene>(input) {
            Ok(value) => println!("{value:?}"),
            Err(error) => println!("error: {error}"),
        }
    }
}
